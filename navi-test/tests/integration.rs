//! End-to-end tests for the Navi router: core re-exports, macro expansion,
//! and headless integration tests for `RouterState` driven through the
//! quoin-based `RouterHandle` / `RouterHost` seam.
//!
//! The pre-migration suite ran these against a gpui `TestAppContext`; the
//! post-migration crate is GUI-framework agnostic, so the same scenarios
//! run against a queued test host (`run_until_parked` drains spawned
//! continuations exactly like the old executor queue).
#![recursion_limit = "256"]

use futures::executor::block_on;
pub use navi_router::state::LocalFuture;
use navi_router::*;
use quoin_ui::Node;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

// ---------------------------------------------------------------------------
// Route node helper (kept local to keep the tree tests self-contained).
// ---------------------------------------------------------------------------

fn node(id: &str, pat: &str) -> RouteNode {
    RouteNode {
        id: id.to_string(),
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

// ---------------------------------------------------------------------------
// Core re-export / matching tests.
// ---------------------------------------------------------------------------

#[test]
fn test_route_matching() {
    let mut tree = RouteTree::new();
    tree.add_route(node("test", "/test"));
    let (params, matched) = tree.match_path("/test").expect("match");
    assert_eq!(matched.id, "test");
    assert!(params.is_empty());
}

#[test]
fn test_navigation_blocker_sync() {
    let blocker = Blocker::new_sync(|_, _| true);
    let from = Location::new("/from");
    let to = Location::new("/to");
    let allow = block_on(blocker.should_allow(&from, &to));
    assert!(!allow);
}

#[test]
fn test_router_core_effects_via_reexports() {
    let mut tree = RouteTree::new();
    tree.add_route(node("a", "/a"));
    let mut core =
        navi_router::RouterCore::new(Location::new("/"), std::sync::Arc::new(tree.clone()));
    let effects = core.navigate(Location::new("/a"), &NavigateOptions::default());
    assert_eq!(effects.len(), 1);
    assert!(matches!(effects[0], NavigationEffect::NotifyListeners));
    // Re-exported helpers.
    let r = redirect("/x");
    assert_eq!(r.to, "/x");
    let nf = not_found().with_route_id("a");
    assert_eq!(nf.route_id.as_deref(), Some("a"));
    // `RouterCore` is reachable through the adapter crate too.
    assert_eq!(core.route_tree().len(), 1);
}

/// Chunk 7.3 acceptance (`feature-parity-detailed-plan.md`, Task 7.3): an
/// optional-segment route — the pattern the codegen now emits for
/// `{-$param}.rs` files — is navigable with the segment and captures the
/// param; without the segment it is not matched (the core pins this in
/// `test_opt_skip`), so `RouterCore` reports `NotFound`.
#[test]
fn test_optional_segment_navigation_end_to_end() {
    let mut tree = RouteTree::new();
    tree.add_route(node("users_optional", "/users/{-$id}"));
    let mut core =
        navi_router::RouterCore::new(Location::new("/"), std::sync::Arc::new(tree.clone()));

    let effects = core.navigate(Location::new("/users/42"), &NavigateOptions::default());
    assert!(matches!(effects[0], NavigationEffect::NotifyListeners));
    let (params, matched) = core.current_match_ref().expect("matched with segment");
    assert_eq!(matched.id, "users_optional");
    assert_eq!(params.get("id").map(String::as_str), Some("42"));

    let before = core.current_match_ref().map(|(_, node)| node.id.clone());
    let effects = core.navigate(Location::new("/users"), &NavigateOptions::default());
    assert!(
        matches!(effects[0], NavigationEffect::NotFound { .. }),
        "bare path is not matched by an optional-only tree"
    );
    assert_eq!(
        core.current_match_ref().map(|(_, node)| node.id.clone()),
        before,
        "current_match is unchanged after a NotFound navigation"
    );
}

#[test]
fn test_validate_search_reexported() {
    use navi_router::{ValidateSearch, ValidationError, ValidationResult};
    #[derive(Debug, Default)]
    struct S;
    impl ValidateSearch for S {
        fn validate(_raw: &HashMap<String, String>) -> ValidationResult<Self> {
            Ok(S)
        }
        fn to_query(&self) -> HashMap<String, String> {
            HashMap::new()
        }
    }
    let raw: HashMap<String, String> = HashMap::new();
    assert!(S::validate(&raw).is_ok());
    let err = ValidationError {
        field: Some("f".into()),
        message: "m".into(),
    };
    assert_eq!(err.to_string(), "f: m");
}

#[test]
fn test_location_roundtrip_via_reexports() {
    let loc = Location::from_parts("/a", serde_json::json!({"x": 1}), "#h");
    let url = loc.to_url("https://test.dev");
    assert!(url.contains("x=1"));
    assert!(url.ends_with("#h"));
    let back = Location::from_url(&url).expect("parse");
    assert_eq!(back.pathname, "/a");
    // `from_url` keeps query values as strings (no type coercion).
    assert_eq!(back.search["x"], serde_json::json!("1"));
}

// ---------------------------------------------------------------------------
// Macro expansion tests: define_route! / define_router! compile and produce
// the expected metadata. Routes register framework-agnostic `node:`
// constructors — no GUI framework anywhere.
// ---------------------------------------------------------------------------

mod macro_routes {
    use navi_macros::{define_route, define_router};
    use quoin_ui::Node;
    use serde::Deserialize;

    #[derive(Clone, Debug, Default, Deserialize)]
    pub struct MacroParams {
        pub id: String,
    }

    define_route!(
        MacroHome,
        path: "/",
        is_index: true,
        node: || Node::div().build()
    );
    define_route!(
        MacroUser,
        path: "/users/$id",
        params: MacroParams,
        node: || Node::div().build(),
        stale_time: std::time::Duration::from_secs(30),
        gc_time: std::time::Duration::from_secs(120),
    );
    define_route!(
        MacroGuarded,
        path: "/guarded",
        node: || Node::div().build(),
        before_load: |ctx: navi_router::route_tree::BeforeLoadContext| async move {
            let _ = ctx.location.pathname.as_str();
            navi_router::route_tree::BeforeLoadResult::Ok
        },
        on_enter: |_loc: &navi_router::Location| {
            // no-op
        },
    );

    /// Typed search params for the `default_search` / `search_middleware`
    /// route: after resolution both fields are always present.
    #[derive(Clone, Debug, Default, Deserialize)]
    pub struct SearchedParams {
        pub page: i64,
        pub sort: String,
    }

    define_route!(
        MacroSearched,
        path: "/searched",
        search: SearchedParams,
        node: || Node::div().build(),
        loader: |(): ()| async move {
            Ok::<_, Box<dyn std::error::Error + Send + Sync>>(serde_json::json!({ "loaded": true }))
        },
        // docs/feature-parity.md, "Search params (typed)" row:
        // `defaultSearch` fills missing params at navigate time…
        default_search: serde_json::json!({ "page": 1, "sort": "asc" }),
        // …and the middleware runs on the committed value (strips the
        // internal `debug` param, the strip-style middleware shape).
        search_middleware: |search: &mut serde_json::Value| {
            if let Some(obj) = search.as_object_mut() {
                obj.remove("debug");
            }
        },
    );

    // docs/feature-parity.md, Gap Analysis row "Parallel / waterfall
    // loader control": the `loader_mode` key carries the route's loader
    // execution mode onto the built node.
    define_route!(
        MacroWaterfall,
        path: "/wf",
        node: || Node::div().build(),
        loader: |(): ()| async move {
            Ok::<_, Box<dyn std::error::Error + Send + Sync>>(serde_json::json!({ "wf": true }))
        },
        loader_mode: navi_router::LoaderMode::Waterfall,
    );

    define_router!(
        MacroHome,
        MacroUser,
        MacroGuarded,
        MacroSearched,
        MacroWaterfall
    );
}

#[test]
fn test_define_route_metadata() {
    use macro_routes::*;
    assert_eq!(MacroHome::path(), "/");
    assert_eq!(MacroHome::name(), "MacroHome");
    let home_node = MacroHome::build_node();
    assert!(home_node.is_index);
    assert!(!home_node.is_layout);
    assert!(!home_node.has_loader);

    let user_node = MacroUser::build_node();
    assert_eq!(user_node.pattern.raw, "/users/$id");
    assert!(
        user_node
            .pattern
            .segments
            .iter()
            .any(navi_router::Segment::is_dynamic)
    );

    let guarded_node = MacroGuarded::build_node();
    assert!(guarded_node.before_load.is_some());

    // The `loader_mode` key lands on the node (Parallel / waterfall
    // loader control row); routes without the key default to Parallel.
    assert_eq!(
        MacroWaterfall::build_node().loader_mode,
        navi_router::LoaderMode::Waterfall
    );
    assert_eq!(
        MacroHome::build_node().loader_mode,
        navi_router::LoaderMode::Parallel
    );
}

/// The `default_search` / `search_middleware` `define_route!` keys reach
/// the built node (docs/feature-parity.md, "Search params (typed)" row).
#[test]
fn test_define_route_search_keys_reach_the_node() {
    use macro_routes::*;
    let node = MacroSearched::build_node();
    assert_eq!(
        node.default_search,
        Some(serde_json::json!({ "page": 1, "sort": "asc" })),
        "default_search lands on the node"
    );
    assert_eq!(
        node.search_middlewares.len(),
        1,
        "search_middleware becomes the node's middleware chain"
    );
    // A route without the keys carries none (the macro's defaults).
    let plain = MacroGuarded::build_node();
    assert!(plain.default_search.is_none());
    assert!(plain.search_middlewares.is_empty());
}

#[test]
fn test_define_route_params_deserialize() {
    use macro_routes::*;
    use navi_router::RouteDef;
    let raw: HashMap<String, String> = [("id".to_string(), "42".to_string())].into_iter().collect();
    let json = serde_json::to_value(raw).expect("json");
    let params: <MacroUser as RouteDef>::Params =
        serde_json::from_value(json).expect("deserialize");
    assert_eq!(params.id, "42");
}

#[test]
fn test_define_router_tree() {
    use macro_routes::*;
    let tree = build_route_tree();
    assert_eq!(tree.len(), 5);
    let (params, matched) = tree.match_path("/users/7").expect("match");
    assert_eq!(matched.id, "MacroUser");
    assert_eq!(params.get("id").map(String::as_str), Some("7"));
    assert!(tree.validate().is_ok());
}

#[test]
fn test_define_router_enum() {
    use macro_routes::*;
    // Every generated variant is constructible and Debug-printable.
    let routes = [
        Route::MacroHome,
        Route::MacroUser,
        Route::MacroGuarded,
        Route::MacroSearched,
        Route::MacroWaterfall,
    ];
    assert_eq!(format!("{:?}", routes[0]), "MacroHome");
    assert!(matches!(routes[1], Route::MacroUser));
    assert!(matches!(routes[2], Route::MacroGuarded));
    assert!(matches!(routes[3], Route::MacroSearched));
    assert!(matches!(routes[4], Route::MacroWaterfall));
}

// ---------------------------------------------------------------------------
// Headless integration tests for RouterState via the queued test host.
// ---------------------------------------------------------------------------

/// A `RouterHost` seam that queues spawned futures until
/// [`QueuedHost::run_until_parked`] drains them — the headless equivalent
/// of the old executor queue.
#[derive(Default)]
struct QueuedHost {
    queue: Mutex<Vec<LocalFuture>>,
    refresh_count: AtomicUsize,
}

impl QueuedHost {
    fn host(self: &Rc<Self>) -> RouterHost {
        let queue = Rc::clone(self);
        let refresh = Rc::clone(self);
        let spawn_queue = Rc::clone(&queue);
        let spawn = Rc::new(move |future: LocalFuture| {
            spawn_queue.queue.lock().expect("queue").push(future);
        });
        RouterHost {
            refresh: Rc::new(move || {
                refresh.refresh_count.fetch_add(1, Ordering::SeqCst);
            }),
            spawn,
        }
    }

    /// Drains the queue: runs every spawned future to completion, including
    /// futures spawned while draining.
    fn run_until_parked(&self) {
        loop {
            let next = self.queue.lock().expect("queue").pop();
            match next {
                Some(future) => block_on(future),
                None => break,
            }
        }
    }

    /// Pops and runs a single queued future (test pacing for timer-ordered
    /// scenarios). Returns `false` when the queue was empty.
    fn run_next(&self) -> bool {
        let next = self.queue.lock().expect("queue").pop();
        match next {
            Some(future) => {
                block_on(future);
                true
            }
            None => false,
        }
    }
}

fn setup_router() -> (Rc<QueuedHost>, RouterHandle) {
    let queued = Rc::new(QueuedHost::default());
    let mut tree = RouteTree::new();
    tree.add_route(node("home", "/"));
    tree.add_route(node("about", "/about"));
    let mut user = node("user", "/users/$id");
    user.has_loader = true;
    tree.add_route(user);
    let handle = RouterHandle::new(
        Location::new("/"),
        navi_core::WindowKey(1),
        Arc::new(tree),
        queued.host(),
    );
    handle.install_current();
    (queued, handle)
}

fn flush() {
    // Keep the migration honest: async continuations are only observable
    // after the queue drains, mirroring `run_until_parked`.
    std::thread::yield_now();
}

#[test]
fn test_router_state_navigates() {
    let (queued, handle) = setup_router();
    handle.update(|state| {
        state.navigate(Location::new("/about"), &NavigateOptions::default());
    });
    queued.run_until_parked();
    flush();
    assert_eq!(handle.read().current_location().pathname, "/about");
    assert_eq!(
        handle.read().current_match.as_ref().expect("match").1.id,
        "about"
    );
}

#[test]
fn test_router_state_params_and_meta() {
    let (queued, handle) = setup_router();
    handle.update(|state| {
        state.navigate(Location::new("/users/9"), &NavigateOptions::default());
    });
    queued.run_until_parked();
    let state = handle.read();
    let (params, node) = state.current_match.as_ref().expect("match");
    assert_eq!(params.get("id").map(String::as_str), Some("9"));
    assert_eq!(node.id, "user");
    assert!(node.has_loader);
}

#[test]
fn test_router_state_history_and_blockers() {
    let (queued, handle) = setup_router();
    handle.update(|state| {
        let blocker = Blocker::new_sync(|_, _| true);
        let id = state.add_blocker(blocker);
        assert_eq!(state.blockers.len(), 1);
        let _ = id;
    });
    handle.update(|state| {
        state.navigate(Location::new("/about"), &NavigateOptions::default());
    });
    // Blocker evaluation is async; park until it resolves.
    queued.run_until_parked();
    // Blocked navigation is pending, not committed.
    assert!(handle.read().is_blocked());
    assert!(handle.read().pending_navigation.is_some());
    assert_eq!(handle.read().current_location().pathname, "/");
    // Proceeding commits it, bypassing blockers.
    handle.update(RouterState::proceed);
    queued.run_until_parked();
    assert_eq!(handle.read().current_location().pathname, "/about");
    assert!(!handle.read().is_blocked());
    handle.update(|state| {
        let ids: Vec<_> = state.blockers.keys().copied().collect();
        for id in ids {
            state.remove_blocker(&id);
        }
        assert!(state.blockers.is_empty());
    });
}

#[test]
fn test_router_state_reset_block() {
    let (queued, handle) = setup_router();
    handle.update(|state| {
        state.add_blocker(Blocker::new_sync(|_, _| true));
    });
    handle.update(|state| {
        state.navigate(Location::new("/about"), &NavigateOptions::default());
    });
    queued.run_until_parked();
    assert!(handle.read().is_blocked());
    handle.update(RouterState::reset_block);
    assert!(!handle.read().is_blocked());
    assert_eq!(handle.read().current_location().pathname, "/");
}

// ---------------------------------------------------------------------------
// Blocker custom message — docs/feature-parity.md, gap-analysis row
// "Navigation guards / blockers": "Blocker cannot return a custom message;
// no async blocker". The async blocker landed earlier (§2.5); this pins the
// remaining noun: a decision-carrying blocker surfaces the message it
// returned, the message survives until the next commit, and a committed
// navigation clears it.
// ---------------------------------------------------------------------------

#[test]
fn test_blocker_custom_message_end_to_end() {
    use navi_router::BlockerDecision;

    let (queued, handle) = setup_router();
    handle.update(|state| {
        state.add_blocker(Blocker::new_decision(|_, _| async move {
            BlockerDecision::block().with_message("Unsaved changes")
        }));
    });
    handle.update(|state| {
        state.navigate(Location::new("/about"), &NavigateOptions::default());
    });
    queued.run_until_parked();
    assert!(handle.read().is_blocked());
    assert_eq!(
        handle.read().current_blocker_message(),
        Some("Unsaved changes"),
        "the blocked navigation surfaces the blocker's custom message"
    );
    assert_eq!(handle.read().current_location().pathname, "/");

    // A committed navigation (blockers bypassed) clears the message.
    handle.update(|state| {
        state.navigate(
            Location::new("/about"),
            &NavigateOptions {
                ignore_blocker: true,
                ..NavigateOptions::default()
            },
        );
    });
    queued.run_until_parked();
    assert_eq!(handle.read().current_location().pathname, "/about");
    assert_eq!(
        handle.read().current_blocker_message(),
        None,
        "committing a navigation clears the stale blocker message"
    );
}

#[test]
fn test_blocker_message_absent_for_plain_blockers() {
    let (queued, handle) = setup_router();
    handle.update(|state| {
        state.add_blocker(Blocker::new_sync(|_, _| true));
    });
    handle.update(|state| {
        state.navigate(Location::new("/about"), &NavigateOptions::default());
    });
    queued.run_until_parked();
    assert!(handle.read().is_blocked());
    assert_eq!(
        handle.read().current_blocker_message(),
        None,
        "bool-style blockers block without a message"
    );
}

#[test]
fn test_router_state_events_and_event_log() {
    let (queued, handle) = setup_router();
    navi_router::event_bus::init_event_log();
    let calls = Arc::new(AtomicUsize::new(0));
    let calls_clone = Arc::clone(&calls);
    handle.update(|state| {
        state.subscribe(move |_event| {
            calls_clone.fetch_add(1, Ordering::SeqCst);
        });
    });
    handle.update(|state| {
        state.navigate(Location::new("/about"), &NavigateOptions::default());
    });
    queued.run_until_parked();
    assert!(
        calls.load(Ordering::SeqCst) >= 2,
        "subscribe callbacks fired"
    );
    let log = navi_router::event_bus::get_event_log();
    assert!(
        !log.is_empty(),
        "global event log must record navigation events"
    );
    assert!(matches!(log[0].event, RouterEvent::BeforeNavigate { .. }));
    assert!(matches!(
        log.last().expect("nonempty").event,
        RouterEvent::Resolved { .. }
    ));
}

#[test]
fn test_router_state_replace_navigation() {
    let (queued, handle) = setup_router();
    // Replacing the initial entry must not grow the history.
    handle.update(|state| {
        state.navigate(
            Location::new("/about"),
            &NavigateOptions {
                replace: true,
                ..NavigateOptions::default()
            },
        );
    });
    queued.run_until_parked();
    assert!(!handle.read().can_go_back());
    assert_eq!(handle.read().current_location().pathname, "/about");
    // A push afterwards grows the history normally.
    handle.update(|state| {
        state.navigate(Location::new("/"), &NavigateOptions::default());
    });
    queued.run_until_parked();
    assert!(handle.read().can_go_back());
    assert_eq!(handle.read().current_location().pathname, "/");
}

#[test]
fn test_router_state_go_back_forward() {
    let (queued, handle) = setup_router();
    handle.update(|state| {
        state.navigate(Location::new("/about"), &NavigateOptions::default());
        assert!(state.can_go_back());
        state.back();
        assert_eq!(state.current_location().pathname, "/");
        state.forward();
        assert_eq!(state.current_location().pathname, "/about");
        state.go(-5);
        assert_eq!(state.current_location().pathname, "/");
    });
    queued.run_until_parked();
}

#[test]
fn test_router_state_not_found_path() {
    let (queued, handle) = setup_router();
    handle.update(|state| {
        state.not_found_data = Some(serde_json::json!({"hint": "x"}));
        state.navigate(Location::new("/nope"), &NavigateOptions::default());
    });
    queued.run_until_parked();
    // Navigating to an unknown path pushes /404 (no such route -> no match)
    // and records not_found_data.
    assert_eq!(
        handle.read().not_found_data,
        Some(serde_json::json!({"hint": "x"}))
    );
}

#[test]
fn test_router_state_loader_registration_and_keys() {
    let (_queued, handle) = setup_router();
    handle.update(|state| {
        state.register_loader_factory(
            "user",
            Arc::new(
                move |_params: &HashMap<String, String>, _search: &serde_json::Value| {
                    rs_query::Query::new(rs_query::QueryKey::new("test").with("k", "v"), || async {
                        Ok(LoaderOutcome::Data(AnyData::new("payload".to_string())))
                    })
                },
            ),
        );
    });
    let state = handle.read();
    assert!(
        state
            .query_client
            .get_query_data::<AnyData>(&rs_query::QueryKey::new("navi").with("x", "y"))
            .is_none(),
        "empty client starts with no data"
    );
}

#[test]
fn test_router_state_current_meta_empty() {
    let (queued, handle) = setup_router();
    handle.update(|state| {
        state.navigate(Location::new("/about"), &NavigateOptions::default());
    });
    queued.run_until_parked();
    assert!(handle.read().current_meta().is_empty());
}

#[test]
fn test_router_state_try_current_and_current() {
    let (_queued, handle) = setup_router();
    assert!(RouterHandle::try_current().is_some());
    assert_eq!(
        RouterHandle::current().read().current_location().pathname,
        "/"
    );
    drop(handle);
    RouterHandle::try_current().expect("installed handle stays current");
}

#[test]
fn test_navigator_navigates() {
    let (queued, _handle) = setup_router();
    let navigator = Navigator::new();
    navigator.push("/about");
    assert_eq!(
        RouterHandle::current().read().current_location().pathname,
        "/about"
    );
    navigator.push("/users/1");
    assert_eq!(
        RouterHandle::current().read().current_location().pathname,
        "/users/1"
    );
    navigator.back();
    assert_eq!(
        RouterHandle::current().read().current_location().pathname,
        "/about"
    );
    navigator.forward();
    assert_eq!(
        RouterHandle::current().read().current_location().pathname,
        "/users/1"
    );
    navigator.go(-2);
    assert_eq!(
        RouterHandle::current().read().current_location().pathname,
        "/"
    );
    navigator.replace("/about");
    assert_eq!(
        RouterHandle::current().read().current_location().pathname,
        "/about"
    );
    // Relative base resolution: "settings" against base "/users".
    let nav = Navigator::from_route("/users");
    nav.push("settings");
    assert_eq!(
        RouterHandle::current().read().current_location().pathname,
        "/users/settings"
    );
    assert!(Navigator::can_go_back());
    queued.run_until_parked();
}

#[test]
fn test_register_routes_from_define_router() {
    let (_queued, _handle) = setup_router();
    macro_routes::register_routes();
    // No panic == components/loaders registered without issue.
}

// ---------------------------------------------------------------------------
// Transactions (NavOp batches) and scroll-reset plumbing.
// ---------------------------------------------------------------------------

#[test]
fn test_router_state_transact() {
    let (queued, handle) = setup_router();
    handle.update(|state| {
        state.transact(&[
            NavOp::Push(Location::new("/about")),
            NavOp::Push(Location::new("/users/3")),
            NavOp::Back,
        ]);
    });
    queued.run_until_parked();
    let state = handle.read();
    // Two pushes + a back: cursor sits on /about.
    assert_eq!(state.current_location().pathname, "/about");
    assert!(state.can_go_forward());
    assert!(state.can_go_back());
    // current_match re-resolved by the traversal inside the transaction.
    assert_eq!(state.current_match.as_ref().expect("match").1.id, "about");
}

#[test]
fn test_router_state_transact_falls_back_with_blockers() {
    let (queued, handle) = setup_router();
    handle.update(|state| {
        state.add_blocker(Blocker::new_sync(|_, _| true));
    });
    handle.update(|state| {
        state.transact(&[NavOp::Push(Location::new("/about"))]);
    });
    // Fallback routes through `navigate`, so the blocker held it pending.
    queued.run_until_parked();
    assert!(handle.read().is_blocked());
    assert_eq!(handle.read().current_location().pathname, "/");
    handle.update(RouterState::proceed);
    queued.run_until_parked();
    assert_eq!(handle.read().current_location().pathname, "/about");
}

#[test]
fn test_navigator_transact() {
    let (queued, _handle) = setup_router();
    let navigator = Navigator::new();
    navigator.transact([
        NavOp::Push(Location::new("/about")),
        NavOp::Replace(Location::new("/users/8")),
    ]);
    queued.run_until_parked();
    assert_eq!(
        RouterHandle::current().read().current_location().pathname,
        "/users/8"
    );
    // Replace kept the history at 2 entries.
    assert!(!RouterHandle::current().read().can_go_forward());
}

#[test]
fn test_navigator_push_with_options_sets_scroll_reset() {
    let (queued, handle) = setup_router();
    let navigator = Navigator::new();
    let options = NavigateOptions {
        reset_scroll: Some(true),
        ..NavigateOptions::default()
    };
    navigator.push_location_with(Location::new("/about"), &options);
    queued.run_until_parked();
    // The one-shot flag set by the navigation is consumed exactly once.
    handle.update(|state| {
        assert!(state.take_scroll_reset());
        assert!(!state.take_scroll_reset());
    });
    // Without reset_scroll the flag stays clear.
    navigator.push_location(Location::new("/"));
    handle.update(|state| {
        assert!(!state.take_scroll_reset());
    });
}

#[test]
fn test_router_state_traversal_rematches() {
    let (queued, handle) = setup_router();
    handle.update(|state| {
        state.navigate(Location::new("/users/5"), &NavigateOptions::default());
    });
    queued.run_until_parked();
    handle.update(|state| {
        assert!(state.back());
        let matched = state.current_match.as_ref().expect("match");
        assert_eq!(matched.1.id, "home", "back must re-match the route");
    });
    handle.update(|state| {
        assert!(state.forward());
        let matched = state.current_match.as_ref().expect("match");
        assert_eq!(matched.1.id, "user", "forward must re-match the route");
    });
}

#[test]
fn test_router_state_spawns_loaders_via_host() {
    // The loader path spawns a continuation that writes the query cache and
    // refreshes; the queued host makes both observable headlessly.
    let (queued, handle) = setup_router();
    handle.update(|state| {
        state.register_loader_factory(
            "user",
            Arc::new(move |params: &HashMap<String, String>, _search: &serde_json::Value| {
                let id = params.get("id").cloned().unwrap_or_default();
                rs_query::Query::new(
                    rs_query::QueryKey::new("navi_loader")
                        .with("route", "user")
                        .with("params", id.clone()),
                    move || {
                        let id = id.clone();
                        async move { Ok(LoaderOutcome::Data(AnyData::new(format!("user-{id}")))) }
                    },
                )
            }),
        );
    });
    handle.update(|state| {
        state.navigate(Location::new("/users/42"), &NavigateOptions::default());
    });
    queued.run_until_parked();
    let state = handle.read();
    let key = rs_query::QueryKey::new("navi_loader")
        .with("route", "user")
        .with("params", "42");
    let cached = state.query_client.get_query_data::<AnyData>(&key);
    assert!(cached.is_some(), "loader result cached through the host");
    drop(state);
    assert!(
        queued.refresh_count.load(Ordering::SeqCst) > 0,
        "loader completion requested a repaint"
    );
}

// ---------------------------------------------------------------------------
// Search resolution at navigate time — docs/feature-parity.md, gap-analysis
// row "Search params (typed)": "No `defaultSearch`; no `loaderDeps`; no
// search middleware applied at navigate time". `loaderDeps` landed earlier
// (§1.4, pinned by the loaderDeps tests below); this test pins the two
// remaining nouns end-to-end through the real adapter seam: a macro-declared
// route (`default_search:` + `search_middleware:`) navigated through
// `RouterState::navigate` — the committed location, the typed `use_search!`
// deserialization and the loader factory all observe the same resolved
// value, and preloads resolve identically.
// ---------------------------------------------------------------------------

#[test]
fn test_default_search_and_middleware_end_to_end() {
    use macro_routes::{MacroSearched, SearchedParams};

    let queued = Rc::new(QueuedHost::default());
    let mut tree = RouteTree::new();
    tree.add_route(node("home", "/"));
    tree.add_route(MacroSearched::build_node());
    let handle = RouterHandle::new(
        Location::new("/"),
        navi_core::WindowKey(1),
        Arc::new(tree),
        queued.host(),
    );
    handle.install_current();
    let seen: Arc<Mutex<Vec<serde_json::Value>>> = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&seen);
    handle.update(|state| {
        state.register_loader_factory(
            "MacroSearched",
            Arc::new(move |_params, search| {
                recorded.lock().expect("seen lock").push(search.clone());
                rs_query::Query::new(
                    rs_query::QueryKey::new("navi_loader").with("route", "MacroSearched"),
                    || async { Ok(LoaderOutcome::Data(AnyData::new("data".to_string()))) },
                )
            }),
        );
    });

    // The loader factory observes the resolved search…
    handle.update(|state| {
        state.preload_location(&Location::new("/searched?debug=1"));
    });
    // …and the committed navigation lands the same resolved value.
    handle.update(|state| {
        state.navigate(
            Location::new("/searched?debug=1"),
            &NavigateOptions::default(),
        );
    });
    queued.run_until_parked();
    let committed = handle.read().current_location().search.clone();
    assert_eq!(
        committed,
        serde_json::json!({ "page": 1, "sort": "asc" }),
        "defaults fill and the middleware stripped `debug` on the commit"
    );
    // The typed `use_search!` deserialization reads the committed value.
    let typed: SearchedParams =
        serde_json::from_value(handle.read().current_search_value().clone())
            .expect("resolved search deserializes into the typed Search");
    assert_eq!(typed.page, 1);
    assert_eq!(typed.sort, "asc");
    // Preload and navigation both resolved identically (same cache key).
    let seen = seen.lock().expect("seen lock");
    assert_eq!(
        seen.as_slice(),
        [
            serde_json::json!({ "page": 1, "sort": "asc" }),
            serde_json::json!({ "page": 1, "sort": "asc" }),
        ],
        "preload and navigation observe the same resolved search"
    );
    drop(seen);
}

#[test]
fn test_link_node_builds_without_router() {
    // Links render (external + internal) even with no router installed.
    let external = Link::new("https://example.com").child("docs").build();
    assert!(matches!(external, Node::Div(_)));
    let internal = Link::new("/users").child("users").build();
    assert!(matches!(internal, Node::Div(_)));
}

#[test]
fn test_scroll_positions_store() {
    use navi_router::state::{ScrollPositions, canonical_search_key};
    let store = ScrollPositions::new();
    store.set_capacity(2);
    store.insert("/a".to_string(), 1.0);
    store.insert("/b".to_string(), 2.0);
    assert_eq!(store.get("/a"), Some(1.0));
    // Re-saving an existing key must not evict anything.
    store.insert("/b".to_string(), 20.0);
    store.insert("/c".to_string(), 3.0);
    // "/a" is oldest and evicted, "/b" kept because it was refreshed.
    assert_eq!(store.get("/a"), None);
    assert_eq!(store.get("/b"), Some(20.0));
    assert_eq!(store.get("/c"), Some(3.0));

    // Search-key canonicalization still ignores object order.
    let a = canonical_search_key(&serde_json::json!({"a": "1", "b": "2"}));
    let b = canonical_search_key(&serde_json::json!({"b": "2", "a": "1"}));
    assert_eq!(a, b);
    assert_eq!(a, "a=1&b=2");
}

// ---------------------------------------------------------------------------
// Lifecycle hooks (`on_enter` / `on_leave`) — docs/feature-parity.md §1.3.
//
// Acceptance criterion pinned from the plan: "Call `on_leave` for each route
// in the *previous* match that is not in the *next* match (set difference on
// route IDs), then call `on_enter` for each newly entered route, after
// navigation commits." Leave fires leaf→root (unmount order), enter fires
// root→leaf (mount order).
// ---------------------------------------------------------------------------

/// Shared hook log: route IDs appended by fired hooks.
type HookLog = Arc<Mutex<Vec<String>>>;

/// A route node whose lifecycle hooks append their id to the given logs.
fn hook_node(id: &str, pat: &str, entered: &HookLog, left: &HookLog) -> RouteNode {
    let mut n = node(id, pat);
    let entered_clone = Arc::clone(entered);
    let id_for_enter = id.to_string();
    n.on_enter = Some(Arc::new(move |_loc: &Location| {
        entered_clone
            .lock()
            .expect("hook log")
            .push(id_for_enter.clone());
    }));
    let left_clone = Arc::clone(left);
    let id_for_leave = id.to_string();
    n.on_leave = Some(Arc::new(move |_loc: &Location| {
        left_clone
            .lock()
            .expect("hook log")
            .push(id_for_leave.clone());
    }));
    n
}

/// Headless router over a custom tree (mirrors `setup_router`).
fn setup_with_routes(routes: Vec<RouteNode>) -> (Rc<QueuedHost>, RouterHandle) {
    let queued = Rc::new(QueuedHost::default());
    let mut tree = RouteTree::new();
    for route in routes {
        tree.add_route(route);
    }
    let handle = RouterHandle::new(
        Location::new("/"),
        navi_core::WindowKey(1),
        Arc::new(tree),
        queued.host(),
    );
    handle.install_current();
    (queued, handle)
}

fn log_ids(log: &HookLog) -> Vec<String> {
    std::mem::take(&mut log.lock().expect("hook log"))
}

#[test]
fn test_lifecycle_hooks_fire_on_commit() {
    let entered: HookLog = Arc::new(Mutex::new(Vec::new()));
    let left: HookLog = Arc::new(Mutex::new(Vec::new()));
    let mut dashboard = hook_node("dashboard", "/admin/dashboard", &entered, &left);
    dashboard.parent = Some("admin".into());
    let (queued, handle) = setup_with_routes(vec![
        hook_node("home", "/", &entered, &left),
        hook_node("admin", "/admin", &entered, &left),
        dashboard,
        hook_node("about", "/about", &entered, &left),
    ]);

    // Navigate into a nested route: the layout and the leaf both enter,
    // root→leaf; the initially-matched home route is left.
    handle.update(|state| {
        state.navigate(
            Location::new("/admin/dashboard"),
            &NavigateOptions::default(),
        );
    });
    assert_eq!(log_ids(&entered), vec!["admin", "dashboard"]);
    assert_eq!(log_ids(&left), vec!["home"]);

    // Navigate away: leaf→root leave, single enter for the target.
    handle.update(|state| {
        state.navigate(Location::new("/about"), &NavigateOptions::default());
    });
    assert_eq!(log_ids(&left), vec!["dashboard", "admin"]);
    assert_eq!(log_ids(&entered), vec!["about"]);
    queued.run_until_parked();
}

#[test]
fn test_lifecycle_hooks_set_difference_on_stayed_layout() {
    let entered: HookLog = Arc::new(Mutex::new(Vec::new()));
    let left: HookLog = Arc::new(Mutex::new(Vec::new()));
    let mut dashboard = hook_node("dashboard", "/admin/dashboard", &entered, &left);
    dashboard.parent = Some("admin".into());
    let (queued, handle) = setup_with_routes(vec![
        hook_node("home", "/", &entered, &left),
        hook_node("admin", "/admin", &entered, &left),
        dashboard,
    ]);

    // Entering the layout itself, then stepping deeper: the layout's hooks
    // must not re-fire (it stayed matched) — only the leaf enters.
    handle.update(|state| {
        state.navigate(Location::new("/admin"), &NavigateOptions::default());
    });
    assert_eq!(log_ids(&entered), vec!["admin"]);
    assert_eq!(log_ids(&left), vec!["home"]);
    handle.update(|state| {
        state.navigate(
            Location::new("/admin/dashboard"),
            &NavigateOptions::default(),
        );
    });
    assert_eq!(log_ids(&entered), vec!["dashboard"]);
    assert_eq!(log_ids(&left), Vec::<String>::new());

    // Stepping back up: only the leaf is left; the layout stays.
    handle.update(|state| {
        state.navigate(Location::new("/admin"), &NavigateOptions::default());
    });
    assert_eq!(log_ids(&left), vec!["dashboard"]);
    assert_eq!(log_ids(&entered), Vec::<String>::new());
    queued.run_until_parked();
}

#[test]
fn test_lifecycle_hooks_fire_after_before_load() {
    let entered: HookLog = Arc::new(Mutex::new(Vec::new()));
    let left: HookLog = Arc::new(Mutex::new(Vec::new()));
    let mut secure = hook_node("secure", "/secure", &entered, &left);
    secure.before_load = Some(Arc::new(|_ctx| {
        Box::pin(async move { crate::route_tree::BeforeLoadResult::Ok })
            as futures::future::BoxFuture<'static, navi_router::route_tree::BeforeLoadResult>
    }));
    let (queued, handle) = setup_with_routes(vec![hook_node("home", "/", &entered, &left), secure]);

    // The commit happens in a spawned continuation (before_load path);
    // hooks must fire after that continuation commits the navigation.
    handle.update(|state| {
        state.navigate(Location::new("/secure"), &NavigateOptions::default());
    });
    assert!(
        log_ids(&entered).is_empty(),
        "hooks must not fire before the before_load continuation commits"
    );
    queued.run_until_parked();
    assert_eq!(handle.read().current_location().pathname, "/secure");
    assert_eq!(log_ids(&entered), vec!["secure"]);
}

#[test]
fn test_lifecycle_hooks_fire_on_history_back() {
    let entered: HookLog = Arc::new(Mutex::new(Vec::new()));
    let left: HookLog = Arc::new(Mutex::new(Vec::new()));
    let (queued, handle) = setup_with_routes(vec![
        hook_node("home", "/", &entered, &left),
        hook_node("about", "/about", &entered, &left),
    ]);

    handle.update(|state| {
        state.navigate(Location::new("/about"), &NavigateOptions::default());
    });
    log_ids(&entered);
    log_ids(&left);
    handle.update(|state| {
        state.back();
    });
    assert_eq!(log_ids(&left), vec!["about"]);
    assert_eq!(log_ids(&entered), vec!["home"]);
    queued.run_until_parked();
}

#[test]
fn test_lifecycle_hooks_skip_aborted_navigation() {
    let entered: HookLog = Arc::new(Mutex::new(Vec::new()));
    let left: HookLog = Arc::new(Mutex::new(Vec::new()));
    let (queued, handle) = setup_with_routes(vec![
        hook_node("home", "/", &entered, &left),
        hook_node("about", "/about", &entered, &left),
    ]);
    handle.update(|state| {
        state.add_blocker(Blocker::new_sync(|_, _| true));
    });

    // A denied navigation never commits: no lifecycle transition may fire.
    handle.update(|state| {
        state.navigate(Location::new("/about"), &NavigateOptions::default());
    });
    queued.run_until_parked();
    assert_eq!(log_ids(&entered), Vec::<String>::new());
    assert_eq!(log_ids(&left), Vec::<String>::new());
    assert_eq!(handle.read().current_location().pathname, "/");
}

// ---------------------------------------------------------------------------
// Suspense timing (defaultPendingMs / defaultPendingMinMs) —
// docs/feature-parity.md §1.6, Chunk 2 Task 2.3: "Modify SuspenseBoundary to
// read these values ... implement the timing logic (show fallback only after
// pending_ms has elapsed, and keep it visible for at least pending_min_ms)."
//
// The queued host pops futures LIFO: the show timer is armed after the
// fetch future is pushed, so explicit `run_next` steps observe the gate in
// exact phases (show while pending → hold after resolve → hide).
// ---------------------------------------------------------------------------

/// A navigation loader that resolves after `ms` of wall-clock time.
fn slow_loader(tag: &str, ms: u64) -> rs_query::Query<LoaderOutcome<AnyData>> {
    let key = rs_query::QueryKey::new("suspense").with(tag, "1");
    rs_query::Query::new(key, move || async move {
        quoin_core::sleep(std::time::Duration::from_millis(ms)).await;
        Ok(LoaderOutcome::Data(AnyData::new("payload".to_string())))
    })
}

/// A navigation loader that resolves immediately.
fn fast_loader(tag: &str) -> rs_query::Query<LoaderOutcome<AnyData>> {
    let key = rs_query::QueryKey::new("suspense").with(tag, "1");
    rs_query::Query::new(key, || async move {
        Ok(LoaderOutcome::Data(AnyData::new("payload".to_string())))
    })
}

#[test]
fn test_suspense_fallback_skipped_when_loader_beats_pending_ms() {
    let (queued, handle) = setup_router();
    handle.update(|state| {
        state.default_pending_ms = 30;
        state.default_pending_min_ms = 0;
        state.register_loader_factory("user", Arc::new(|_, _| fast_loader("user")));
    });
    handle.update(|state| {
        state.navigate(Location::new("/users/42"), &NavigateOptions::default());
    });
    queued.run_until_parked();
    assert!(
        !handle.read().suspense_fallback_visible(),
        "a loader resolving before pending_ms must not flash the fallback"
    );
}

#[test]
fn test_suspense_fallback_shows_after_pending_ms_and_holds_min() {
    let (queued, handle) = setup_router();
    handle.update(|state| {
        state.default_pending_ms = 10;
        state.default_pending_min_ms = 500;
        state.register_loader_factory("user", Arc::new(|_, _| slow_loader("user", 100)));
    });
    handle.update(|state| {
        state.navigate(Location::new("/users/42"), &NavigateOptions::default());
    });

    // The show timer fires while the loader is still pending: fallback on.
    assert!(queued.run_next(), "show timer expected first (LIFO)");
    assert!(
        handle.read().suspense_fallback_visible(),
        "fallback must show after pending_ms while the loader is pending"
    );

    // The loader resolves: the fallback holds for pending_min_ms.
    assert!(queued.run_next(), "loader future expected next");
    assert!(
        handle.read().suspense_fallback_visible(),
        "fallback must stay visible for at least pending_min_ms"
    );

    // The hold elapses: fallback hides and the queue is empty.
    assert!(queued.run_next(), "hold timer expected");
    assert!(!handle.read().suspense_fallback_visible());
    assert!(!queued.run_next(), "no leftover suspense tasks");
}

#[test]
fn test_suspense_fallback_hides_immediately_without_min() {
    let (queued, handle) = setup_router();
    handle.update(|state| {
        state.default_pending_ms = 10;
        state.default_pending_min_ms = 0;
        state.register_loader_factory("user", Arc::new(|_, _| slow_loader("user", 60)));
    });
    handle.update(|state| {
        state.navigate(Location::new("/users/42"), &NavigateOptions::default());
    });

    assert!(queued.run_next(), "show timer expected first");
    assert!(handle.read().suspense_fallback_visible());
    assert!(queued.run_next(), "loader future expected next");
    assert!(
        !handle.read().suspense_fallback_visible(),
        "with pending_min_ms = 0 the fallback hides as soon as the loader resolves"
    );
    assert!(!queued.run_next());
}

#[test]
fn test_suspense_boundary_builds_without_router() {
    // The boundary must render its outlet path (not panic) when no router
    // is installed.
    let node = SuspenseBoundary::new(|| Node::div().build()).build();
    assert!(matches!(node, Node::Div(_)));
}

// ---------------------------------------------------------------------------
// Navigator invalidate + abort surface — docs/feature-parity.md,
// Gap Analysis row "Navigator (programmatic nav)": "`preload` exists but
// no abort; no `invalidate`". The abort half landed on `RouterState`
// (cancellation registry); these tests pin the row's remaining nouns on
// the Navigator surface, the programmatic-nav API the row is about:
// `Navigator::invalidate` (mark active loaders' cache entries stale and
// re-run them) and `Navigator::cancel_pending_loaders` (the abort knob).
// ---------------------------------------------------------------------------

/// Typed route driving the typed-accessor assertions below: mirrors the
/// tree in [`setup_router`] (`user` route, `/users/$id`). The params stay
/// a plain map — the typed path exercises the non-unit key branch exactly
/// like a params struct would (`{"id":"42"}` baked into the cache key).
type ReloadParams = HashMap<String, String>;

struct ReloadRoute;

impl RouteDef for ReloadRoute {
    type Params = ReloadParams;
    type Search = ();
    type LoaderData = String;
    fn path() -> &'static str {
        "/users/$id"
    }
    fn name() -> &'static str {
        "user"
    }
}

