//! Criterion benchmarks for the framework-agnostic router core.
//!
//! Groups mirror the two hot loops identified in `docs/PERFORMANCE.md`:
//! route matching (per navigation) and location parsing (per navigation).

use std::hint::black_box;

use criterion::{BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};
use navi_router_core::{
    LoaderMode, Location, NavigateOptions, RouteNode, RoutePattern, RouteTree, RouterCore,
};
use std::collections::HashMap;
use std::sync::Arc;

/// Build the benchmark route tree: 130 routes mixing static, dynamic,
/// optional and splat segments (the shape matchit's own benchmarks use).
fn bench_tree() -> RouteTree {
    fn node(id: &str, pat: &str) -> RouteNode {
        RouteNode {
            id: id.into(),
            pattern: RoutePattern::parse(pat),
            parent: None,
            is_layout: false,
            is_index: false,
            has_loader: false,
            loader_stale_time: None,
            loader_gc_time: None,
            preload_stale_time: None,
            loader_mode: LoaderMode::Parallel,
            before_load: None,
            on_enter: None,
            on_leave: None,
            loader_deps: None,
            context_fn: None,
            meta: HashMap::new(),
            default_search: None,
            search_middlewares: Vec::new(),
        }
    }

    let mut tree = RouteTree::new();
    tree.add_route(node("root", "/"));
    for i in 0..30 {
        tree.add_route(node(&format!("s{i}"), &format!("/static/seg{i}")));
    }
    for i in 0..30 {
        tree.add_route(node(&format!("d{i}"), &format!("/users/u{i}/$id")));
    }
    for i in 0..20 {
        tree.add_route(node(
            &format!("o{i}"),
            &format!("/optional/o{i}/{{-$lang}}/docs"),
        ));
    }
    for i in 0..20 {
        tree.add_route(node(&format!("n{i}"), &format!("/nested/n{i}/a/b/$c/d")));
    }
    for i in 0..15 {
        tree.add_route(node(&format!("sp{i}"), &format!("/wild/w{i}/$")));
    }
    tree.add_route(node("mixed", "/users/new"));
    tree.add_route(node("deep", "/a/b/c/d/e/f/g/h/i/j/k"));
    tree.add_route(node("docs_splat", "/docs/$"));
    tree.add_route(node("catchall", "/$"));
    tree.add_route(node("root_layout", "/app"));
    tree
}

fn bench_match(c: &mut Criterion) {
    let tree = bench_tree();
    let mut group = c.benchmark_group("match_path");
    for (name, path) in [
        ("static", "/static/seg17"),
        ("dynamic", "/users/u12/9823"),
        ("static_beats_dynamic", "/users/new"),
        ("optional", "/optional/o4/en/docs"),
        ("deep_nested", "/nested/n7/a/b/xx/d"),
        ("splat", "/wild/w3/a/b/c"),
        ("root_catchall", "/totally/unknown/path"),
        ("deep_static", "/a/b/c/d/e/f/g/h/i/j/k"),
    ] {
        group.throughput(Throughput::Bytes(path.len() as u64));
        group.bench_with_input(BenchmarkId::from_parameter(name), path, |b, p| {
            b.iter(|| tree.match_path(black_box(p)));
        });
    }
    group.finish();
}

fn bench_match_miss(c: &mut Criterion) {
    let tree = bench_tree();
    c.bench_function("match_path/no_match", |b| {
        b.iter(|| tree.match_path(black_box("/static/seg17/extra/deeper")));
    });
}

fn bench_location_new(c: &mut Criterion) {
    let mut group = c.benchmark_group("location_new");
    for (name, path) in [
        ("plain", "/users/42"),
        ("query", "/search?q=navi&page=2&active=true"),
        ("query_hash", "/docs?page=1&tags=a&tags=b#section"),
        ("coerce", "/x?n=42&f=1.5&yes=true&no=false&empty=&s=abc"),
    ] {
        group.bench_with_input(BenchmarkId::from_parameter(name), path, |b, p| {
            b.iter(|| Location::new(black_box(p)));
        });
    }
    group.finish();
}

