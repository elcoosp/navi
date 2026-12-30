//! Integration tests for the devtools Cache-tab enhancements
//! (detailed plan Chunk 8, "Enhance Cache Tab"): a data preview for the
//! selected cache row and pattern-based invalidation through the real
//! `rs-query` seams.
//!
//! The tests seed a real `rs_query::QueryClient` cache with loader
//! payloads (`AnyData`), render the real `DevtoolsModel` Cache tab, and
//! invoke the same quoin `Node` click handlers an adapter would fire.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use navi_devtools::{DevtoolsModel, DevtoolsTab, SharedModel, ids};
use navi_router::AnyData;
use quoin_ui::{InputValues, Node, NodeEnv, NodeEventCtx, NodeHandler};
use rs_query::{QueryClient, QueryKey, QueryOptions};
use serde_json::json;

// ---------------------------------------------------------------------------
// Headless fixtures.
// ---------------------------------------------------------------------------

struct NoInputs;

impl InputValues for NoInputs {
    fn value(&self, _id: &str) -> String {
        String::new()
    }
}

/// An env-backed event context feeding `ctx.input_value` lookups —
/// what the adapter reports for live text inputs.
struct InputEnv {
    values: HashMap<String, String>,
}

impl NodeEnv for InputEnv {
    fn write_clipboard(&mut self, _text: &str) {}
    fn open_url(&mut self, _url: &str) {}
    fn input_value(&self, id: &str) -> Option<String> {
        self.values.get(id).cloned()
    }
}

fn model() -> SharedModel {
    Rc::new(RefCell::new(DevtoolsModel::new(
        QueryClient::new(),
        Rc::new(|| {}),
    )))
}

/// Seeds one cache entry the way the loader path stores payloads.
fn seed(me: &SharedModel, key: &str, data: AnyData) {
    me.borrow()
        .query_client()
        .set_query_data(&QueryKey::new(key), data, QueryOptions::default());
}

fn node_id(node: &Node) -> Option<String> {
    match node {
        Node::Div(div) => div.id.clone(),
        Node::Button(button) => Some(button.id.clone()),
        _ => None,
    }
}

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

fn find_node<'a>(node: &'a Node, id: &str) -> Option<&'a Node> {
    if node_id(node).as_deref() == Some(id) {
        return Some(node);
    }
    match node {
        Node::Div(div) => div.children.iter().find_map(|c| find_node(c, id)),
        _ => None,
    }
}

/// The click handler attached to the div/button carrying `id`.
fn click_handler(root: &Node, id: &str) -> NodeHandler {
    let handler = find_node(root, id).map(|node| match node {
        Node::Div(div) => div.on_click.clone(),
        Node::Button(button) => button.on_click.clone(),
        _ => None,
    });
    handler
        .flatten()
        .unwrap_or_else(|| panic!("no clickable node with id {id}"))
}

/// The cache `DataTable`'s built cell for `(row, column)` — exactly what a
/// quoin adapter materializes per visible cell.
fn cache_table_cell(root: &Node, row: usize, col: usize) -> Node {
    fn walk(node: &Node) -> Option<&quoin_ui::TableNode> {
        match node {
            Node::Table(table) => Some(table),
            Node::Div(div) => div.children.iter().find_map(walk),
            _ => None,
        }
    }
    let table = walk(root).expect("the cache tab renders a data table");
    (table.cell)(row, col)
}

/// Renders the Cache tab and returns the flat `(id, text)` list.
fn render_cache_texts(me: &SharedModel) -> Vec<(String, String)> {
    me.borrow_mut().tour_set_tab(DevtoolsTab::Cache);
    let panel = DevtoolsModel::render(me, &NoInputs, (800.0, 600.0));
    let mut texts = Vec::new();
    collect_texts(&panel, "", &mut texts);
    texts
}

// ---------------------------------------------------------------------------
// Data preview (plan Step 8.3.1).
// ---------------------------------------------------------------------------

#[test]
fn selected_cache_row_previews_its_json_payload() {
    let me = model();
    seed(
        &me,
        "users?page=1",
        AnyData::new(json!({ "users": ["Ada", "Grace"] })),
    );
    me.borrow_mut().select_cache_entry("users?page=1");

    let texts = render_cache_texts(&me);
    let values: Vec<&str> = texts.iter().map(|(_, t)| t.as_str()).collect();
    assert!(
        values.contains(&"\"Ada\""),
        "the preview renders the payload as a JSON tree: {values:?}"
    );
    assert!(
        texts
            .iter()
            .any(|(id, _)| id == &format!("{}-users", ids::CACHE_PREVIEW)),
        "preview rows carry stable ids: {texts:?}"
    );

    // Deselecting hides the preview again.
    me.borrow_mut().select_cache_entry("users?page=1");
    let texts = render_cache_texts(&me);
    assert!(
        !texts
            .iter()
            .any(|(id, _)| id.starts_with(ids::CACHE_PREVIEW)),
        "no preview without a selected row: {texts:?}"
    );
}

