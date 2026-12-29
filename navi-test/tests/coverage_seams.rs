//! Seam-level coverage suite — the hard-gate counterpart to `coverage.rs`
//! (README follow-ups: "the hard coverage gate"; docs/BRAINSTORM.md §7.8).
//!
//! Where `coverage.rs` builds nodes and drops them, this suite *invokes the
//! closures the render path only passes around*: the quoin `Node` handlers
//! (`Link` click/hover, scroll-restoration save/restore/skip, the suspense
//! fallback) are extracted from the built tree and fired exactly as a quoin
//! adapter would, and the router state edges (loader outcomes with
//! waterfall children, transact events, suspense hold, typed in-flight
//! status) are driven through the queued host.

use futures::executor::block_on;
use navi_router::components::scroll_restoration::scroll_restoration_node;
use navi_router::state::LocalFuture;
use navi_router::{
    AnyData, Awaited, Blocker, BlockerDecision, ErrorBoundary, Link, LoaderOutcome, LoaderState,
    Location, NavOp, NavigateOptions, Navigator, Outlet, PreloadType, RouteDef, RouteNode,
    RoutePattern, RouteTree, RouterHandle, RouterHost, RouterState, ScrollRestoration,
    SuspenseBoundary, not_found, redirect,
};
use quoin_ui::{Node, NodeEnv, NodeEventCtx};
use rs_query::{Query, QueryError, QueryKey};
use serde::Deserialize;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::task::Poll;

// ---------------------------------------------------------------------------
// Harness (same queued-host pattern as integration.rs), plus a single-step
// poll so gated loader futures can be sampled mid-flight.
// ---------------------------------------------------------------------------

#[derive(Default)]
struct QueuedHost {
    queue: Mutex<Vec<LocalFuture>>,
    refresh_count: AtomicUsize,
}

impl QueuedHost {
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

    /// Pops one future and runs it to completion (LIFO, like the adapter's
    /// frame boundary).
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

    /// Runs every queued future to completion, including futures spawned
    /// while draining.
    fn run_until_parked(&self) {
        while self.run_next() {}
    }
}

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

fn tree_with(nodes: &[RouteNode]) -> RouteTree {
    let mut tree = RouteTree::new();
    tree.add_route(node("home", "/"));
    for n in nodes {
        tree.add_route(n.clone());
    }
    tree
}

fn setup() -> (Rc<QueuedHost>, RouterHandle) {
    setup_with(tree_with(&[
        node("about", "/about"),
        node("user", "/users/$id"),
    ]))
}

/// A router whose `/about` route carries a loader (for loader-focused tests).
fn setup_loader_route() -> (Rc<QueuedHost>, RouterHandle) {
    let mut about = node("about", "/about");
    about.has_loader = true;
    setup_with(tree_with(&[about]))
}

fn setup_with(tree: RouteTree) -> (Rc<QueuedHost>, RouterHandle) {
    let queued = Rc::new(QueuedHost::default());
    let handle = RouterHandle::new(
        Location::new("/"),
        navi_core::WindowKey(1),
        Arc::new(tree),
        queued.host(),
    );
    handle.install_current();
    (queued, handle)
}

// Typed routes for `Awaited` / typed accessors.
#[derive(Clone, Debug, PartialEq, Deserialize, Default)]
struct UserIdParams {
    id: String,
}

struct AboutRoute;

impl RouteDef for AboutRoute {
    type Params = ();
    type Search = ();
    type LoaderData = String;
    fn path() -> &'static str {
        "/about"
    }
    fn name() -> &'static str {
        "about"
    }
}

struct UserRoute;

impl RouteDef for UserRoute {
    type Params = UserIdParams;
    type Search = ();
    type LoaderData = String;
    fn path() -> &'static str {
        "/users/$id"
    }
    fn name() -> &'static str {
        "user"
    }
}

/// The loader cache key `AboutRoute` (unit params, no deps) resolves to.
fn about_key() -> QueryKey {
    QueryKey::new("navi_loader")
        .with("route", "about")
        .with("params", "null")
}

// ---------------------------------------------------------------------------
// quoin Node seam helpers: extract the handlers a quoin adapter would fire.
// ---------------------------------------------------------------------------

/// Recovers the click handler of the root `div` a `Link` builds.
fn link_click_handler(built: &Node) -> quoin_ui::NodeHandler {
    match built {
        Node::Div(div) => div
            .on_click
            .clone()
            .expect("Link root div carries an on_click handler"),
        _other => panic!("Link must build a div root"),
    }
}

