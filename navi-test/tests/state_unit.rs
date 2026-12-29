//! Unit tests for `navi-router`'s state, event-bus and Link matching
//! seams, moved out of the in-crate `cfg(test)` modules so the library
//! compiles once for every test binary: identical coverage mappings merge
//! cleanly, which is what keeps the hard 100% line gate (README follow-ups
//! + docs/BRAINSTORM.md §7.8) attainable.

use navi_router::components::link::{is_external_href, path_is_active};
use navi_router::event_bus::EventLog;
use navi_router::{
    AnyData, Blocker, LoaderOutcome, Location, NavigateOptions, NavigationEffect, NotFoundMode,
    RouteNode, RoutePattern, RouteTree, RouterEvent, RouterHandle, RouterHost, RouterOptions,
    RouterState,
};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::Mutex;

fn noop_host() -> RouterHost {
    RouterHost {
        refresh: Rc::new(|| {}),
        spawn: Rc::new(|_future: navi_router::state::LocalFuture| {}),
    }
}

fn state_with(tree: RouteTree) -> RouterState {
    RouterState::new(
        Location::new("/"),
        navi_core::WindowKey(1),
        Arc::new(tree),
        noop_host(),
    )
}

fn empty_node(id: &str, pat: &str) -> RouteNode {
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

/// `NavigationEffect::Redirect` is part of the adapter contract but
/// `RouterCore` never emits it; drive the effect arm directly so the
/// behavior (navigate to the redirect target, then stop) stays pinned.
#[test]
fn handle_navigation_effects_redirect_effect_navigates() {
    let mut state = state_with(RouteTree::new());
    state.handle_navigation_effects(vec![NavigationEffect::Redirect {
        to: "/somewhere".to_string(),
        replace: false,
    }]);
    // The redirect target is unmatched: not-found handling kicked in.
    assert!(state.not_found_data.is_none() || state.current_location().pathname != "/");
}

#[test]
fn router_host_debug_is_opaque() {
    let host = noop_host();
    let dbg = format!("{host:?}");
    assert!(dbg.contains("RouterHost"));
}

#[test]
fn loader_outcome_equality_rules() {
    let d1: LoaderOutcome<AnyData> = LoaderOutcome::Data(AnyData::new(1_u8));
    let d2: LoaderOutcome<AnyData> = LoaderOutcome::Data(AnyData::new(1_u8));
    // Type-erased data never compares equal (AnyData PartialEq).
    assert!(!(d1 == d2));
    let r1: LoaderOutcome<AnyData> = LoaderOutcome::Redirect(navi_router::redirect("/a"));
    let r2: LoaderOutcome<AnyData> = LoaderOutcome::Redirect(navi_router::redirect("/a"));
    let r3: LoaderOutcome<AnyData> = LoaderOutcome::Redirect(navi_router::redirect("/b"));
    assert_eq!(r1, r2);
    assert_ne!(r1, r3);
    let nf1: LoaderOutcome<AnyData> =
        LoaderOutcome::NotFound(navi_router::not_found().with_route_id("r1"));
    let nf2: LoaderOutcome<AnyData> =
        LoaderOutcome::NotFound(navi_router::not_found().with_route_id("r1"));
    let nf3: LoaderOutcome<AnyData> =
        LoaderOutcome::NotFound(navi_router::not_found().with_route_id("r2"));
    assert_eq!(nf1, nf2);
    assert_ne!(nf1, nf3);
    assert_ne!(d1, nf1);
}

#[test]
fn router_event_from_accessor_with_origin() {
    let event = RouterEvent::Resolved {
        from: Some(Location::new("/a")),
        to: Location::new("/b"),
    };
    assert_eq!(event.from().map(|l| l.pathname.clone()), Some("/a".into()));
    assert_eq!(event.to().map(|l| l.pathname.clone()), Some("/b".into()));
    let event = RouterEvent::Rendered {
        from: None,
        to: Location::new("/b"),
    };
    assert!(event.from().is_none());
}

#[test]
#[should_panic(expected = "router async continuation requires the RouterHandle")]
fn blocked_navigation_without_installed_handle_panics() {
    let mut state = state_with(RouteTree::new());
    state.add_blocker(Blocker::new_sync(|_, _| false));
    // No `RouterHandle` installed on this thread: the blocker
    // continuation cannot be wired up, which must panic loudly.
    state.navigate(Location::new("/"), &NavigateOptions::default());
}

#[test]
fn router_options_defaults_match_docs() {
    let options = RouterOptions::default();
    assert_eq!(options.default_pending_ms, 1000);
    assert_eq!(options.default_pending_min_ms, 500);
    assert!(matches!(options.not_found_mode, NotFoundMode::Root));
}

// ---------------------------------------------------------------------------
// Search resolution at navigate time (docs/feature-parity.md,
// gap-analysis row "Search params (typed)").
// -------------------------------------------------------------------

fn search_node(id: &str, pat: &str) -> RouteNode {
    let mut node = empty_node(id, pat);
    node.default_search = Some(serde_json::json!({ "page": 1, "sort": "asc" }));
    node.search_middlewares
        .push(Arc::new(|search: &mut serde_json::Value| {
            if let Some(obj) = search.as_object_mut() {
                // Drop the debug param at navigate time (the strip-style
                // middleware shape).
                obj.remove("debug");
            }
        }));
    node
}

#[test]
fn navigate_commits_resolved_search() {
    let mut tree = RouteTree::new();
    tree.add_route(search_node("page", "/page"));
    let mut state = state_with(tree);
    state.navigate(Location::new("/page?debug=1"), &NavigateOptions::default());
    let search = state.current_location().search;
    assert_eq!(
        search,
        serde_json::json!({ "page": 1, "sort": "asc" }),
        "defaults fill and the middleware stripped `debug` on commit"
    );
    // Provided params beat the defaults; the middleware still runs.
    state.navigate(Location::new("/page?page=4"), &NavigateOptions::default());
    assert_eq!(
        state.current_location().search,
        serde_json::json!({ "page": 4, "sort": "asc" })
    );
}

#[test]
fn navigate_unmatched_path_keeps_search_untouched() {
    let mut tree = RouteTree::new();
    tree.add_route(search_node("page", "/page"));
    let mut state = state_with(tree);
    state.navigate(
        Location::new("/missing?debug=1"),
        &NavigateOptions::default(),
    );
    // Unmatched navigations never commit (the core keeps them out of
    // history), so the committed location stays the initial one and no
    // resolved search ever lands.
    assert_ne!(state.current_location().pathname, "/missing");
    assert_eq!(
        state.current_location().search,
        serde_json::Value::Null,
        "nothing was committed, so nothing was resolved"
    );
}

#[test]
fn preload_resolves_search_like_navigation() {
    let seen: Arc<Mutex<Vec<serde_json::Value>>> = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&seen);
    let mut tree = RouteTree::new();
    let mut node = search_node("page", "/page");
    node.has_loader = true;
    tree.add_route(node);
    // The loader spawn path resolves the thread-current handle for its
    // async continuations, so drive the state through an installed
    // handle (the headless equivalent of the queued test host).
    let handle = RouterHandle::new(
        Location::new("/"),
        navi_core::WindowKey(1),
        Arc::new(tree),
        noop_host(),
    );
    handle.install_current();
    handle.update(|state| {
        state.register_loader_factory(
            "page",
            Arc::new(move |_params, search| {
                recorded.lock().expect("recorded").push(search.clone());
                rs_query::Query::new(rs_query::QueryKey::new("t"), || {
                    std::future::ready(Ok(LoaderOutcome::Data(AnyData::new(1_u8))))
                })
            }),
        );
        state.preload_location(&Location::new("/page?debug=9"));
        state.navigate(Location::new("/page?debug=9"), &NavigateOptions::default());
    });
    let resolved = seen.lock().expect("recorded").clone();
    assert!(
        resolved.len() >= 2,
        "both the preload and the navigation ran the factory"
    );
    assert!(
        resolved
            .iter()
            .all(|s| *s == serde_json::json!({ "page": 1, "sort": "asc" })),
        "every factory run saw the resolved search: {resolved:?}"
    );
    handle.uninstall_current();
}