/// A factory-derivable loader key: real factories bake the matched params
/// into the key exactly like the router's own typed accessors do, so the
/// cache slot the run writes is the slot `get_loader_data` reads.
fn reload_key(params: &HashMap<String, String>) -> rs_query::QueryKey {
    let params_str = serde_json::to_string(params).unwrap_or_else(|_| "null".to_string());
    rs_query::QueryKey::new("navi_loader")
        .with("route", "user")
        .with("params", params_str)
}

/// A run whose fetch future never completes on its own: only the
/// cancellation seam can end it.
fn pending_reload(params: &HashMap<String, String>) -> rs_query::Query<LoaderOutcome<AnyData>> {
    let key = reload_key(params);
    rs_query::Query::new(key, || async move {
        std::future::pending::<()>().await;
        unreachable!("the pending fetch only ends through cancellation")
    })
}

/// Acceptance: `Navigator::invalidate` re-runs the active loader and the
/// fresh run's data lands over the stale value. First pin of the row's
/// `invalidate` noun.
#[test]
fn test_navigator_invalidate_reruns_active_loaders() {
    let (queued, handle) = setup_router();
    let fetches = Arc::new(AtomicUsize::new(0));
    let fetch_counter = Arc::clone(&fetches);
    handle.update(move |state| {
        state.register_loader_factory(
            "user",
            Arc::new(
                move |params: &HashMap<String, String>, _search: &serde_json::Value| {
                    let counter = Arc::clone(&fetch_counter);
                    let key = reload_key(params);
                    rs_query::Query::new(key, move || {
                        let run_counter = Arc::clone(&counter);
                        async move {
                            let run_index = run_counter.fetch_add(1, Ordering::SeqCst) + 1;
                            Ok(LoaderOutcome::Data(AnyData::new(format!(
                                "run-{run_index}"
                            ))))
                        }
                    })
                },
            ),
        );
    });
    handle.update(|state| {
        state.navigate(Location::new("/users/42"), &NavigateOptions::default());
    });
    queued.run_until_parked();
    assert_eq!(
        fetches.load(Ordering::SeqCst),
        1,
        "the initial navigation ran the loader once"
    );
    assert_eq!(
        handle.read().get_loader_data::<ReloadRoute>(),
        Some("run-1".to_string()),
        "the first run's data is cached"
    );

    let invalidated = Navigator::new().invalidate();
    assert_eq!(
        invalidated, 1,
        "the matched chain has exactly one factory-bearing route"
    );
    assert_eq!(
        handle.read().loader_status_for_route("user"),
        LoaderState::Loading,
        "the fresh run is in flight immediately after invalidate"
    );

    queued.run_until_parked();
    assert_eq!(
        fetches.load(Ordering::SeqCst),
        2,
        "invalidate re-ran the loader"
    );
    assert_eq!(
        handle.read().get_loader_data::<ReloadRoute>(),
        Some("run-2".to_string()),
        "the fresh run's data landed over the stale value"
    );
    assert_eq!(
        handle.read().loader_status_for_route("user"),
        LoaderState::Ready
    );
}

