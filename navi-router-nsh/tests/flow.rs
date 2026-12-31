//! End-to-end flow of the NSH adapter on the headless engine: provider,
//! outlet, link and OS back interception.

use std::collections::HashMap;

use navi_router::{LoaderMode, Location, RouteNode, RoutePattern, RouteTree, RouterOptions};
use navi_router_nsh::{NshRouter, link, outlet, router_provider};
use nsh_core::prelude::*;
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, windowed_root};

fn node(id: &str, pattern: &str) -> RouteNode {
    RouteNode {
        id: id.to_string(),
        pattern: RoutePattern::parse(pattern),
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

fn tree() -> RouteTree {
    RouteTree::from_nodes([node("home", "/"), node("detail", "/detail")])
}

#[component]
fn TestApp() -> impl IntoElement {
    let router = NshRouter::new(tree(), Location::new("/"), RouterOptions::default());
    router.register("home", |ctx| {
        view()
            .child(text("Home"))
            .child(link(&ctx.router, "/detail", text("Go detail")))
            .into_element()
    });
    router.register("detail", |ctx| {
        view()
            .child(text("Detail"))
            .child(link(&ctx.router, "/", text("Back home")))
            .into_element()
    });
    router_provider(router, |router| outlet(router))
}

#[test]
fn link_navigates_and_os_back_pops_navi_history() {
    let mut app = Headless::start(EngineConfig::new(windowed_root::<TestApp>())).unwrap();
    app.wait_for("Home").unwrap();
    app.press("Go detail").unwrap();
    app.wait_for("Detail").unwrap();
    app.back().unwrap();
    app.wait_for("Home").unwrap();
}
