//! Integration tests for the devtools deep-link viewer (nexum-plan.md
//! Chunk 2, `DevTools Deep Link Viewer`; `deep_link.rs` docs: the bounded
//! attempt log is produced "for the devtools viewer (slice 2 of the row's
//! slice map)"; README "Deep links" bullet: a bounded attempt log
//! (`Success` / `Blocked` / `ParseError`) "ready for the devtools viewer").
//!
//! The tests drive the REAL seams headlessly: `deep_link::install` +
//! `DeepLinkHub::push_url` + `deep_link::poll` (the producer/consumer pair
//! a nexum OS adapter and the host driver use) feed a real `RouterState`
//! navigation and a real `DevtoolsModel` render; the produced
//! `quoin_ui::Node` trees are walked like a quoin adapter would.

#![cfg(feature = "nexum")]

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use navi_core::WindowKey;
use navi_devtools::{DevtoolsModel, DevtoolsTab, SharedModel, ids};
use navi_router::deep_link::{self, Config, DeepLinkStatus};
use navi_router::{
    LoaderMode, Location, RouteNode, RoutePattern, RouteTree, RouterHandle, RouterHost,
};
use quoin_ui::{InputValues, Node, NodeEventCtx, NodeHandler};

// ---------------------------------------------------------------------------
// Headless fixtures (same seams `navi-test` drives).
// ---------------------------------------------------------------------------

fn noop_host() -> RouterHost {
    RouterHost {
        refresh: Rc::new(|| {}),
        spawn: Rc::new(|_future: navi_router::state::LocalFuture| {}),
    }
}

fn make_node(id: &str, pat: &str) -> RouteNode {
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

struct NoInputs;

impl InputValues for NoInputs {
    fn value(&self, _id: &str) -> String {
        String::new()
    }
}

/// Installs a real router on the current thread with `routes`.
fn setup(routes: Vec<RouteNode>) -> RouterHandle {
    let handle = RouterHandle::new(
        Location::new("/"),
        WindowKey(1),
        Arc::new(RouteTree::from_nodes(routes)),
        noop_host(),
    );
    handle.install_current();
    handle
}

/// Installs the deep-link integration with the demo `naviapp` scheme.
fn install_naviapp() {
    deep_link::install(Config::new(["naviapp"])).expect("naviapp is a valid scheme");
}

/// The devtools model bound to the installed router's query client.
fn model(handle: &RouterHandle) -> SharedModel {
    Rc::new(RefCell::new(DevtoolsModel::new(
        handle.read().query_client.clone(),
        Rc::new(|| {}),
    )))
}

/// Flattened `(id, text)` pairs: every text node attributed to the nearest
/// ancestor div id (what a quoin adapter would address).
fn collect_texts(node: &Node, owner: &str, out: &mut Vec<(String, String)>) {
    match node {
        Node::Div(div) => {
            let id = div.id.clone().unwrap_or_else(|| owner.to_string());
            for child in &div.children {
                collect_texts(child, &id, out);
            }
        }
        Node::Text(text) => out.push((owner.to_string(), text.text.clone())),
        Node::StyledText(styled) => out.push((owner.to_string(), styled.text.clone())),
        Node::Button(button) => {
            if let Some(label) = &button.label {
                out.push((button.id.clone(), label.clone()));
            }
        }
        _ => {}
    }
}

fn node_id(node: &Node) -> Option<String> {
    match node {
        Node::Div(div) => div.id.clone(),
        Node::Button(button) => Some(button.id.clone()),
        _ => None,
    }
}

fn find_node<'a>(node: &'a Node, id: &str) -> Option<&'a Node> {
    if node_id(node).as_deref() == Some(id) {
        return Some(node);
    }
    match node {
        Node::Div(div) => div.children.iter().find_map(|c| find_node(c, id)),
        _ => None,
    }
}