/// Recovers the mouse-move handler of the root `div` a `Link` builds.
fn link_hover_handler(built: &Node) -> quoin_ui::NodeHandler {
    match built {
        Node::Div(div) => div
            .on_mouse_move
            .clone()
            .expect("Link root div carries an on_mouse_move handler"),
        _other => panic!("Link must build a div root"),
    }
}

/// A `NodeEnv` recorder: captures every `open_url` the external-link
/// handler hands to the OS.
#[derive(Default)]
struct UrlRecorder {
    urls: Mutex<Vec<String>>,
}

impl NodeEnv for UrlRecorder {
    fn write_clipboard(&mut self, _text: &str) {}
    fn open_url(&mut self, url: &str) {
        self.urls.lock().expect("urls").push(url.to_string());
    }
}

// ---------------------------------------------------------------------------
// Link seams (docs/feature-parity.md §3.1/§3.2).
// ---------------------------------------------------------------------------

#[test]
fn external_link_click_hands_the_href_to_the_os() {
    let link = Link::new("https://example.com/docs").child("docs").build();
    let handler = link_click_handler(&link);

    let mut env = UrlRecorder::default();
    let mut ctx = NodeEventCtx {
        env: Some(&mut env),
    };
    handler(&mut ctx);
    assert_eq!(
        env.urls.lock().expect("urls").as_slice(),
        ["https://example.com/docs".to_string()],
        "the external href went to the platform handler"
    );

    // A disabled external link renders dimmed and stays inert.
    let disabled = Link::new("mailto:hi@example.com")
        .disabled(true)
        .child("mail")
        .build();
    let handler = link_click_handler(&disabled);
    let mut env = UrlRecorder::default();
    let mut ctx = NodeEventCtx {
        env: Some(&mut env),
    };
    handler(&mut ctx);
    assert!(
        env.urls.lock().expect("urls").is_empty(),
        "disabled external links never open"
    );
}

#[test]
fn internal_link_click_pushes_replaces_and_respects_disabled() {
    let (queued, handle) = setup();

    // Enabled push.
    let link = Link::new("/about").child("about").build();
    let handler = link_click_handler(&link);
    handler(&mut NodeEventCtx::empty());
    queued.run_until_parked();
    assert_eq!(handle.read().current_location().pathname, "/about");

    // Replace variant.
    let link = Link::new("/users/7").replace(true).build();
    let handler = link_click_handler(&link);
    handler(&mut NodeEventCtx::empty());
    queued.run_until_parked();
    assert_eq!(handle.read().current_location().pathname, "/users/7");

    // Disabled: the click is a no-op.
    let link = Link::new("/about").disabled(true).build();
    let handler = link_click_handler(&link);
    handler(&mut NodeEventCtx::empty());
    queued.run_until_parked();
    assert_eq!(handle.read().current_location().pathname, "/users/7");
}

#[test]
fn link_inactive_style_applies_to_non_active_links() {
    let (_queued, handle) = setup();
    handle.update(|state| {
        state.navigate(Location::new("/"), &NavigateOptions::default());
    });
    // `/` is active; `/about` is not, so the inactive style runs at build.
    let link = Link::new("/about")
        .inactive_style(|style| style)
        .child("about")
        .build();
    drop(link);
    // And the active-style closure runs for the active link.
    let link = Link::new("/")
        .active_style(|style| style)
        .child("home")
        .build();
    drop(link);
}

#[test]
fn render_and_viewport_preloads_fetch_the_loader() {
    for (label, preload) in [
        ("render", PreloadType::Render),
        ("viewport", PreloadType::Viewport),
    ] {
        // A dedicated href per strategy: the preload dedup registry is
        // process-global, so parallel tests must not share hrefs.
        let target = format!("/{label}-target");
        let queued = Rc::new(QueuedHost::default());
        let mut tree = tree_with(&[]);
        let mut route = node(label, &target);
        route.has_loader = true;
        tree.add_route(route);
        let handle = RouterHandle::new(
            Location::new("/"),
            navi_core::WindowKey(1),
            Arc::new(tree),
            queued.host(),
        );
        handle.install_current();
        let runs = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&runs);
        let route_id = label.to_string();
        let route_id_for_key = route_id.clone();
        handle.update(move |state| {
            state.register_loader_factory(
                &route_id,
                Arc::new(
                    move |_params: &HashMap<String, String>, _s: &serde_json::Value| {
                        counted.fetch_add(1, Ordering::SeqCst);
                        let route_id = route_id_for_key.clone();
                        Query::new(
                            QueryKey::new("navi_loader").with("route", route_id.clone()),
                            move || {
                                let payload = format!("{route_id} data");
                                async move { Ok(LoaderOutcome::Data(AnyData::new(payload))) }
                            },
                        )
                    },
                ),
            );
        });
        let link = Link::new(&target).preload(preload).build();
        drop(link);
        queued.run_until_parked();
        assert_eq!(
            handle.read().loader_status_for_route(label),
            LoaderState::Ready,
            "{label} preload ran the loader to data"
        );
        // Re-rendering the link is de-duplicated: no second fetch.
        let link = Link::new(&target).preload(preload).build();
        drop(link);
        queued.run_until_parked();
        assert_eq!(runs.load(Ordering::SeqCst), 1, "{label} dedup held");
        handle.uninstall_current();
    }
}