/// Invalidate marks the active loaders' cache entries stale through
/// rs-query at call time — before the fresh run lands — and the fresh
/// run's `set_query_data` clears the flag again.
#[test]
fn test_navigator_invalidate_marks_cache_entry_stale() {
    let (queued, handle) = setup_router();
    let fetches = Arc::new(AtomicUsize::new(0));
    let fetch_counter = Arc::clone(&fetches);
    handle.update(move |state| {
        state.register_loader_factory(
            "user",
            Arc::new(
                move |params: &HashMap<String, String>, _search: &serde_json::Value| {
                    let counter = Arc::clone(&fetch_counter);
                    let key = reload_key(params);
                    rs_query::Query::new(key, move || {
                        let run_counter = Arc::clone(&counter);
                        async move {
                            let run_index = run_counter.fetch_add(1, Ordering::SeqCst) + 1;
                            Ok(LoaderOutcome::Data(AnyData::new(format!(
                                "run-{run_index}"
                            ))))
                        }
                    })
                },
            ),
        );
    });
    handle.update(|state| {
        state.navigate(Location::new("/users/42"), &NavigateOptions::default());
    });
    queued.run_until_parked();

    let key = reload_key(&HashMap::from([("id".to_string(), "42".to_string())]));
    assert!(
        !handle.read().query_client.is_stale(&key),
        "freshly fetched data is not stale"
    );
    assert_eq!(Navigator::new().invalidate(), 1);
    assert!(
        handle.read().query_client.is_stale(&key),
        "invalidate marks the cache entry stale before the fresh run lands"
    );
    queued.run_until_parked();
    assert!(
        !handle.read().query_client.is_stale(&key),
        "the fresh run's set_query_data clears the stale flag"
    );
}

