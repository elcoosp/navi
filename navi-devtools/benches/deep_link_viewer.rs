//! Benchmarks the Deep Links viewer's per-render path (nexum-plan.md
//! Chunk 2, `DevTools Deep Link Viewer`). The State tab re-renders the
//! section on every panel refresh, so the measured cost — snapshotting the
//! bounded log (128 records) and projecting it into quoin `Node` rows —
//! is what the panel adds per frame while it is open.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use criterion::{Criterion, criterion_group, criterion_main};
use navi_core::WindowKey;
use navi_devtools::deep_link_viewer::render_section;
use navi_router::deep_link::{self, Config};
use navi_router::{
    LoaderMode, Location, RouteNode, RoutePattern, RouteTree, RouterHandle, RouterHost,
};

fn noop_host() -> RouterHost {
    RouterHost {
        refresh: Rc::new(|| {}),
        spawn: Rc::new(|_future: navi_router::state::LocalFuture| {}),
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

/// Fills the attempt log to its capacity through the real pipeline:
/// install + hub push + `poll` (which navigates the installed router and
/// records every processed URL).
fn setup_full_log() {
    let handle = RouterHandle::new(
        Location::new("/"),
        WindowKey(1),
        Arc::new(RouteTree::from_nodes(vec![node("user", "/users/$id")])),
        noop_host(),
    );
    handle.install_current();
    deep_link::install(Config::new(["naviapp"])).expect("valid config");
    {
        let deep_links = deep_link::try_current().expect("installed");
        for i in 0..128 {
            deep_links
                .lock()
                .hub()
                .push_url(format!("naviapp://open/users/{i}"));
        }
    }
    deep_link::poll();
}

fn bench_render_section(c: &mut Criterion) {
    setup_full_log();
    let on_clear: Rc<dyn Fn()> = Rc::new(|| {});

    c.bench_function("deep_link_viewer/render_section_full_log", |b| {
        b.iter(|| render_section(&on_clear));
    });
}

criterion_group!(benches, bench_render_section);
criterion_main!(benches);