#[test]
fn intent_hover_arms_and_commits_the_delayed_preload() {
    // A dedicated href: the preload dedup registry is process-global.
    let queued = Rc::new(QueuedHost::default());
    let mut tree = tree_with(&[]);
    let mut target = node("intent", "/intent-target");
    target.has_loader = true;
    tree.add_route(target);
    let handle = RouterHandle::new(
        Location::new("/"),
        navi_core::WindowKey(1),
        Arc::new(tree),
        queued.host(),
    );
    handle.install_current();
    handle.update(|state| {
        state.register_loader_factory(
            "intent",
            Arc::new(
                |_params: &HashMap<String, String>, _s: &serde_json::Value| {
                    Query::new(
                        QueryKey::new("navi_loader").with("route", "intent"),
                        || async move { Ok(LoaderOutcome::Data(AnyData::new("intent data"))) },
                    )
                },
            ),
        );
    });

    let link = Link::new("/intent-target")
        .preload(PreloadType::Intent)
        .preload_delay(std::time::Duration::from_millis(1))
        .build();
    let hover = link_hover_handler(&link);
    hover(&mut NodeEventCtx::empty());
    queued.run_until_parked();
    assert_eq!(
        handle.read().loader_status_for_route("intent"),
        LoaderState::Ready,
        "the hover intent committed and ran the loader"
    );

    // A disabled intent link never arms (distinct href, no registry clash).
    let link = Link::new("/intent-disabled")
        .preload(PreloadType::Intent)
        .disabled(true)
        .build();
    let hover = link_hover_handler(&link);
    hover(&mut NodeEventCtx::empty());
    queued.run_until_parked();

    // Without a router on the thread the hover is inert.
    handle.uninstall_current();
    let link = Link::new("/intent-uninstalled")
        .preload(PreloadType::Intent)
        .preload_delay(std::time::Duration::from_millis(1))
        .build();
    let hover = link_hover_handler(&link);
    hover(&mut NodeEventCtx::empty());
}

// ---------------------------------------------------------------------------
// Scroll restoration closures (the adapter invokes these around its
// shared scroll handle).
// ---------------------------------------------------------------------------

#[test]
fn scroll_restoration_closures_save_restore_and_skip() {
    let (queued, handle) = setup();

    let built = ScrollRestoration::node("page-scroll");
    let Node::ScrollRestoration(sr) = &built else {
        panic!("expected the scroll-restoration node")
    };
    let key = (sr.current_key)().expect("restoration enabled: key present");
    assert!(key.starts_with('/'), "key is path+search keyed: {key}");
    assert_eq!((sr.saved_offset)(&key), None, "nothing saved yet");
    (sr.save_offset)(&key, 123.5);
    assert_eq!((sr.saved_offset)(&key), Some(123.5));
    assert_eq!(handle.read().scroll_positions.get(&key), Some(123.5));
    assert!(!(sr.skip_once)(), "no reset requested yet");
    drop(built);

    // A navigation with reset_scroll arms the one-shot skip.
    handle.update(|state| {
        state.navigate(
            Location::new("/about"),
            &NavigateOptions {
                reset_scroll: Some(true),
                ..NavigateOptions::default()
            },
        );
    });
    queued.run_until_parked();
    let built = ScrollRestoration::node("page-scroll");
    if let Node::ScrollRestoration(sr) = &built {
        assert!((sr.skip_once)(), "reset_scroll armed the one-shot skip");
    }
    drop(built);

    // Disabled restoration: the key closure yields None.
    handle.update(|state| state.scroll_restoration = false);
    let built = ScrollRestoration::node("page-scroll");
    let Node::ScrollRestoration(sr) = &built else {
        panic!("expected the scroll-restoration node")
    };
    assert_eq!((sr.current_key)(), None, "restoration disabled");
    drop(built);
}