#[test]
fn cache_inspect_button_toggles_the_selection() {
    let me = model();
    seed(&me, "posts?page=2", AnyData::new(json!({ "page": 2 })));

    me.borrow_mut().tour_set_tab(DevtoolsTab::Cache);
    let panel = DevtoolsModel::render(&me, &NoInputs, (800.0, 600.0));
    let actions = cache_table_cell(&panel, 0, 3);
    let handler = click_handler(&actions, "cache-inspect-posts?page=2");
    handler(&mut NodeEventCtx::empty());

    let texts = render_cache_texts(&me);
    let values: Vec<&str> = texts.iter().map(|(_, t)| t.as_str()).collect();
    assert!(
        values.contains(&"2"),
        "clicking inspect renders the selected row's payload: {values:?}"
    );
}

#[test]
fn non_json_payload_renders_the_fallback_text() {
    let me = model();
    seed(&me, "binary", AnyData::new(42_u32));
    me.borrow_mut().select_cache_entry("binary");

    let texts = render_cache_texts(&me);
    let values: Vec<&str> = texts.iter().map(|(_, t)| t.as_str()).collect();
    assert!(
        values.iter().any(|t| t.contains("non-JSON")),
        "un-inspectable payloads state so instead of rendering a fake tree: {values:?}"
    );
    assert!(
        !texts
            .iter()
            .any(|(id, _)| id.starts_with(ids::CACHE_PREVIEW)),
        "no tree rows for a non-JSON payload: {texts:?}"
    );
}

// ---------------------------------------------------------------------------
// Pattern invalidation (plan Step 8.3.2).
// ---------------------------------------------------------------------------

#[test]
fn pattern_invalidate_marks_only_matching_entries_stale() {
    let me = model();
    seed(&me, "users?page=1", AnyData::new(json!("u")));
    seed(&me, "posts?page=1", AnyData::new(json!("p")));

    me.borrow_mut().tour_set_tab(DevtoolsTab::Cache);
    let panel = DevtoolsModel::render(&me, &NoInputs, (800.0, 600.0));
    let handler = click_handler(&panel, "cache-pattern-invalidate");
    let mut env = InputEnv {
        values: HashMap::from([(ids::CACHE_PATTERN.to_string(), "users".to_string())]),
    };
    handler(&mut NodeEventCtx {
        env: Some(&mut env),
    });

    let users_stale = me
        .borrow()
        .query_client()
        .cache
        .get("users?page=1")
        .expect("users entry")
        .is_stale;
    let posts_stale = me
        .borrow()
        .query_client()
        .cache
        .get("posts?page=1")
        .expect("posts entry")
        .is_stale;
    assert!(users_stale, "the `users` entry went stale");
    assert!(!posts_stale, "the `posts` entry is untouched");

    let texts = render_cache_texts(&me);
    let values: Vec<&str> = texts.iter().map(|(_, t)| t.as_str()).collect();
    assert!(
        values.iter().any(|t| t.contains("Invalidated 1")),
        "the invalidation count is surfaced in the tab: {values:?}"
    );
}

#[test]
fn empty_pattern_invalidate_is_a_no_op() {
    let me = model();
    seed(&me, "users?page=1", AnyData::new(json!("u")));

    me.borrow_mut().tour_set_tab(DevtoolsTab::Cache);
    let panel = DevtoolsModel::render(&me, &NoInputs, (800.0, 600.0));
    let handler = click_handler(&panel, "cache-pattern-invalidate");
    let mut env = InputEnv {
        values: HashMap::from([(ids::CACHE_PATTERN.to_string(), "   ".to_string())]),
    };
    handler(&mut NodeEventCtx {
        env: Some(&mut env),
    });

    assert!(
        !me.borrow()
            .query_client()
            .cache
            .get("users?page=1")
            .expect("users entry")
            .is_stale,
        "a blank pattern never invalidates"
    );
    let texts = render_cache_texts(&me);
    assert!(
        !texts.iter().any(|(_, t)| t.contains("Invalidated")),
        "no stale count after a no-op: {texts:?}"
    );
}
