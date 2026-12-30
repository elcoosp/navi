//! Collapsible JSON tree widget shared by the devtools inspectors
//! (docs/feature-parity.md §5.3, detailed plan Chunk 8 "Enhance Cache
//! Tab"). The flatten step is a pure sans-IO function over a
//! `serde_json::Value` plus a collapsed-path set, so the inspectors keep
//! the crate's model/render split: rows decide visibility, the renderer
//! maps rows to `quoin_ui::Node` trees with injected toggle handlers.

use std::rc::Rc;

use quoin_ui::{Node, NodeFontWeight, StyleCmd, TextColor, ThemeToken, button};
use rustc_hash::FxHashSet;
use serde_json::Value;

/// The kind of a JSON tree row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum JsonKind {
    /// A JSON object; children render under it when expanded.
    Object,
    /// A JSON array; children render under it when expanded.
    Array,
    /// A leaf scalar (string / number / bool / null).
    Scalar,
}

/// One visible row of the flattened tree. `path` is the stable identity
/// used for collapse state and node ids; it is a `/`-joined chain of
/// object keys and `[i]` array indices rooted at the empty string.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct JsonRow {
    /// Stable path of this row (`""` for top-level entries of the root).
    pub path: String,
    /// Rendered key (object key, `[i]` index, or the value itself for a
    /// top-level scalar root).
    pub key: String,
    /// Indentation level (top-level entries are `0`).
    pub depth: usize,
    /// What this row holds.
    pub kind: JsonKind,
    /// Rendered scalar text for [`JsonKind::Scalar`] rows.
    pub scalar: Option<String>,
    /// Whether this row exposes a collapse/expand affordance (non-empty
    /// containers only; `{}` and `[]` collapse to leaf rows).
    pub expandable: bool,
}

/// The display text for a scalar JSON value: strings render quoted,
/// numbers/booleans/null render as their JSON spelling.
#[must_use]
pub(crate) fn scalar_text(value: &Value) -> String {
    match value {
        Value::String(s) => format!("{s:?}"),
        Value::Null => "null".to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        // Containers never render through `scalar_text`; callers see them
        // as expandable rows instead.
        Value::Object(_) | Value::Array(_) => String::new(),
    }
}

/// Child key for object entries.
fn child_path(parent: &str, key: &str) -> String {
    if parent.is_empty() {
        key.to_string()
    } else {
        format!("{parent}/{key}")
    }
}

/// Flattens `value` into the rows currently visible under `collapsed`
/// (paths whose subtree is hidden). Containers list their children after
/// them; every top-level entry renders at depth `0`.
#[must_use]
pub(crate) fn flatten_json(value: &Value, collapsed: &FxHashSet<String>) -> Vec<JsonRow> {
    let mut rows = Vec::new();
    match value {
        Value::Object(map) => {
            for (key, child) in map {
                push_row(&mut rows, &child_path("", key), key, 0, child, collapsed);
            }
        }
        Value::Array(items) => {
            for (index, child) in items.iter().enumerate() {
                let path = format!("[{index}]");
                push_row(&mut rows, &path, &path, 0, child, collapsed);
            }
        }
        scalar => {
            // A bare scalar root (or nothing): still one inspectable row.
            rows.push(JsonRow {
                path: String::new(),
                key: scalar_text(scalar),
                depth: 0,
                kind: JsonKind::Scalar,
                scalar: Some(scalar_text(scalar)),
                expandable: false,
            });
        }
    }
    rows
}

