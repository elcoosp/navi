//! End-to-end glue flow on the headless engine: host refresh through the
//! revision signal, explicit surface handle, OS back interception and the
//! generic quoin `Node` provider built from `navi-router`.

use std::collections::HashMap;

use navi_nsh::NshRouter;
use navi_router::{
    LoaderMode, Location, Outlet, RouteNode, RoutePattern, RouteTree, RouterOptions,
    register_route_component,
};
use nsh_core::prelude::*;
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, windowed_root};
use quoin_ui::Node;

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
    router.intercept_os_back();
    register_route_component("home", || Node::div().child("Home node").build());
    register_route_component("detail", || Node::div().child("Detail node").build());
    let revision = router.revision();
    dynamic(move || {
        let _ = revision.as_nsh().get();
        let path = router.location().pathname;
        let press_router = router.clone();
        view()
            .child(text(path))
            .child(
                view()
                    .focusable(true)
                    .on_press(move |_: &()| press_router.push("/detail"))
                    .child(text("Go detail")),
            )
            .into_element()
    })
}

#[test]
fn os_back_pops_navi_history_and_host_refreshes_signal() {
    let mut app = Headless::start(EngineConfig::new(windowed_root::<TestApp>())).unwrap();
    app.wait_for("Go detail").unwrap();
    app.press("Go detail").unwrap();
    app.wait_for("/detail").unwrap();
    app.back().unwrap();
    app.wait_for("/").unwrap();
    let _ = Outlet::new();
}

#[test]
fn provider_node_builds_the_generic_components() {
    #[component]
    fn ProviderApp() -> impl IntoElement {
        let router = NshRouter::new(tree(), Location::new("/"), RouterOptions::default());
        register_route_component("home", || Node::div().child("Home node").build());
        let provider = router.provider_node(|| Outlet::new().build());
        let _ = provider;
        text("ok").into_element()
    }

    let mut app = Headless::start(EngineConfig::new(windowed_root::<ProviderApp>())).unwrap();
    app.wait_for("ok").unwrap();
}

#[test]
fn address_of_is_relative_path_query_hash() {
    let location = Location::new("/users?page=2#top");
    assert_eq!(navi_nsh::address_of(&location), "/users?page=2#top");
    assert_eq!(navi_nsh::address_of(&Location::new("/")), "/");
}
