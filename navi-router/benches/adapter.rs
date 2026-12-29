//! Criterion benchmarks for the navi-router adapter layer (per-frame costs).

use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use navi_router::components::link::path_is_active;
use navi_router::state::LocalFuture;
use navi_router::state::ScrollPositions;
use navi_router::{
    AnyData, LoaderOutcome, Location, NavigateOptions, RouteNode, RoutePattern, RouteTree,
    RouterHandle, RouterHost,
};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Queued host: spawned futures are parked (never run) — the benchmarks
/// exercise the synchronous state paths, which is what runs per frame.
#[derive(Default)]
struct BenchHost {
    queue: Mutex<Vec<LocalFuture>>,
    refresh_count: AtomicUsize,
}

impl BenchHost {
    fn host(self: &Rc<Self>) -> RouterHost {
        let queue = Rc::clone(self);
        let refresh = Rc::clone(self);
        RouterHost {
            refresh: Rc::new(move || {
                refresh.refresh_count.fetch_add(1, Ordering::SeqCst);
            }),
            spawn: Rc::new(move |future: LocalFuture| {
                queue.queue.lock().expect("queue").push(future);
            }),
        }
    }
}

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
        loader_mode: navi_router::LoaderMode::Parallel,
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

fn setup() -> RouterHandle {
    let host = Rc::new(BenchHost::default());
    let mut tree = RouteTree::new();
    tree.add_route(node("home", "/"));
    tree.add_route(node("about", "/about"));
    tree.add_route(node("user", "/users/$id"));
    let handle = RouterHandle::new(
        Location::new("/"),
        navi_core::WindowKey(1),
        Arc::new(tree),
        host.host(),
    );
    handle.install_current();
    handle
}

fn bench_read_state(c: &mut Criterion) {
    let handle = setup();
    c.bench_function("state/current_location_clone", |b| {
        b.iter(|| handle.read().current_location());
    });
    c.bench_function("state/current_match_clone", |b| {
        b.iter(|| handle.read().current_match.clone());
    });
}

fn bench_scroll_positions(c: &mut Criterion) {
    // Pre-filled to capacity OUTSIDE the measured loop: each measured insert
    // evicts exactly one oldest entry (the O(n) -> O(1) eviction path).
    c.bench_function("scroll/insert_over_capacity", |b| {
        let sp = ScrollPositions::new();
        sp.set_capacity(128);
        #[expect(clippy::cast_precision_loss)]
        for i in 0..128 {
            sp.insert(format!("/route{i}"), i as f32);
        }
        let mut i = 0usize;
        b.iter(|| {
            let key = format!("/overflow{}", i % 16);
            i += 1;
            #[expect(clippy::cast_precision_loss)]
            let offset = i as f32;
            black_box(&sp).insert(key, offset);
        });
    });
    c.bench_function("scroll/get_hit", |b| {
        let sp = ScrollPositions::new();
        sp.insert("/route1".to_string(), 4.0);
        b.iter(|| sp.get(black_box("/route1")));
    });
}

fn bench_path_is_active(c: &mut Criterion) {
    c.bench_function("link/path_is_active_prefix", |b| {
        b.iter(|| path_is_active(black_box("/users/42/profile"), black_box("/users"), false));
    });
    c.bench_function("link/path_is_active_miss", |b| {
        b.iter(|| path_is_active(black_box("/users-admin"), black_box("/users"), false));
    });
}

// Loader-outcome authoring seam (docs/feature-parity.md §1.2): the wrap the
// `define_route!` factory pipes every awaited loader value through. The
// Data arm allocates one `Arc` (the payload's `AnyData` box); the outcome
// passthrough arms are move-only.
fn bench_into_loader_outcome(c: &mut Criterion) {
    use navi_router::{IntoLoaderOutcome, redirect};
    c.bench_function("loader/into_loader_outcome_data", |b| {
        b.iter(|| {
            let value: Result<String, String> = Ok(black_box("payload".to_string()));
            value.into_loader_outcome()
        });
    });
    c.bench_function("loader/into_loader_outcome_redirect", |b| {
        b.iter(|| {
            let value = LoaderOutcome::<String>::Redirect(redirect(black_box("/about")));
            value.into_loader_outcome()
        });
    });
}