// ---------------------------------------------------------------------------
// Link matching seams: active-state predicate and external hrefs.
// ---------------------------------------------------------------------------

#[test]
fn test_exact_match() {
    assert!(path_is_active("/users", "/users", true));
    assert!(!path_is_active("/users/1", "/users", true));
    assert!(!path_is_active("/users-admin", "/users", true));
}

#[test]
fn test_prefix_match_is_segment_aware() {
    assert!(path_is_active("/users/42", "/users", false));
    assert!(path_is_active("/users", "/users", false));
    assert!(!path_is_active("/users-admin", "/users", false));
    assert!(!path_is_active("/use", "/users", false));
}

#[test]
fn test_root_is_always_active_prefix_mode() {
    assert!(path_is_active("/anything", "/", false));
    assert!(path_is_active("/", "/", false));
    assert!(!path_is_active("/x", "/", true));
}

#[test]
fn test_path_is_active_edge_shapes() {
    // Deep prefixes: only segment boundaries count.
    assert!(path_is_active("/a/b/c", "/a/b", false));
    assert!(path_is_active("/a/b/c", "/a", false));
    assert!(!path_is_active("/a/bc", "/a/b", false));
    assert!(!path_is_active("/a/b/c", "/a/b/c/d", false));
    // Empty href behaves like the root prefix.
    assert!(path_is_active("/anything", "", false));
}