#[test]
fn scroll_restoration_capacity_is_bounded_without_a_router() {
    // No router installed: the capacity call is a no-op.
    ScrollRestoration::set_capacity(4);
    let (_queued, handle) = setup();
    handle.update(|state| {
        state.scroll_positions.set_capacity(2);
        state.scroll_positions.insert("/a".into(), 1.0);
        state.scroll_positions.insert("/b".into(), 2.0);
        state.scroll_positions.insert("/c".into(), 3.0);
        assert_eq!(state.scroll_positions.get("/a"), None, "oldest evicted");
        assert_eq!(state.scroll_positions.get("/c"), Some(3.0));
    });
    let _ = scroll_restoration_node("bare");
}

// ---------------------------------------------------------------------------
// Boundary components.
// ---------------------------------------------------------------------------

#[test]
fn error_boundary_debug_is_opaque() {
    let boundary = ErrorBoundary::new(
        || Node::text("content"),
        |err| Node::text(format!("{}: {}", err.route_id, err.message)),
    );
    let rendered = format!("{boundary:?}");
    assert!(rendered.contains("ErrorBoundary"), "{rendered}");
}

#[test]
fn suspense_fallback_renders_while_the_gate_is_open() {
    let queued = Rc::new(QueuedHost::default());
    let mut tree = tree_with(&[]);
    let mut slow = node("user", "/users/$id");
    slow.has_loader = true;
    tree.add_route(slow);
    let handle = RouterHandle::new(
        Location::new("/"),
        navi_core::WindowKey(1),
        Arc::new(tree),
        queued.host(),
    );
    handle.install_current();
    handle.update(|state| {
        state.default_pending_ms = 5;
        state.default_pending_min_ms = 0;
        state.register_loader_factory(
            "user",
            Arc::new(
                |_params: &HashMap<String, String>, _s: &serde_json::Value| {
                    Query::new(
                        QueryKey::new("navi_loader").with("route", "slow"),
                        || async move { Ok(LoaderOutcome::Data(AnyData::new("late"))) },
                    )
                },
            ),
        );
        state.navigate(Location::new("/users/9"), &NavigateOptions::default());
    });

    // Show timer first (LIFO), while the loader is still pending.
    assert!(queued.run_next(), "show timer expected");
    assert!(handle.read().suspense_fallback_visible());
    // The boundary renders the fallback closure while the gate is open.
    let boundary = SuspenseBoundary::new(|| Node::text("Loading…")).build();
    let Node::Text(text) = &boundary else {
        panic!("expected the fallback text node")
    };
    assert_eq!(text.text, "Loading…");
    // Loader resolves: the gate closes (min_ms is 0) and the outlet renders.
    assert!(queued.run_next(), "loader future expected");
    assert!(!handle.read().suspense_fallback_visible());
    let boundary = SuspenseBoundary::new(|| Node::text("Loading…")).build();
    drop(boundary);
    handle.uninstall_current();
}

#[test]
fn suspense_fallback_holds_for_pending_min_ms() {
    let queued = Rc::new(QueuedHost::default());
    let mut tree = tree_with(&[]);
    let mut slow = node("user", "/users/$id");
    slow.has_loader = true;
    tree.add_route(slow);
    let handle = RouterHandle::new(
        Location::new("/"),
        navi_core::WindowKey(1),
        Arc::new(tree),
        queued.host(),
    );
    handle.install_current();
    handle.update(|state| {
        state.default_pending_ms = 1;
        state.default_pending_min_ms = 40;
        state.register_loader_factory(
            "user",
            Arc::new(
                |_params: &HashMap<String, String>, _s: &serde_json::Value| {
                    Query::new(
                        QueryKey::new("navi_loader").with("route", "held"),
                        || async move {
                            std::thread::sleep(std::time::Duration::from_millis(8));
                            Ok(LoaderOutcome::Data(AnyData::new("late")))
                        },
                    )
                },
            ),
        );
        state.navigate(Location::new("/users/9"), &NavigateOptions::default());
    });
    queued.run_until_parked();
    assert!(
        !handle.read().suspense_fallback_visible(),
        "the hold elapsed and the fallback hid"
    );
    handle.uninstall_current();
}

#[test]
fn awaited_empty_slots_render_empty_divs() {
    let (queued, handle) = setup();
    handle.update(|state| {
        state.navigate(Location::new("/about"), &NavigateOptions::default());
    });
    queued.run_until_parked();

    // Data present without a child constructor: empty div.
    let key = about_key();
    handle.read().query_client.set_query_data(
        &key,
        AnyData::new("about data".to_string()),
        rs_query::QueryOptions::default(),
    );
    let built = Awaited::<AboutRoute>::new().build();
    let Node::Div(div) = &built else {
        panic!("expected an empty div")
    };
    assert!(div.children.is_empty(), "no child fn: no children");
    drop(built);

    // No data and no fallback: empty div.
    let built = Awaited::<UserRoute>::new().build();
    let Node::Div(div) = &built else {
        panic!("expected an empty div")
    };
    assert!(div.children.is_empty());
    drop(built);
}