fn bench_history(c: &mut Criterion) {
    let tree = bench_tree();
    // `replace` navigations keep the history at one entry, so a single core
    // can serve millions of measured iterations without unbounded growth.
    c.bench_function("navigate/replace_static", |b| {
        let mut core = RouterCore::new(Location::new("/"), Arc::new(tree.clone()));
        b.iter(|| {
            core.navigate(
                Location::new("/static/seg3"),
                &NavigateOptions {
                    replace: true,
                    ..NavigateOptions::default()
                },
            )
        });
    });
    c.bench_function("navigate/replace_dynamic", |b| {
        let mut core = RouterCore::new(Location::new("/"), Arc::new(tree.clone()));
        b.iter(|| {
            core.navigate(
                Location::new("/users/u2/77"),
                &NavigateOptions {
                    replace: true,
                    ..NavigateOptions::default()
                },
            )
        });
    });
    c.bench_function("history/back_forward", |b| {
        let mut core = RouterCore::new(Location::new("/"), Arc::new(tree.clone()));
        core.navigate(Location::new("/static/seg3"), &NavigateOptions::default());
        b.iter(|| {
            let _ = core.back();
            let _ = core.forward();
        });
    });
    c.bench_function("transact/two_replaces", |b| {
        let mut core = RouterCore::new(Location::new("/"), Arc::new(tree.clone()));
        b.iter(|| {
            use navi_router_core::NavOp;
            core.transact(&[
                NavOp::Replace(Location::new("/static/seg3")),
                NavOp::Replace(Location::new("/users/u2/9")),
            ])
        });
    });
}

fn bench_ancestors(c: &mut Criterion) {
    // Chain of 4 layouts down to a leaf: __root layout chain depth 5.
    let mut tree = RouteTree::new();
    let mut parent: Option<String> = None;
    for (i, seg) in ["l0", "l1", "l2", "l3", "leaf"].iter().enumerate() {
        let pat = if *seg == "leaf" {
            "/seg3/leaf"
        } else {
            &format!("/seg{i}")
        };
        let n = RouteNode {
            id: (*seg).into(),
            pattern: RoutePattern::parse(pat),
            parent: parent.clone(),
            is_layout: i < 4,
            is_index: false,
            has_loader: false,
            loader_stale_time: None,
            loader_gc_time: None,
            preload_stale_time: None,
            loader_mode: LoaderMode::Parallel,
            before_load: None,
            on_enter: None,
            on_leave: None,
            loader_deps: None,
            context_fn: None,
            meta: HashMap::new(),
            default_search: None,
            search_middlewares: Vec::new(),
        };
        parent = Some((*seg).to_string());
        tree.add_route(n);
    }
    c.bench_function("tree/ancestors_depth5", |b| {
        b.iter(|| tree.ancestors(black_box("leaf")));
    });
}

fn bench_resolve_search(c: &mut Criterion) {
    // Search resolution (docs/feature-parity.md, "Search params (typed)"
    // row): measured at the same chain depth 5 as `tree/ancestors_depth5`.
    // `plain` pins the passthrough cost (no defaults, no middlewares);
    // `resolved` merges defaults on every chain node and runs one
    // middleware per node on an 8-param search.
    let mut plain = RouteTree::new();
    let mut resolved = RouteTree::new();
    for (which, tree) in [(0, &mut plain), (1, &mut resolved)] {
        let mut parent: Option<String> = None;
        for (i, seg) in ["l0", "l1", "l2", "l3", "leaf"].iter().enumerate() {
            let pat = if *seg == "leaf" {
                "/seg3/leaf"
            } else {
                &format!("/seg{i}")
            };
            let mut n = RouteNode {
                id: (*seg).into(),
                pattern: RoutePattern::parse(pat),
                parent: parent.clone(),
                is_layout: i < 4,
                is_index: false,
                has_loader: false,
                loader_stale_time: None,
                loader_gc_time: None,
                preload_stale_time: None,
                loader_mode: LoaderMode::Parallel,
                before_load: None,
                on_enter: None,
                on_leave: None,
                loader_deps: None,
                context_fn: None,
                meta: HashMap::new(),
                default_search: None,
                search_middlewares: Vec::new(),
            };
            if which == 1 {
                n.default_search = Some(serde_json::json!({
                    "p0": 0, "p1": 1, "p2": 2, "p3": 3,
                    "p4": 4, "p5": 5, "p6": 6, "p7": 7,
                }));
                n.search_middlewares
                    .push(Arc::new(|search: &mut serde_json::Value| {
                        if let Some(obj) = search.as_object_mut() {
                            obj.remove("debug");
                        }
                    }));
            }
            parent = Some((*seg).to_string());
            tree.add_route(n);
        }
    }
    let incoming = serde_json::json!({
        "p0": 10, "p1": 11, "p2": 12, "p3": 13,
        "p4": 14, "p5": 15, "p6": 16, "p7": 17,
        "debug": 1,
    });
    c.bench_function("resolve_search/plain_passthrough", |b| {
        b.iter(|| plain.resolve_search(black_box("leaf"), black_box(incoming.clone())));
    });
    c.bench_function("resolve_search/defaults_plus_middleware_depth5", |b| {
        b.iter(|| resolved.resolve_search(black_box("leaf"), black_box(incoming.clone())));
    });
}