/// A layout loader and its leaf loader both belong to the active chain:
/// invalidate re-runs every factory-bearing route of the match.
#[test]
fn test_navigator_invalidate_reloads_layout_and_leaf_chain() {
    let queued = Rc::new(QueuedHost::default());
    let mut tree = RouteTree::new();
    tree.add_route(node("home", "/"));
    let mut posts = node("posts", "/posts");
    posts.has_loader = true;
    tree.add_route(posts);
    let mut post = node("post", "/posts/$id");
    post.has_loader = true;
    post.parent = Some("posts".into());
    tree.add_route(post);
    let handle = RouterHandle::new(
        Location::new("/"),
        navi_core::WindowKey(1),
        Arc::new(tree),
        queued.host(),
    );
    handle.install_current();

    let layout_fetches = Arc::new(AtomicUsize::new(0));
    let leaf_fetches = Arc::new(AtomicUsize::new(0));
    let layout_counter = Arc::clone(&layout_fetches);
    let leaf_counter = Arc::clone(&leaf_fetches);
    handle.update(move |state| {
        state.register_loader_factory(
            "posts",
            Arc::new(
                move |params: &HashMap<String, String>, _search: &serde_json::Value| {
                    let counter = Arc::clone(&layout_counter);
                    let params_str =
                        serde_json::to_string(params).unwrap_or_else(|_| "null".to_string());
                    rs_query::Query::new(
                        rs_query::QueryKey::new("navi_loader")
                            .with("route", "posts")
                            .with("params", params_str),
                        move || {
                            let run_counter = Arc::clone(&counter);
                            async move {
                                let run_index = run_counter.fetch_add(1, Ordering::SeqCst) + 1;
                                Ok(LoaderOutcome::Data(AnyData::new(format!(
                                    "layout-{run_index}"
                                ))))
                            }
                        },
                    )
                },
            ),
        );
        state.register_loader_factory(
            "post",
            Arc::new(
                move |params: &HashMap<String, String>, _search: &serde_json::Value| {
                    let counter = Arc::clone(&leaf_counter);
                    let params_str =
                        serde_json::to_string(params).unwrap_or_else(|_| "null".to_string());
                    rs_query::Query::new(
                        rs_query::QueryKey::new("navi_loader")
                            .with("route", "post")
                            .with("params", params_str),
                        move || {
                            let run_counter = Arc::clone(&counter);
                            async move {
                                let run_index = run_counter.fetch_add(1, Ordering::SeqCst) + 1;
                                Ok(LoaderOutcome::Data(AnyData::new(format!(
                                    "leaf-{run_index}"
                                ))))
                            }
                        },
                    )
                },
            ),
        );
    });
    handle.update(|state| {
        state.navigate(Location::new("/posts/9"), &NavigateOptions::default());
    });
    queued.run_until_parked();
    assert_eq!(layout_fetches.load(Ordering::SeqCst), 1);
    assert_eq!(leaf_fetches.load(Ordering::SeqCst), 1);

    assert_eq!(
        Navigator::new().invalidate(),
        2,
        "layout + leaf both re-run"
    );
    queued.run_until_parked();
    assert_eq!(
        layout_fetches.load(Ordering::SeqCst),
        2,
        "the layout loader re-ran"
    );
    assert_eq!(
        leaf_fetches.load(Ordering::SeqCst),
        2,
        "the leaf loader re-ran"
    );
    assert_eq!(
        handle.read().loader_status_for_route("posts"),
        LoaderState::Ready
    );
    assert_eq!(
        handle.read().loader_status_for_route("post"),
        LoaderState::Ready
    );
}