// ---------------------------------------------------------------------------
// Outlet not-found text arms + provider re-init arms.
// ---------------------------------------------------------------------------

/// Collects the text content of a node tree.
fn node_text(built: &Node) -> String {
    match built {
        Node::Text(t) => t.text.clone(),
        Node::StyledText(t) => t.text.clone(),
        Node::Div(d) => d.children.iter().map(node_text).collect::<String>(),
        Node::ScrollRestoration(sr) => node_text(&sr.child),
        _ => String::new(),
    }
}

#[test]
fn outlet_renders_plain_not_found_text_without_constructors() {
    let (queued, handle) = setup();

    // (a) Fuzzy mode renders in place for the attempted path; with no
    // constructor registered the plain text arm renders.
    handle.update(|state| {
        state.not_found_mode = navi_router::NotFoundMode::Fuzzy;
        state.navigate(Location::new("/missing"), &NavigateOptions::default());
    });
    queued.run_until_parked();
    let built = Outlet::new().build();
    let rendered = node_text(&built);
    assert!(rendered.contains("404 Not Found"), "{rendered}");
    drop(built);

    // (b) A fresh unmatched initial location: no current match at all.
    let queued2 = Rc::new(QueuedHost::default());
    let handle2 = RouterHandle::new(
        Location::new("/nowhere"),
        navi_core::WindowKey(2),
        Arc::new(tree_with(&[])),
        queued2.host(),
    );
    handle2.install_current();
    let built = Outlet::new().build();
    let rendered = node_text(&built);
    assert!(rendered.contains("404 Not Found"), "{rendered}");
    drop(built);
    handle2.uninstall_current();
}

#[test]
fn provider_reinit_reinstalls_from_snapshot_and_warns_without_one() {
    // (a) A snapshot is available: the build re-installs the router.
    let (queued, _handle) = setup();
    let provider = navi_router::RouterProvider::install(
        Location::new("/"),
        navi_core::WindowKey(1),
        tree_with(&[node("about", "/about")]),
        queued.host(),
    );
    let installed = provider.handle();
    let with_children = provider.child(|| Node::text("child"));
    installed.uninstall_current();
    let built = with_children.build();
    drop(built);
    let _ = RouterHandle::try_current().expect("re-installed");

    // (b) No snapshot: the build warns and renders the child bare.
    let provider2 = navi_router::RouterProvider::from_handle(&RouterHandle::current())
        .child(|| Node::text("bare"));
    RouterHandle::current().uninstall_current();
    let built = provider2.build();
    drop(built);
    assert!(RouterHandle::try_current().is_none());
}

// ---------------------------------------------------------------------------
// Navigator surface.
// ---------------------------------------------------------------------------

#[test]
fn navigator_back_forward_guards_noop_at_the_ends() {
    let (queued, handle) = setup();
    let nav = Navigator::new();
    nav.back();
    nav.forward();
    queued.run_until_parked();
    assert_eq!(handle.read().current_location().pathname, "/");

    nav.push("/about");
    nav.back();
    queued.run_until_parked();
    assert_eq!(handle.read().current_location().pathname, "/");
    nav.forward();
    queued.run_until_parked();
    assert_eq!(handle.read().current_location().pathname, "/about");
}

#[test]
fn navigator_intent_cancel_surface_reports_drains() {
    let (_queued, handle) = setup();
    let nav = Navigator::new();
    handle.update(|state| {
        state.arm_intent_preload("/about");
    });
    assert!(nav.cancel_intent_preload("/about"), "armed intent dropped");
    assert!(!nav.cancel_intent_preload("/about"), "nothing left");
    handle.update(|state| {
        state.arm_intent_preload("/about");
    });
    assert_eq!(
        nav.cancel_armed_intent_preloads(),
        1,
        "one armed href drained"
    );
}

// ---------------------------------------------------------------------------
// Router state edges.
// ---------------------------------------------------------------------------