/// Pushes the row for `value` at `path`, then — when not collapsed — its
/// visible children.
fn push_row(
    rows: &mut Vec<JsonRow>,
    path: &str,
    key: &str,
    depth: usize,
    value: &Value,
    collapsed: &FxHashSet<String>,
) {
    let (kind, scalar, child_count) = match value {
        Value::Object(map) => (JsonKind::Object, None, map.len()),
        Value::Array(items) => (JsonKind::Array, None, items.len()),
        scalar => (JsonKind::Scalar, Some(scalar_text(scalar)), 0),
    };
    // Empty containers collapse to leaf rows (`{}` / `[]`).
    let is_expandable = matches!(kind, JsonKind::Object | JsonKind::Array) && child_count > 0;
    // The key arrives pre-rendered: object entries carry their key, array
    // items their `[i]` index (both chosen by the callers below).
    rows.push(JsonRow {
        path: path.to_string(),
        key: key.to_string(),
        depth,
        kind,
        scalar,
        expandable: is_expandable,
    });
    if !is_expandable || collapsed.contains(path) {
        return;
    }
    match value {
        Value::Object(map) => {
            for (child_key, child) in map {
                let child_path = child_path(path, child_key);
                push_row(rows, &child_path, child_key, depth + 1, child, collapsed);
            }
        }
        Value::Array(items) => {
            for (index, child) in items.iter().enumerate() {
                let child_path = if path.is_empty() {
                    format!("[{index}]")
                } else {
                    format!("{path}[{index}]")
                };
                push_row(
                    rows,
                    &child_path,
                    &format!("[{index}]"),
                    depth + 1,
                    child,
                    collapsed,
                );
            }
        }
        _ => {}
    }
}