/// Nothing to do: no match, or no factory on the matched chain —
/// invalidate reports zero and touches nothing.
#[test]
fn test_navigator_invalidate_without_active_loaders_returns_zero() {
    let (queued, handle) = setup_router();
    // No factory anywhere: a matched loader-bearing route has nothing to
    // invalidate.
    handle.update(|state| {
        state.navigate(Location::new("/users/7"), &NavigateOptions::default());
    });
    queued.run_until_parked();
    assert_eq!(Navigator::new().invalidate(), 0);

    // A factory-bearing route that is NOT matched is skipped.
    handle.update(|state| {
        state.register_loader_factory(
            "user",
            Arc::new(
                |params: &HashMap<String, String>, _search: &serde_json::Value| {
                    let key = reload_key(params);
                    rs_query::Query::new(key, || async move {
                        Ok(LoaderOutcome::Data(AnyData::new("payload".to_string())))
                    })
                },
            ),
        );
    });
    handle.update(|state| {
        state.navigate(Location::new("/about"), &NavigateOptions::default());
    });
    queued.run_until_parked();
    assert_eq!(
        Navigator::new().invalidate(),
        0,
        "unmatched routes are not invalidated"
    );
    assert_eq!(
        handle.read().loader_status_for_route("user"),
        LoaderState::Idle,
        "an unmatched route's loader was not re-run"
    );
}