/// The click handler attached to the node carrying `id`.
fn click_handler(root: &Node, id: &str) -> NodeHandler {
    find_node(root, id)
        .and_then(|node| match node {
            Node::Div(div) => div.on_click.clone(),
            Node::Button(button) => button.on_click.clone(),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no clickable node with id {id}"))
}

/// The State tab of a full panel render, as a flat `(id, text)` list.
fn render_state_texts(me: &SharedModel) -> Vec<(String, String)> {
    me.borrow_mut().tour_set_tab(DevtoolsTab::State);
    let panel = DevtoolsModel::render(me, &NoInputs, (800.0, 600.0));
    let mut texts = Vec::new();
    collect_texts(&panel, "", &mut texts);
    texts
}

fn values_of(texts: &[(String, String)]) -> Vec<&str> {
    texts.iter().map(|(_, t)| t.as_str()).collect()
}

// ---------------------------------------------------------------------------
// Deep-link viewer (nexum-plan.md Chunk 2).
// ---------------------------------------------------------------------------

/// nexum-plan.md Chunk 2 Task 5: the viewer lists processed attempts with a
/// status marker; `deep_link.rs` classifies `Success` / `ParseError`.
#[test]
fn processed_links_render_with_status_pills() {
    let handle = setup(vec![make_node("user", "/users/$id")]);
    install_naviapp();

    {
        let deep_links = deep_link::try_current().expect("installed");
        deep_links.lock().hub().push_url("naviapp://open/users/42");
        deep_links.lock().hub().push_url("not a url");
    }
    deep_link::poll();

    let me = model(&handle);
    let texts = render_state_texts(&me);
    let values = values_of(&texts);

    assert!(
        values.contains(&"Deep Links"),
        "the viewer section is titled: {values:?}"
    );
    assert!(
        values.iter().any(|t| t.contains("naviapp://open/users/42")),
        "the recorded URL is listed: {values:?}"
    );
    assert!(
        values.contains(&"success"),
        "the committed navigation records a success pill: {values:?}"
    );
    assert!(
        values.contains(&"parse error"),
        "the malformed URL records a parse-error pill: {values:?}"
    );
    assert!(
        values.iter().any(|t| t.contains("os")),
        "the system source is labeled: {values:?}"
    );
    assert!(
        values.iter().any(|t| t.contains("2 / ")),
        "the header shows the record count: {values:?}"
    );
    assert!(
        texts.iter().any(|(id, _)| id == ids::DEEP_LINKS),
        "the section carries a stable id: {texts:?}"
    );
}

/// `deep_link.rs`: an armed blocker joins the navigation to the
/// pending-navigation protocol and records `Blocked`.
#[test]
fn blocked_link_records_the_pending_protocol() {
    let handle = setup(vec![make_node("user", "/users/$id")]);
    install_naviapp();
    handle.update(|state| {
        state.add_blocker(navi_router::Blocker::new_sync(|_, _| true));
    });

    {
        let deep_links = deep_link::try_current().expect("installed");
        deep_links.lock().hub().push_url("naviapp://open/users/42");
    }
    deep_link::poll();

    let records = deep_link::try_current()
        .expect("installed")
        .lock()
        .log()
        .get();
    assert_eq!(records.len(), 1, "one processed URL");
    assert_eq!(records[0].status, DeepLinkStatus::Blocked);

    let me = model(&handle);
    let texts = render_state_texts(&me);
    let values = values_of(&texts);
    assert!(
        values.contains(&"blocked"),
        "the blocked status renders as its own pill: {values:?}"
    );
    assert!(
        values.iter().any(|t| t.contains("naviapp://open/users/42")),
        "the blocked URL is listed: {values:?}"
    );
}

/// nexum-plan.md Chunk 2 Task 5: the viewer header carries a Clear action.
#[test]
fn clear_button_empties_the_viewer() {
    let handle = setup(vec![make_node("user", "/users/$id")]);
    install_naviapp();

    {
        let deep_links = deep_link::try_current().expect("installed");
        deep_links.lock().hub().push_url("naviapp://open/users/42");
    }
    deep_link::poll();

    let me = model(&handle);
    me.borrow_mut().tour_set_tab(DevtoolsTab::State);
    let panel = DevtoolsModel::render(&me, &NoInputs, (800.0, 600.0));
    let on_click = click_handler(&panel, ids::DEEP_LINK_CLEAR);
    on_click(&mut NodeEventCtx::empty());

    let texts = render_state_texts(&me);
    let values = values_of(&texts);
    assert!(
        values.iter().any(|t| t.contains("0 / ")),
        "the log was cleared: {values:?}"
    );
    assert!(
        !values.iter().any(|t| t.contains("naviapp://open/users/42")),
        "the cleared record no longer renders: {values:?}"
    );
}

/// `deep_link.rs`: the log is bounded (`DEFAULT_DEEP_LINK_LOG_CAPACITY`), so
/// the viewer shows the bounded window, not unbounded growth.
#[test]
fn viewer_shows_the_bounded_log_window() {
    let handle = setup(vec![make_node("user", "/users/$id")]);
    install_naviapp();

    {
        let deep_links = deep_link::try_current().expect("installed");
        for i in 0..130 {
            deep_links
                .lock()
                .hub()
                .push_url(format!("naviapp://open/users/{i}"));
        }
    }
    deep_link::poll();

    let capacity = deep_link::try_current()
        .expect("installed")
        .lock()
        .log()
        .capacity();
    assert_eq!(capacity, 128, "the default capacity is 128");

    let me = model(&handle);
    let texts = render_state_texts(&me);
    let values = values_of(&texts);
    assert!(
        values.iter().any(|t| t.contains("128 / 128")),
        "the header shows the bounded count: {values:?}"
    );
    assert!(
        values
            .iter()
            .any(|t| t.contains("naviapp://open/users/129")),
        "the newest record is listed: {values:?}"
    );
    assert!(
        !values.iter().any(|t| t.contains("naviapp://open/users/0")),
        "the evicted oldest record is gone: {values:?}"
    );
}

/// nexum-plan.md Chunk 1 Task 3: cold-start URLs arrive with
/// `Source::CommandLine`; the viewer distinguishes them from OS hand-offs.
#[test]
fn command_line_source_is_labeled() {
    let handle = setup(vec![make_node("user", "/users/$id")]);
    install_naviapp();

    deep_link::push_launch_urls(["--flag", "naviapp://open/users/9"]);
    deep_link::poll();

    let me = model(&handle);
    let texts = render_state_texts(&me);
    let values = values_of(&texts);
    assert!(
        values.iter().any(|t| t.contains("cli")),
        "the command-line source is labeled: {values:?}"
    );
}

/// The viewer is discoverable even when no integration is installed on the
/// current thread (the feature is compiled in, the host did not opt in).
#[test]
fn uninstalled_integration_renders_the_hint() {
    let handle = setup(vec![make_node("user", "/users/$id")]);
    let me = model(&handle);

    let texts = render_state_texts(&me);
    let values = values_of(&texts);
    assert!(
        values.contains(&"Deep Links"),
        "the section is still titled: {values:?}"
    );
    assert!(
        values.contains(&"not installed"),
        "the uninstalled integration states so: {values:?}"
    );
}