/// Renders the flattened rows as an indented `quoin_ui::Node` tree. Each
/// expandable row carries a chevron button whose handler calls
/// `on_toggle(path)`; scalar rows show their quoted/spelled value.
pub(crate) fn render_json_rows(
    id_prefix: &str,
    rows: &[JsonRow],
    collapsed: &FxHashSet<String>,
    on_toggle: &Rc<dyn Fn(String)>,
) -> Node {
    let mut container = Node::div().styles([StyleCmd::Flex, StyleCmd::FlexCol, StyleCmd::Gap(2.0)]);

    for row in rows {
        let indent = 16.0 * f32::from(u16::try_from(row.depth).unwrap_or(u16::MAX));
        let is_collapsed = collapsed.contains(&row.path);

        let mut line = Node::div()
            .id(format!("{id_prefix}-{}", row.path))
            .styles([
                StyleCmd::Flex,
                StyleCmd::ItemsCenter,
                StyleCmd::Gap(6.0),
                StyleCmd::PaddingLeft(indent),
            ])
            .child(
                Node::div()
                    .styles([
                        StyleCmd::TextColor(TextColor::Token(ThemeToken::Primary)),
                        StyleCmd::TextSize(12.0),
                    ])
                    .child(row.key.clone()),
            );

        if row.expandable {
            let toggle_path = row.path.clone();
            let toggle = Rc::clone(on_toggle);
            line = line.child(
                button(format!("{id_prefix}-toggle-{}", row.path))
                    .icon(if is_collapsed {
                        "chevron-right"
                    } else {
                        "chevron-down"
                    })
                    .ghost()
                    .xsmall()
                    .on_click(move |_ctx| toggle(toggle_path.clone())),
            );
        } else if let Some(text) = &row.scalar {
            line = line.child(
                Node::div()
                    .styles([
                        StyleCmd::TextColor(TextColor::Token(ThemeToken::Foreground)),
                        StyleCmd::FontWeight(NodeFontWeight::Medium),
                        StyleCmd::TextSize(12.0),
                    ])
                    .child(text.clone()),
            );
        }

        container = container.child(line.build());
    }

    container.build()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn paths(rows: &[JsonRow]) -> Vec<String> {
        rows.iter().map(|row| row.path.clone()).collect()
    }

    #[test]
    fn flatten_lists_top_level_entries_with_scalars() {
        let value = json!({ "page": 3, "flag": true, "name": "navi" });
        let rows = flatten_json(&value, &FxHashSet::default());
        // Row order follows the map's iteration order, which is
        // feature-dependent (`preserve_order` unifies in from other
        // workspace crates) — assert by path, not position.
        let mut got = paths(&rows);
        got.sort();
        assert_eq!(
            got,
            vec!["flag".to_string(), "name".to_string(), "page".to_string()]
        );
        let scalar_of = |path: &str| {
            rows.iter()
                .find(|row| row.path == path)
                .and_then(|row| row.scalar.as_deref())
        };
        assert_eq!(scalar_of("flag"), Some("true"));
        assert_eq!(scalar_of("name"), Some("\"navi\""));
        assert_eq!(scalar_of("page"), Some("3"));
        assert!(rows.iter().all(|row| !row.expandable));
    }

    #[test]
    fn nested_containers_render_children_with_stable_paths() {
        let value = json!({ "user": { "name": "Ada", "tags": ["rust", "router"] } });
        let rows = flatten_json(&value, &FxHashSet::default());
        let mut got = paths(&rows);
        got.sort();
        assert_eq!(
            got,
            vec![
                "user".to_string(),
                "user/name".to_string(),
                "user/tags".to_string(),
                "user/tags[0]".to_string(),
                "user/tags[1]".to_string(),
            ]
        );
        let row_of = |path: &str| rows.iter().find(|row| row.path == path);
        assert!(row_of("user").unwrap().expandable, "objects are expandable");
        assert!(
            row_of("user/tags").unwrap().expandable,
            "non-empty arrays are expandable"
        );
        assert_eq!(
            row_of("user/name").unwrap().scalar.as_deref(),
            Some("\"Ada\"")
        );
        assert_eq!(
            row_of("user/tags[0]").unwrap().scalar.as_deref(),
            Some("\"rust\"")
        );
    }

    #[test]
    fn collapsing_a_container_hides_its_subtree_only() {
        let value = json!({ "user": { "name": "Ada" }, "keep": 1 });
        let collapsed: FxHashSet<String> = ["user".to_string()].into_iter().collect();
        let rows = flatten_json(&value, &collapsed);
        let mut got = paths(&rows);
        got.sort();
        assert_eq!(
            got,
            vec!["keep".to_string(), "user".to_string()],
            "the collapsed container row stays, its children do not"
        );
    }

    #[test]
    fn empty_containers_and_scalar_roots_are_leaves() {
        let value = json!({ "empty": {}, "list": [] });
        let rows = flatten_json(&value, &FxHashSet::default());
        assert!(rows.iter().all(|row| !row.expandable));

        let rows = flatten_json(&json!("bare"), &FxHashSet::default());
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].scalar.as_deref(), Some("\"bare\""));
    }

    #[test]
    fn arrays_collapse_by_index_path() {
        let value = json!({ "tags": ["a", "b"] });
        let collapsed: FxHashSet<String> = ["tags".to_string()].into_iter().collect();
        let rows = flatten_json(&value, &collapsed);
        assert_eq!(paths(&rows), vec!["tags".to_string()]);

        let rows = flatten_json(&value, &FxHashSet::default());
        assert_eq!(
            paths(&rows),
            vec![
                "tags".to_string(),
                "tags[0]".to_string(),
                "tags[1]".to_string()
            ]
        );
    }

    #[test]
    fn render_produces_rows_with_toggle_handlers() {
        let value = json!({ "user": { "name": "Ada" } });
        let rows = flatten_json(&value, &FxHashSet::default());
        let toggled: std::rc::Rc<std::cell::RefCell<Vec<String>>> =
            std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let sink = std::rc::Rc::clone(&toggled);
        let on_toggle: std::rc::Rc<dyn Fn(String)> =
            Rc::new(move |path| sink.borrow_mut().push(path));
        let node = render_json_rows("tree", &rows, &FxHashSet::default(), &on_toggle);

        // The `user` row carries a chevron button wired to the toggle sink.
        let Node::Div(div) = &node else {
            panic!("tree renders a div container");
        };
        let mut found_toggle = false;
        for child in &div.children {
            if let Node::Div(row) = child {
                for sub in &row.children {
                    if let Node::Button(button) = sub
                        && button.id == "tree-toggle-user"
                    {
                        found_toggle = true;
                        let handler = button.on_click.clone().expect("toggle handler");
                        handler(&mut quoin_ui::NodeEventCtx::empty());
                    }
                }
            }
        }
        assert!(found_toggle, "the expandable row renders a toggle button");
        assert_eq!(
            toggled.borrow().as_slice(),
            ["user".to_string()],
            "the chevron click toggles the row path"
        );
    }
}