fn bench_plan_loader_starts(c: &mut Criterion) {
    // Loader execution plan (Parallel / waterfall loader control row) at
    // commit time: a depth-5 matched chain, loaders on every level, the
    // leaf opted into Waterfall. The plan walks the chain once and walks
    // the tree nodes only; it must stay trivially cheap next to matching.
    let mut tree = RouteTree::new();
    let mut parent: Option<String> = None;
    for (i, seg) in ["l0", "l1", "l2", "l3", "leaf"].iter().enumerate() {
        let pat = if *seg == "leaf" {
            "/seg3/leaf"
        } else {
            &format!("/seg{i}")
        };
        let n = RouteNode {
            id: (*seg).into(),
            pattern: RoutePattern::parse(pat),
            parent: parent.clone(),
            is_layout: i < 4,
            is_index: false,
            has_loader: true,
            loader_stale_time: None,
            loader_gc_time: None,
            preload_stale_time: None,
            loader_mode: if *seg == "leaf" {
                LoaderMode::Waterfall
            } else {
                LoaderMode::Parallel
            },
            before_load: None,
            on_enter: None,
            on_leave: None,
            loader_deps: None,
            context_fn: None,
            meta: HashMap::new(),
            default_search: None,
            search_middlewares: Vec::new(),
        };
        parent = Some((*seg).to_string());
        tree.add_route(n);
    }
    let chain: Vec<String> = tree
        .ancestors("leaf")
        .iter()
        .map(|n| n.id.clone())
        .collect();
    let mut group = c.benchmark_group("plan_loader_starts");
    group.throughput(Throughput::Elements(chain.len() as u64));
    group.bench_function("depth5_leaf_waterfall", |b| {
        b.iter(|| tree.plan_loader_starts(black_box(&chain)));
    });
    group.finish();
}

/// The NFR-PERF-001 scale tree (docs/v0.2.0.md §4, docs/v0.3.0.md
/// TC-PERF-001): 10,000 routes with varying patterns — the acceptance
/// benchmark for "Core matching speed within 10% of the recorded baseline".
fn bench_tree_10k() -> RouteTree {
    fn node(id: &str, pat: &str) -> RouteNode {
        RouteNode {
            id: id.into(),
            pattern: RoutePattern::parse(pat),
            parent: None,
            is_layout: false,
            is_index: false,
            has_loader: false,
            loader_stale_time: None,
            loader_gc_time: None,
            preload_stale_time: None,
            loader_mode: LoaderMode::Parallel,
            before_load: None,
            on_enter: None,
            on_leave: None,
            loader_deps: None,
            context_fn: None,
            meta: HashMap::new(),
            default_search: None,
            search_middlewares: Vec::new(),
        }
    }

    let mut tree = RouteTree::new();
    // Exactly 10,000 routes: 2,000 static, 3,000 one-hop dynamic, 2,000
    // deep dynamic, 2,000 optional-with-suffix and 1,000 splat-terminated.
    for i in 0..2_000 {
        tree.add_route(node(&format!("s{i}"), &format!("/static/seg{i}")));
    }
    for i in 0..3_000 {
        tree.add_route(node(&format!("u{i}"), &format!("/users/u{i}/$id")));
    }
    for i in 0..2_000 {
        tree.add_route(node(&format!("n{i}"), &format!("/nested/n{i}/a/b/$c/d")));
    }
    for i in 0..2_000 {
        tree.add_route(node(
            &format!("o{i}"),
            &format!("/optional/o{i}/{{-$lang}}/docs"),
        ));
    }
    for i in 0..1_000 {
        tree.add_route(node(&format!("sp{i}"), &format!("/wild/w{i}/$")));
    }
    tree
}

/// 100 deterministic pseudo-random paths over the 10k tree (xorshift; the
/// NFR requires the *same* 100 matches every run so baselines compare).
fn bench_match_10k(c: &mut Criterion) {
    let tree = bench_tree_10k();
    let mut state = 0x2545_F491_4F6C_DD1Du64;
    let mut paths = Vec::with_capacity(100);
    for _ in 0..100 {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        paths.push(match state % 4 {
            0 => format!("/static/seg{}", state % 2_000),
            1 => format!("/users/u{}/42", state % 3_000),
            2 => format!("/optional/o{}/en/docs", state % 2_000),
            _ => format!("/nested/n{}/a/b/xx/d", state % 2_000),
        });
    }
    let mut group = c.benchmark_group("match_path_10k");
    group.throughput(Throughput::Elements(paths.len() as u64));
    group.bench_function("100_paths", |b| {
        b.iter(|| {
            for path in &paths {
                black_box(tree.match_path(black_box(path)));
            }
        });
    });
    group.finish();
}

criterion_group!(
    benches,
    bench_match,
    bench_match_miss,
    bench_location_new,
    bench_history,
    bench_ancestors,
    bench_resolve_search,
    bench_plan_loader_starts,
    bench_match_10k
);
criterion_main!(benches);