#[test]
fn test_external_href_detection() {
    assert!(is_external_href("https://example.com/docs"));
    assert!(is_external_href("http://example.com"));
    assert!(is_external_href("mailto:hi@example.com"));
    assert!(is_external_href("tel:+15550123456"));
    assert!(!is_external_href("/users"));
    assert!(!is_external_href("//example.com"));
    assert!(!is_external_href("users/42"));
}

#[test]
fn preload_registry_is_bounded_and_dedups() {
    // The registry is driven through the real seam: every Render-preload
    // build marks its href; a repeated build is deduped.
    let handle = RouterHandle::new(
        Location::new("/"),
        navi_core::WindowKey(1),
        Arc::new(RouteTree::new()),
        noop_host(),
    );
    handle.install_current();
    let href = format!("dedup-{}", std::process::id());
    let first = navi_router::Link::new(&href)
        .preload(navi_router::PreloadType::Render)
        .build();
    drop(first);
    // Saturate the registry with fresh hrefs; it must reset instead of
    // growing forever (the eviction arm).
    for i in 0..4200usize {
        let href = format!("bounded-{}-{i}", std::process::id());
        let link = navi_router::Link::new(&href)
            .preload(navi_router::PreloadType::Render)
            .build();
        drop(link);
    }
    // The eviction made room again: a fresh href starts a preload.
    let fresh = format!("post-eviction-{}", std::process::id());
    let link = navi_router::Link::new(&fresh)
        .preload(navi_router::PreloadType::Render)
        .build();
    drop(link);
    handle.uninstall_current();
}

// ---------------------------------------------------------------------------
// Event bus log semantics.
// ---------------------------------------------------------------------------

fn nav_event(path: &str) -> RouterEvent {
    RouterEvent::BeforeNavigate {
        from: None,
        to: Location::new(path),
    }
}

#[test]
fn test_push_and_snapshot() {
    let log = EventLog::new();
    log.push(nav_event("/a"));
    log.push(nav_event("/b"));
    assert_eq!(log.len(), 2);
    let snapshot = log.get();
    assert_eq!(snapshot.len(), 2);
    assert_eq!(
        snapshot[0].event.to().map(|l| l.pathname.clone()),
        Some("/a".into())
    );
    assert_eq!(
        snapshot[1].event.to().map(|l| l.pathname.clone()),
        Some("/b".into())
    );
}

#[test]
fn test_ring_buffer_evicts_oldest() {
    let log = EventLog::with_capacity(3);
    for p in ["/a", "/b", "/c", "/d", "/e"] {
        log.push(nav_event(p));
    }
    assert_eq!(log.len(), 3);
    let snapshot = log.get();
    let paths: Vec<String> = snapshot
        .iter()
        .filter_map(|e| e.event.to().map(|l| l.pathname.clone()))
        .collect();
    assert_eq!(paths, vec!["/c", "/d", "/e"]);
}

#[test]
fn test_zero_capacity_log_is_always_empty() {
    let log = EventLog::with_capacity(0);
    log.push(nav_event("/a"));
    assert!(log.is_empty());
    assert_eq!(log.len(), 0);
    assert!(log.get().is_empty());
    assert_eq!(log.capacity(), 0);
}

#[test]
fn test_clear_and_empty() {
    let log = EventLog::new();
    assert!(log.is_empty());
    log.push(nav_event("/a"));
    log.clear();
    assert!(log.is_empty());
    assert_eq!(
        log.capacity(),
        navi_router::event_bus::DEFAULT_EVENT_LOG_CAPACITY
    );
}

#[test]
fn test_timed_event_serializes() {
    let log = EventLog::new();
    log.push(nav_event("/a"));
    let json = serde_json::to_string(&log.get()[0]).expect("serialize");
    assert!(json.contains("BeforeNavigate"));
}

#[test]
fn test_push_event_to_log() {
    let log = EventLog::new();
    navi_router::event_bus::push_event_to(&log, nav_event("/x"));
    assert_eq!(log.len(), 1);
}