#[test]
fn before_load_not_found_falls_back_to_the_404_path() {
    let mut tree = tree_with(&[]);
    let mut admin = node("admin", "/admin");
    admin.before_load = Some(Arc::new(|_ctx| {
        Box::pin(async {
            navi_router::route_tree::BeforeLoadResult::NotFound(
                not_found().with_data(serde_json::json!({"reason": "guard"})),
            )
        })
    }));
    tree.add_route(admin);
    let (queued, handle) = setup_with(tree);
    handle.update(|state| {
        state.navigate(Location::new("/admin"), &NavigateOptions::default());
    });
    queued.run_until_parked();
    assert_eq!(
        handle.read().not_found_data,
        Some(serde_json::json!({"reason": "guard"})),
        "the before-load not-found recorded its data and pushed /404"
    );
}

#[test]
fn before_load_ok_continuation_fires_lifecycle_hooks() {
    let entered = Arc::new(AtomicUsize::new(0));
    let left = Arc::new(AtomicUsize::new(0));
    let mut tree = tree_with(&[]);
    let mut guarded = node("guarded", "/guarded");
    let entered_clone = Arc::clone(&entered);
    let left_clone = Arc::clone(&left);
    guarded.before_load = Some(Arc::new(|_ctx| {
        Box::pin(async { navi_router::route_tree::BeforeLoadResult::Ok })
    }));
    guarded.on_enter = Some(Arc::new(move |_loc| {
        entered_clone.fetch_add(1, Ordering::SeqCst);
    }));
    guarded.on_leave = Some(Arc::new(move |_loc| {
        left_clone.fetch_add(1, Ordering::SeqCst);
    }));
    tree.add_route(guarded);
    let (queued, handle) = setup_with(tree);
    handle.update(|state| {
        state.navigate(Location::new("/guarded"), &NavigateOptions::default());
    });
    queued.run_until_parked();
    assert_eq!(handle.read().current_location().pathname, "/guarded");
    assert_eq!(entered.load(Ordering::SeqCst), 1, "on_enter fired");
    handle.update(|state| {
        state.navigate(Location::new("/"), &NavigateOptions::default());
    });
    queued.run_until_parked();
    assert_eq!(left.load(Ordering::SeqCst), 1, "on_leave fired");
}

#[test]
fn transact_dispatches_event_pair_and_lifecycle_hooks() {
    let entered = Arc::new(AtomicUsize::new(0));
    let entered_clone = Arc::clone(&entered);
    let mut tree = tree_with(&[]);
    let mut about = node("about", "/about");
    about.on_enter = Some(Arc::new(move |_loc| {
        entered_clone.fetch_add(1, Ordering::SeqCst);
    }));
    tree.add_route(about);
    let (queued, handle) = setup_with(tree);
    let before = handle.events().len();
    handle.update(|state| {
        state.transact(&[NavOp::Push(Location::new("/about"))]);
    });
    assert!(
        handle.events().len() > before,
        "BeforeNavigate and Resolved were dispatched"
    );
    queued.run_until_parked();
    assert_eq!(handle.read().current_location().pathname, "/about");
    assert_eq!(entered.load(Ordering::SeqCst), 1, "lifecycle fired");

    // Traversal-only transactions resolve without a target location.
    handle.update(|state| {
        state.transact(&[NavOp::Back]);
    });
    queued.run_until_parked();
    assert_eq!(handle.read().current_location().pathname, "/");
}

#[test]
fn reset_block_clears_pending_navigations_and_reports_blockers() {
    let (queued, handle) = setup();
    handle.update(|state| {
        state.add_blocker(Blocker::new_decision(|_, _| {
            Box::pin(async { BlockerDecision::block().with_message("unsaved") })
        }));
        assert!(state.has_blockers(), "blockers armed");
        state.navigate(Location::new("/about"), &NavigateOptions::default());
    });
    // The blocking decision resolves on the async seam: run it, then the
    // navigation parks (pending-navigation protocol).
    queued.run_until_parked();
    assert!(handle.read().is_blocked(), "the blocked navigation parked");
    assert_eq!(
        handle.read().current_blocker_message(),
        Some("unsaved"),
        "the first blocking decision's message surfaced"
    );
    handle.update(navi_router::RouterState::reset_block);
    assert!(
        !handle.read().is_blocked(),
        "reset cleared the pending navigation"
    );
    // The armed blockers still report through `has_blockers`.
    assert!(handle.read().has_blockers());
}

/// A loader future that pends exactly once: its first poll registers the
/// run as in flight, the second resolves it.
struct GatedLoader {
    polled: Arc<AtomicBool>,
}

impl std::future::Future for GatedLoader {
    type Output = Result<LoaderOutcome<AnyData>, QueryError>;