/// The row's abort noun on the Navigator surface: the in-flight run the
/// navigation spawned is aborted through the programmatic API; its badge
/// returns to `Idle` and no data ever lands.
#[test]
fn test_navigator_cancel_pending_loaders_aborts_inflight_run() {
    let (queued, handle) = setup_router();
    handle.update(|state| {
        state.register_loader_factory(
            "user",
            Arc::new(
                |params: &HashMap<String, String>, _search: &serde_json::Value| {
                    pending_reload(params)
                },
            ),
        );
    });
    handle.update(|state| {
        state.navigate(Location::new("/users/1"), &NavigateOptions::default());
    });
    assert_eq!(
        handle.read().loader_status_for_route("user"),
        LoaderState::Loading
    );
    assert_eq!(
        Navigator::new().cancel_pending_loaders(),
        1,
        "exactly the navigation's run was aborted"
    );
    queued.run_until_parked();
    assert_eq!(
        handle.read().loader_status_for_route("user"),
        LoaderState::Idle,
        "the aborted run must not be reported as still in flight"
    );
    assert_eq!(
        handle.read().get_loader_data::<ReloadRoute>(),
        None,
        "an aborted run never lands its (never-produced) data"
    );
}

/// Invalidate during an in-flight run: the stale run is aborted and the
/// replacement is the only registered run — and when the stale run's
/// cancellation cleanup drains late, it must not clobber the
/// replacement's badge or data (generation gate).
#[test]
fn test_navigator_invalidate_replaces_inflight_run() {
    let (queued, handle) = setup_router();
    let calls = Arc::new(AtomicUsize::new(0));
    let factory_calls = Arc::clone(&calls);
    handle.update(move |state| {
        state.register_loader_factory(
            "user",
            Arc::new(
                move |params: &HashMap<String, String>, _search: &serde_json::Value| {
                    let key = reload_key(params);
                    if factory_calls.fetch_add(1, Ordering::SeqCst) == 0 {
                        // First run: pending forever (ends only through
                        // cancellation).
                        rs_query::Query::new(key, || async move {
                            std::future::pending::<()>().await;
                            unreachable!("superseded run only ends through cancellation")
                        })
                    } else {
                        // Replacement runs: instant data.
                        rs_query::Query::new(key, || async move {
                            Ok(LoaderOutcome::Data(AnyData::new("fresh".to_string())))
                        })
                    }
                },
            ),
        );
    });
    handle.update(|state| {
        state.navigate(Location::new("/users/5"), &NavigateOptions::default());
    });
    assert_eq!(
        handle.read().loader_status_for_route("user"),
        LoaderState::Loading,
        "the first run is in flight"
    );

    assert_eq!(Navigator::new().invalidate(), 1);
    assert_eq!(
        handle.read().loader_status_for_route("user"),
        LoaderState::Loading,
        "the replacement run is in flight"
    );

    queued.run_until_parked();
    assert_eq!(
        handle.read().loader_status_for_route("user"),
        LoaderState::Ready,
        "the replacement's badge survives the aborted run's late cleanup"
    );
    assert_eq!(
        handle.read().get_loader_data::<ReloadRoute>(),
        Some("fresh".to_string()),
        "the replacement's data landed"
    );
    assert_eq!(
        Navigator::new().cancel_pending_loaders(),
        0,
        "both runs retired: nothing is in flight"
    );
}

