//! Integration tests for the devtools Search Params Inspector
//! (docs/feature-parity.md §5.3 / detailed plan Chunk 8, search-tree step):
//! "Show parsed and validated search params for the active route in the
//! devtools panel" as "a collapsible JSON tree displaying
//! `RouterState::current_location().search`" that "updates when location
//! changes".
//!
//! The tests drive the REAL seams headlessly: a real `RouterState`
//! navigation (which resolves `default_search` + `search_middlewares`
//! exactly once per commit) feeds a real `DevtoolsModel` render, and the
//! produced `quoin_ui::Node` trees are walked like a quoin adapter would.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use navi_core::WindowKey;
use navi_devtools::{DevtoolsModel, DevtoolsTab, SharedModel, ids};
use navi_router::{
    LoaderMode, Location, NavigateOptions, RouteNode, RoutePattern, RouteTree, RouterHandle,
    RouterHost,
};
use quoin_ui::{InputValues, Node};
use serde_json::json;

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

/// A route whose committed search is normalized exactly like the
/// `/search-defaults` demo: defaults fill missing params, the middleware
/// lower-cases `sort` and strips the internal `internal` param.
fn searched_route() -> RouteNode {
    let mut node = make_node("searched", "/searched");
    node.default_search = Some(json!({ "page": 1, "sort": "asc" }));
    node.search_middlewares = vec![Arc::new(|search: &mut serde_json::Value| {
        if let Some(sort) = search.get_mut("sort")
            && let Some(raw) = sort.as_str()
        {
            *sort = json!(raw.to_lowercase());
        }
        if let serde_json::Value::Object(map) = search {
            map.remove("internal");
        }
    })];
    node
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

/// The devtools model bound to the installed router's query client.
fn model(handle: &RouterHandle) -> SharedModel {
    Rc::new(std::cell::RefCell::new(DevtoolsModel::new(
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

/// The State tab of a full panel render, as a flat `(id, text)` list.
fn render_state_texts(me: &SharedModel) -> Vec<(String, String)> {
    me.borrow_mut().tour_set_tab(DevtoolsTab::State);
    let panel = DevtoolsModel::render(me, &NoInputs, (800.0, 600.0));
    let mut texts = Vec::new();
    collect_texts(&panel, "", &mut texts);
    texts
}

// ---------------------------------------------------------------------------
// Search Params Inspector (§5.3).
// ---------------------------------------------------------------------------

#[test]
fn committed_search_renders_as_a_json_tree() {
    let handle = setup(vec![searched_route(), make_node("__root__", "/")]);
    handle.update(|state| {
        state.navigate(
            Location::new("/searched?internal=x&sort=DESC"),
            &NavigateOptions::default(),
        );
    });

    let me = model(&handle);
    let texts = render_state_texts(&me);
    let values: Vec<&str> = texts.iter().map(|(_, t)| t.as_str()).collect();

    // The committed (defaults-filled, middleware-applied) search is what the
    // tree shows — `default_search` filled `page`, the middleware
    // lower-cased `sort` and stripped `internal`.
    assert!(
        values.contains(&"1"),
        "default_search-filled `page` must render as a scalar row: {values:?}"
    );
    assert!(
        values.contains(&"\"desc\""),
        "middleware-lower-cased `sort` must render quoted: {values:?}"
    );
    assert!(
        !values.iter().any(|t| t.contains("internal")),
        "middleware-stripped params must not render: {values:?}"
    );
    assert!(
        texts
            .iter()
            .any(|(id, _)| id == &format!("{}-page", ids::SEARCH_TREE)),
        "the `page` row carries a stable tree id: {texts:?}"
    );
}

#[test]
fn search_tree_rows_collapse_and_re_expand() {
    // A nested committed search — here supplied by the route's
    // `default_search`, one of the search-resolution inputs the router
    // merges on every navigation.
    let mut home = make_node("home", "/");
    home.default_search = Some(json!({ "user": { "name": "Ada", "tags": ["rust"] } }));
    let handle = setup(vec![home]);
    handle.update(|state| {
        state.navigate(Location::new("/"), &NavigateOptions::default());
    });

    let me = model(&handle);
    let texts = render_state_texts(&me);
    let values: Vec<&str> = texts.iter().map(|(_, t)| t.as_str()).collect();
    assert!(
        values.contains(&"\"Ada\""),
        "nested object values render under their key: {values:?}"
    );
    assert!(
        texts
            .iter()
            .any(|(id, _)| id == &format!("{}-user", ids::SEARCH_TREE)),
        "the `user` object row is a collapsible tree node: {texts:?}"
    );

    // Collapse the `user` subtree: the container row stays, its children go.
    me.borrow_mut().toggle_search_node("user");
    let texts = render_state_texts(&me);
    let values: Vec<&str> = texts.iter().map(|(_, t)| t.as_str()).collect();
    assert!(
        values.contains(&"user"),
        "the collapsed container row itself stays visible: {values:?}"
    );
    assert!(
        !values.contains(&"\"Ada\""),
        "collapsing a container hides its subtree: {values:?}"
    );

    // Re-expand restores the nested rows.
    me.borrow_mut().toggle_search_node("user");
    let texts = render_state_texts(&me);
    let values: Vec<&str> = texts.iter().map(|(_, t)| t.as_str()).collect();
    assert!(
        values.contains(&"\"Ada\""),
        "re-expanding restores rows: {values:?}"
    );
}

#[test]
fn search_tree_rows_start_with_a_query_string() {
    let handle = setup(vec![make_node("home", "/")]);
    handle.update(|state| {
        state.navigate(Location::new("/?page=3"), &NavigateOptions::default());
    });

    let me = model(&handle);
    let texts = render_state_texts(&me);
    let values: Vec<&str> = texts.iter().map(|(_, t)| t.as_str()).collect();
    assert!(
        values.contains(&"?page=3"),
        "the committed query string summarizes the tree: {values:?}"
    );
}

#[test]
fn empty_search_renders_the_none_placeholder() {
    let handle = setup(vec![make_node("home", "/")]);
    let me = model(&handle);

    let texts = render_state_texts(&me);
    let values: Vec<&str> = texts.iter().map(|(_, t)| t.as_str()).collect();
    assert!(
        values.contains(&"None"),
        "an empty committed search keeps the `None` placeholder: {values:?}"
    );
    assert!(
        !texts.iter().any(|(id, _)| id.starts_with(ids::SEARCH_TREE)),
        "no tree is rendered without search params: {texts:?}"
    );
}

#[test]
fn inspector_updates_when_the_location_changes() {
    let handle = setup(vec![make_node("home", "/")]);
    let me = model(&handle);

    // Start with no search: placeholder.
    let values: Vec<String> = render_state_texts(&me)
        .into_iter()
        .map(|(_, t)| t)
        .collect();
    assert!(
        values.contains(&"None".to_string()),
        "the first render shows the empty-search placeholder: {values:?}"
    );

    // Navigate with a query: the next render shows the committed value.
    handle.update(|state| {
        state.navigate(Location::new("/?q=navi"), &NavigateOptions::default());
    });
    let values: Vec<String> = render_state_texts(&me)
        .into_iter()
        .map(|(_, t)| t)
        .collect();
    assert!(
        values.contains(&"\"navi\"".to_string()),
        "the inspector re-reads the committed location every render: {values:?}"
    );
}