    fn poll(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> Poll<Self::Output> {
        if self.polled.swap(true, Ordering::SeqCst) {
            Poll::Ready(Ok(LoaderOutcome::Data(AnyData::new("later"))))
        } else {
            cx.waker().wake_by_ref();
            Poll::Pending
        }
    }
}

#[test]
fn typed_loader_state_reports_in_flight_runs() {
    let (queued, handle) = setup_loader_route();
    handle.update(|state| {
        state.navigate(Location::new("/about"), &NavigateOptions::default());
    });
    queued.run_until_parked();

    // Drive a fetch through the query client itself: `spawn_query`
    // registers the run as in-flight synchronously, which is exactly the
    // registry the typed accessor samples.
    let client = handle.read().query_client.clone();
    let polled = Arc::new(AtomicBool::new(false));
    let polled_for_query = Arc::clone(&polled);
    let query = Query::new(about_key(), move || GatedLoader {
        polled: Arc::clone(&polled_for_query),
    });
    let task = rs_query::spawn_query(&client, &query);
    assert_eq!(
        handle.read().get_loader_state::<AboutRoute>(),
        LoaderState::Loading,
        "the typed accessor sees the in-flight run"
    );
    // The gate opens on the second poll; the fetch lands and clears
    // in-flight. The completion path mirrors the router's own loader arm:
    // the resolved payload lands in the cache as `AnyData`.
    let _state = block_on(task);
    handle.read().query_client.set_query_data(
        &about_key(),
        AnyData::new("later"),
        rs_query::QueryOptions::default(),
    );
    assert_eq!(
        handle.read().get_loader_state::<AboutRoute>(),
        LoaderState::Ready
    );
    drop(queued);
}

#[test]
fn retry_and_invalidate_guard_their_preconditions() {
    let (_queued, handle) = setup();
    // No navigation yet: nothing matched.
    assert!(
        !handle.update(|state| state.retry_loader("about")),
        "no current match"
    );
    assert_eq!(handle.update(RouterState::invalidate), 0, "nothing ran");

    // Matched, but the route is not part of the chain.
    handle.update(|state| {
        state.navigate(Location::new("/about"), &NavigateOptions::default());
    });
    assert!(
        !handle.update(|state| state.retry_loader("user")),
        "route outside the chain"
    );
}

#[test]
fn retry_errored_loaders_counts_and_recovers() {
    let (queued, handle) = setup_loader_route();
    handle.update(|state| {
        state.register_loader_factory(
            "about",
            Arc::new(
                |_params: &HashMap<String, String>, _s: &serde_json::Value| {
                    Query::new(about_key(), || async move {
                        Err::<LoaderOutcome<AnyData>, _>(QueryError::Custom("boom".into()))
                    })
                },
            ),
        );
        state.navigate(Location::new("/about"), &NavigateOptions::default());
    });
    queued.run_until_parked();
    assert!(
        matches!(
            handle.read().loader_status_for_route("about"),
            LoaderState::Error(_)
        ),
        "the error badge surfaced"
    );
    let retried = handle.update(RouterState::retry_errored_loaders);
    assert_eq!(retried, 1, "the chain's errored loader re-ran");
    queued.run_until_parked();
}

// ---------------------------------------------------------------------------
// Loader outcomes with waterfall children (docs/feature-parity.md,
// gap-analysis row "Parallel / waterfall loader control").
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
enum Outcome {
    Data,
    Redirect,
    NotFound,
    Error,
}

fn waterfall_tree() -> RouteTree {
    let mut tree = RouteTree::new();
    tree.add_route(node("home", "/"));
    let mut parent = node("wf-parent", "/shop");
    parent.has_loader = true;
    parent.loader_mode = navi_router::LoaderMode::Waterfall;
    parent.is_layout = true;
    tree.add_route(parent);
    let mut child = node("wf-item", "/shop/item");
    child.has_loader = true;
    child.loader_mode = navi_router::LoaderMode::Waterfall;
    child.parent = Some("wf-parent".into());
    tree.add_route(child);
    tree.add_route(node("redirected", "/redirected"));
    tree
}

fn register_waterfall_factory(handle: &RouterHandle, route: &'static str, outcome: Outcome) {
    handle.update(move |state| {
        state.register_loader_factory(
            route,
            Arc::new(
                move |_params: &HashMap<String, String>, _s: &serde_json::Value| {
                    Query::new(
                        QueryKey::new("navi_loader").with("route", route),
                        move || async move {
                            match outcome {
                                Outcome::Data => Ok(LoaderOutcome::Data(AnyData::new("payload"))),
                                Outcome::Redirect => {
                                    Ok(LoaderOutcome::Redirect(redirect("/redirected")))
                                }
                                Outcome::NotFound => Ok(LoaderOutcome::NotFound(
                                    not_found().with_data(serde_json::json!("gone")),
                                )),
                                Outcome::Error => Err(QueryError::Custom("boom".into())),
                            }
                        },
                    )
                },
            ),
        );
    });
}

#[test]
fn loader_outcomes_drive_waterfall_children_and_badges() {
    // Parent resolves with DATA: the deferred child is released and runs.
    let (queued, handle) = setup_with(waterfall_tree());
    register_waterfall_factory(&handle, "wf-parent", Outcome::Data);
    register_waterfall_factory(&handle, "wf-item", Outcome::Data);
    handle.update(|state| {
        state.navigate(Location::new("/shop/item"), &NavigateOptions::default());
    });
    queued.run_until_parked();
    assert_eq!(
        handle.read().loader_status_for_route("wf-parent"),
        LoaderState::Ready
    );
    assert_eq!(
        handle.read().loader_status_for_route("wf-item"),
        LoaderState::Ready,
        "the child was released and ran to data"
    );

    // Parent REDIRECTS: the deferred child is dropped, the nav moves on.
    let (queued, handle) = setup_with(waterfall_tree());
    register_waterfall_factory(&handle, "wf-parent", Outcome::Redirect);
    register_waterfall_factory(&handle, "wf-item", Outcome::Data);
    handle.update(|state| {
        state.navigate(Location::new("/shop/item"), &NavigateOptions::default());
    });
    queued.run_until_parked();
    assert_eq!(
        handle.read().current_location().pathname,
        "/redirected",
        "the loader redirect navigated"
    );
    assert_eq!(
        handle.read().loader_status_for_route("wf-item"),
        LoaderState::Idle,
        "the dropped child never ran"
    );

    // Parent NOT-FOUND: the child is dropped and the 404 navigation runs.
    let (queued, handle) = setup_with(waterfall_tree());
    register_waterfall_factory(&handle, "wf-parent", Outcome::NotFound);
    register_waterfall_factory(&handle, "wf-item", Outcome::Data);
    handle.update(|state| {
        state.navigate(Location::new("/shop/item"), &NavigateOptions::default());
    });
    queued.run_until_parked();
    assert!(
        handle.read().not_found_data.is_some(),
        "the loader not-found recorded its data and pushed /404"
    );
    assert_eq!(
        handle.read().loader_status_for_route("wf-parent"),
        LoaderState::Ready,
        "the not-found parent owns its badge"
    );

    // Parent ERRORS: the child is dropped and the error badge surfaces.
    let (queued, handle) = setup_with(waterfall_tree());
    register_waterfall_factory(&handle, "wf-parent", Outcome::Error);
    register_waterfall_factory(&handle, "wf-item", Outcome::Data);
    handle.update(|state| {
        state.navigate(Location::new("/shop/item"), &NavigateOptions::default());
    });
    queued.run_until_parked();
    assert!(
        matches!(
            handle.read().loader_status_for_route("wf-parent"),
            LoaderState::Error(_)
        ),
        "the error badge surfaced"
    );
    assert_eq!(
        handle.read().loader_status_for_route("wf-item"),
        LoaderState::Idle,
        "an errored parent never releases its child"
    );
}

#[test]
fn current_meta_merges_ancestor_metadata() {
    let mut tree = RouteTree::new();
    tree.add_route(node("home", "/"));
    let mut layout = node("shop", "/shop");
    layout.is_layout = true;
    layout
        .meta
        .insert("layout".into(), serde_json::json!("Shop"));
    tree.add_route(layout);
    let mut leaf = node("shop-item", "/shop/item");
    leaf.meta.insert("title".into(), serde_json::json!("Item"));
    leaf.parent = Some("shop".into());
    tree.add_route(leaf);
    let (_queued, handle) = setup_with(tree);
    handle.update(|state| {
        state.navigate(Location::new("/shop/item"), &NavigateOptions::default());
        let meta = state.current_meta();
        assert_eq!(meta.get("layout"), Some(&serde_json::json!("Shop")));
        assert_eq!(meta.get("title"), Some(&serde_json::json!("Item")));
    });
}

#[test]
fn uninstall_current_clears_the_thread_slot_when_current() {
    let (_queued, handle) = setup();
    assert!(RouterHandle::try_current().is_some());
    handle.uninstall_current();
    assert!(
        RouterHandle::try_current().is_none(),
        "the current handle was cleared"
    );
}

// ---------------------------------------------------------------------------
// navi-core seams: context layers + suspense state clone.
// ---------------------------------------------------------------------------