// ---------------------------------------------------------------------------
// Parallel / waterfall loader control — docs/feature-parity.md, Gap
// Analysis row "Parallel / waterfall loader control": "All loaders run
// independently; no explicit parallel grouping". These tests pin the row
// through the real seam: a matched chain's loaders spawn on the queued
// host at commit, and a route that opts into `LoaderMode::Waterfall`
// starts only after the nearest loader-bearing ancestor's run resolves.
// Badge assertions are synchronous (the adapter writes `Loading` at spawn
// time, before any queued future runs), so "spawned at commit" vs
// "deferred" is observable without touching the host queue.
// ---------------------------------------------------------------------------

/// A two-route chain: `shop` layout (`/shop`, loader) and `item` child
/// (`/shop/item`, loader). The child's `LoaderMode` decides the row's
/// behavior, so the setup takes it as a parameter.
fn waterfall_setup(item_mode: LoaderMode) -> (Rc<QueuedHost>, RouterHandle) {
    let queued = Rc::new(QueuedHost::default());
    let mut tree = RouteTree::new();
    let mut shop = node("shop", "/shop");
    shop.has_loader = true;
    tree.add_route(shop);
    let mut item = node("item", "/shop/item");
    item.parent = Some("shop".into());
    item.has_loader = true;
    item.loader_mode = item_mode;
    tree.add_route(item);
    tree.add_route(node("about", "/about"));
    let handle = RouterHandle::new(
        Location::new("/"),
        navi_core::WindowKey(1),
        Arc::new(tree),
        queued.host(),
    );
    handle.install_current();
    (queued, handle)
}

fn shop_key() -> rs_query::QueryKey {
    rs_query::QueryKey::new("navi_loader").with("route", "shop")
}

fn item_key() -> rs_query::QueryKey {
    rs_query::QueryKey::new("navi_loader").with("route", "item")
}

/// Registers a `shop` factory whose first run never completes on its own
/// (only the cancellation seam ends it) and whose second run resolves
/// instantly; plus a counted `item` factory that records whether the
/// parent's data was already fetched when it spawned.
fn register_two_phase_shop_item(handle: &RouterHandle, item_calls: Arc<AtomicUsize>) {
    let shop_calls = Arc::new(AtomicUsize::new(0));
    let parent_ready = Arc::new(std::sync::atomic::AtomicBool::new(false));
    handle.update(move |state| {
        let shop_calls_for_factory = Arc::clone(&shop_calls);
        let ready_for_shop = Arc::clone(&parent_ready);
        let ready_for_item = Arc::clone(&parent_ready);
        let calls = Arc::clone(&item_calls);
        state.register_loader_factory(
            "shop",
            Arc::new(
                move |_params: &HashMap<String, String>, _search: &serde_json::Value| {
                    let first = shop_calls_for_factory.fetch_add(1, Ordering::SeqCst) == 0;
                    let ready_for_query = Arc::clone(&ready_for_shop);
                    if first {
                        rs_query::Query::new(shop_key(), || async move {
                            std::future::pending::<()>().await;
                            unreachable!("the pending shop fetch only ends through cancellation")
                        })
                    } else {
                        rs_query::Query::new(shop_key(), move || {
                            let ready_for_run = Arc::clone(&ready_for_query);
                            async move {
                                // The flag flips inside the fetch, strictly
                                // before the run's completion handler can
                                // release a deferred child.
                                ready_for_run.store(true, Ordering::SeqCst);
                                Ok::<_, rs_query::QueryError>(LoaderOutcome::Data(AnyData::new(
                                    "shop".to_string(),
                                )))
                            }
                        })
                    }
                },
            ),
        );
        state.register_loader_factory(
            "item",
            Arc::new(
                move |_params: &HashMap<String, String>, _search: &serde_json::Value| {
                    calls.fetch_add(1, Ordering::SeqCst);
                    let observed = ready_for_item.load(Ordering::SeqCst);
                    rs_query::Query::new(item_key(), move || async move {
                        Ok::<_, rs_query::QueryError>(LoaderOutcome::Data(AnyData::new(format!(
                            "item(parent_ready={observed})"
                        ))))
                    })
                },
            ),
        );
    });
}

/// Instant factories for both chain routes: `shop` resolves instantly,
/// `item` counts its spawn (the factory runs synchronously at spawn time)
/// and resolves instantly.
fn register_instant_shop_item(handle: &RouterHandle, item_calls: Arc<AtomicUsize>) {
    handle.update(move |state| {
        state.register_loader_factory(
            "shop",
            Arc::new(
                |_params: &HashMap<String, String>, _search: &serde_json::Value| {
                    rs_query::Query::new(shop_key(), || async move {
                        Ok::<_, rs_query::QueryError>(LoaderOutcome::Data(AnyData::new(
                            "shop".to_string(),
                        )))
                    })
                },
            ),
        );
        let calls = Arc::clone(&item_calls);
        state.register_loader_factory(
            "item",
            Arc::new(
                move |_params: &HashMap<String, String>, _search: &serde_json::Value| {
                    calls.fetch_add(1, Ordering::SeqCst);
                    rs_query::Query::new(item_key(), || async move {
                        Ok::<_, rs_query::QueryError>(LoaderOutcome::Data(AnyData::new(
                            "item".to_string(),
                        )))
                    })
                },
            ),
        );
    });
}