fn bench_navigation(c: &mut Criterion) {
    // Replace navigations through the shared handle: one entry of history,
    // the full per-navigation adapter path (event dispatch, match, state).
    // The event log is cleared periodically to bound harness memory; the
    // push itself stays inside the measured path.
    c.bench_function("adapter/navigate_about", |b| {
        let handle = setup();
        let mut i = 0usize;
        b.iter(|| {
            handle.update(|state| {
                state.navigate(
                    Location::new("/about"),
                    &NavigateOptions {
                        replace: true,
                        ..NavigateOptions::default()
                    },
                );
            });
            i += 1;
            if i.is_multiple_of(1024) {
                handle.events().clear();
            }
        });
    });
}

fn bench_loader_status(c: &mut Criterion) {
    // One navigation loader left in flight (the queued bench host never
    // drains): the status map holds a `Loading` entry for `home`, so the
    // measured hit path is the per-frame devtools badge lookup.
    let handle = setup();
    handle.update(|state| {
        state.register_loader_factory(
            "home",
            Arc::new(
                |_params: &HashMap<String, String>, _search: &serde_json::Value| {
                    rs_query::Query::new(
                        rs_query::QueryKey::new("navi_loader")
                            .with("route", "home")
                            .with("params", "null"),
                        || async move { Ok(LoaderOutcome::Data(AnyData::new("home".to_string()))) },
                    )
                },
            ),
        );
        state.navigate(Location::new("/"), &NavigateOptions::default());
    });
    c.bench_function("state/loader_status_for_route_hit", |b| {
        b.iter(|| handle.read().loader_status_for_route(black_box("home")));
    });
    c.bench_function("state/loader_status_for_route_idle", |b| {
        b.iter(|| handle.read().loader_status_for_route(black_box("about")));
    });
}

fn bench_loader_cancel_and_error(c: &mut Criterion) {
    // Per-frame costs of the loader error/cancellation seams
    // (docs/feature-parity.md loaders row). The parked bench host never
    // runs fetches, so a spawned loader's badge stays `Loading` — the
    // error *hit* path is covered by `navi-test` instead. Measured here:
    // the leaf-first healthy-chain probe behind `ErrorBoundary` (the
    // per-frame miss path) and the cancellation registry's miss lookup.
    let handle = setup();
    handle.update(|state| {
        state.navigate(Location::new("/users/1"), &NavigateOptions::default());
    });
    c.bench_function("state/current_loader_error_none", |b| {
        // Healthy chain: the probe walks every chain id and misses.
        b.iter(|| handle.read().current_loader_error().is_none());
    });
    c.bench_function("state/cancel_loader_miss", |b| {
        b.iter(|| {
            handle.update(|state| state.cancel_loader(black_box("about")));
        });
    });
}

fn bench_intent_preload_registry(c: &mut Criterion) {
    // Hover-intent lifecycle (docs/feature-parity.md §3.2): the arm →
    // commit pair the `Link` runs once the intent delay elapses with the
    // pointer still over the link, and the cancel/supersede paths that
    // drop it. The parked bench host never runs fetches, so the measured
    // loop is the registry work plus the spawn-park alone.
    let handle = setup();
    let target = Location::new("/about");
    c.bench_function("state/intent_arm_commit", |b| {
        b.iter(|| {
            handle.update(|state| {
                let generation = state.arm_intent_preload(black_box("/about"));
                state.commit_intent_preload(black_box("/about"), generation, &target);
            });
        });
    });
    c.bench_function("state/intent_arm_cancel", |b| {
        b.iter(|| {
            handle.update(|state| {
                state.arm_intent_preload(black_box("/about"));
                state.cancel_intent_preload(black_box("/about"));
            });
        });
    });
    c.bench_function("state/intent_arm_supersede", |b| {
        // The pointer moves to another link: the new arm supersedes the
        // departed href's armed intent (the mouse-leave signal).
        b.iter(|| {
            handle.update(|state| {
                state.arm_intent_preload(black_box("/users/a"));
                state.arm_intent_preload(black_box("/about"));
            });
        });
    });
}

criterion_group!(
    benches,
    bench_read_state,
    bench_scroll_positions,
    bench_path_is_active,
    bench_into_loader_outcome,
    bench_navigation,
    bench_loader_status,
    bench_loader_cancel_and_error,
    bench_intent_preload_registry
);
criterion_main!(benches);