/// Acceptance: the waterfall child's loader run does not spawn while the
/// parent's run is in flight, and the parent's resolution is exactly what
/// releases it (docs/feature-parity.md, Gap Analysis row "Parallel /
/// waterfall loader control").
#[test]
fn test_waterfall_child_does_not_start_until_parent_resolves() {
    let (queued, handle) = waterfall_setup(LoaderMode::Waterfall);
    let item_calls = Arc::new(AtomicUsize::new(0));
    register_two_phase_shop_item(&handle, Arc::clone(&item_calls));

    // Phase A — deferral: the parent's run is in flight (pending forever);
    // the child shows no badge and never called its factory.
    handle.update(|state| {
        state.navigate(Location::new("/shop/item"), &NavigateOptions::default());
    });
    assert_eq!(
        handle.read().loader_status_for_route("shop"),
        LoaderState::Loading,
        "the parent run spawned at commit"
    );
    assert_eq!(
        handle.read().loader_status_for_route("item"),
        LoaderState::Idle,
        "the waterfall child is deferred: no badge yet"
    );
    assert_eq!(
        item_calls.load(Ordering::SeqCst),
        0,
        "no child factory call"
    );

    // End the pending run, then drain the cancellation cleanup.
    assert_eq!(Navigator::new().cancel_pending_loaders(), 1);
    queued.run_until_parked();
    assert_eq!(item_calls.load(Ordering::SeqCst), 0);

    // Phase B — release: the parent's second run resolves instantly; its
    // completion is what spawns the child.
    handle.update(|state| {
        state.navigate(Location::new("/shop/item"), &NavigateOptions::default());
    });
    assert_eq!(
        handle.read().loader_status_for_route("item"),
        LoaderState::Idle,
        "the re-plan defers the child again"
    );
    queued.run_until_parked();
    assert_eq!(
        handle.read().loader_status_for_route("shop"),
        LoaderState::Ready
    );
    assert_eq!(
        handle.read().loader_status_for_route("item"),
        LoaderState::Ready,
        "the child spawned after the parent resolved and landed its data"
    );
    assert_eq!(
        item_calls.load(Ordering::SeqCst),
        1,
        "the child spawned exactly once, after the parent"
    );
}

/// Regression of the default: without the waterfall opt-in both chain
/// loaders spawn together at commit (the pre-row parallel behavior the
/// core's `SpawnLoader` batch encodes). Badge writes are synchronous at
/// spawn time, so both read `Loading` before anything drains.
#[test]
fn test_parallel_chain_loaders_spawn_together_by_default() {
    let (queued, handle) = waterfall_setup(LoaderMode::Parallel);
    let item_calls = Arc::new(AtomicUsize::new(0));
    register_instant_shop_item(&handle, Arc::clone(&item_calls));

    handle.update(|state| {
        state.navigate(Location::new("/shop/item"), &NavigateOptions::default());
    });
    assert_eq!(
        handle.read().loader_status_for_route("shop"),
        LoaderState::Loading
    );
    assert_eq!(
        handle.read().loader_status_for_route("item"),
        LoaderState::Loading,
        "a Parallel child spawns with the parent, before any drain"
    );
    queued.run_until_parked();
    assert_eq!(item_calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        handle.read().loader_status_for_route("item"),
        LoaderState::Ready
    );
}

/// Waterfall stops at the first failure: a parent run that errors never
/// releases its deferred child.
#[test]
fn test_waterfall_parent_error_leaves_child_unstarted() {
    let (queued, handle) = waterfall_setup(LoaderMode::Waterfall);
    let item_calls = Arc::new(AtomicUsize::new(0));
    handle.update(|state| {
        state.register_loader_factory(
            "shop",
            Arc::new(
                |_params: &HashMap<String, String>, _search: &serde_json::Value| {
                    rs_query::Query::new(shop_key(), || async move {
                        Err::<LoaderOutcome<AnyData>, _>(rs_query::QueryError::Network(
                            "shop is down".to_string(),
                        ))
                    })
                },
            ),
        );
        let calls = Arc::clone(&item_calls);
        state.register_loader_factory(
            "item",
            Arc::new(
                move |_params: &HashMap<String, String>, _search: &serde_json::Value| {
                    calls.fetch_add(1, Ordering::SeqCst);
                    rs_query::Query::new(item_key(), || async move {
                        Ok::<_, rs_query::QueryError>(LoaderOutcome::Data(AnyData::new(
                            "item".to_string(),
                        )))
                    })
                },
            ),
        );
    });

    handle.update(|state| {
        state.navigate(Location::new("/shop/item"), &NavigateOptions::default());
    });
    assert_eq!(
        handle.read().loader_status_for_route("item"),
        LoaderState::Idle,
        "the child is deferred behind the failing parent"
    );
    queued.run_until_parked();
    assert!(matches!(
        handle.read().loader_status_for_route("shop"),
        LoaderState::Error(_)
    ));
    assert_eq!(
        item_calls.load(Ordering::SeqCst),
        0,
        "the deferred child never spawned after the parent errored"
    );
    assert_eq!(
        handle.read().loader_status_for_route("item"),
        LoaderState::Idle,
        "the child badge stays untouched"
    );
}

/// A deferred child whose chain departs before the parent resolves is
/// pruned at the next commit: it must never spawn for a stale match.
#[test]
fn test_waterfall_deferred_child_pruned_when_chain_departs() {
    let (queued, handle) = waterfall_setup(LoaderMode::Waterfall);
    let item_calls = Arc::new(AtomicUsize::new(0));
    register_two_phase_shop_item(&handle, Arc::clone(&item_calls));

    handle.update(|state| {
        state.navigate(Location::new("/shop/item"), &NavigateOptions::default());
    });
    assert_eq!(
        handle.read().loader_status_for_route("item"),
        LoaderState::Idle
    );

    // Depart: the parent run is aborted, the deferred child is dropped.
    handle.update(|state| {
        state.navigate(Location::new("/about"), &NavigateOptions::default());
    });
    queued.run_until_parked();
    assert_eq!(item_calls.load(Ordering::SeqCst), 0);

    // A later commit replans from scratch: the child defers again.
    handle.update(|state| {
        state.navigate(Location::new("/shop/item"), &NavigateOptions::default());
    });
    assert_eq!(
        handle.read().loader_status_for_route("item"),
        LoaderState::Idle,
        "the re-plan defers the child again"
    );
    assert_eq!(
        Navigator::new().cancel_pending_loaders(),
        1,
        "the in-flight parent run is abortable"
    );
    queued.run_until_parked();
    assert_eq!(
        item_calls.load(Ordering::SeqCst),
        0,
        "no deferred child ever spawned for either match"
    );
}

/// `cancel_pending_loaders` quiesces the whole loader surface: in-flight
/// runs abort and deferred waterfall children are dropped, so nothing
/// spawns after the cancel.
#[test]
fn test_cancel_pending_loaders_drops_deferred_children() {
    let (queued, handle) = waterfall_setup(LoaderMode::Waterfall);
    let item_calls = Arc::new(AtomicUsize::new(0));
    register_two_phase_shop_item(&handle, Arc::clone(&item_calls));

    handle.update(|state| {
        state.navigate(Location::new("/shop/item"), &NavigateOptions::default());
    });
    assert_eq!(
        handle.read().loader_status_for_route("item"),
        LoaderState::Idle
    );

    assert_eq!(Navigator::new().cancel_pending_loaders(), 1);
    queued.run_until_parked();
    assert_eq!(
        handle.read().loader_status_for_route("shop"),
        LoaderState::Idle,
        "the aborted run resets its badge"
    );
    assert_eq!(
        handle.read().loader_status_for_route("item"),
        LoaderState::Idle,
        "the deferred child was dropped, not released behind the cancel"
    );
    assert_eq!(item_calls.load(Ordering::SeqCst), 0);
}

/// The transaction funnel (`RouterState::transact`) applies the same
/// waterfall scheduling — one commit, one plan — and the parent's
/// resolution is what releases the child.
#[test]
fn test_transact_applies_waterfall_scheduling() {
    let (queued, handle) = waterfall_setup(LoaderMode::Waterfall);
    let item_calls = Arc::new(AtomicUsize::new(0));
    register_instant_shop_item(&handle, Arc::clone(&item_calls));

    handle.update(|state| {
        state.transact(&[NavOp::Push(Location::new("/shop/item"))]);
    });
    assert_eq!(
        handle.read().loader_status_for_route("item"),
        LoaderState::Idle,
        "the transaction defers the waterfall child like navigate"
    );
    queued.run_until_parked();
    assert_eq!(
        handle.read().loader_status_for_route("shop"),
        LoaderState::Ready
    );
    assert_eq!(
        handle.read().loader_status_for_route("item"),
        LoaderState::Ready,
        "the parent's resolution released the child in the transaction path"
    );
    assert_eq!(item_calls.load(Ordering::SeqCst), 1);
}
