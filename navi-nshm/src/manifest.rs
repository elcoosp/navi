//! Route manifest: a small JSON description of a [`RouteTree`], so a TSX
//! app can hand its route table to the Rust engine without writing Rust.

use std::collections::HashMap;

use navi_router_core::{LoaderMode, RouteNode, RoutePattern, RouteTree};
use serde::Deserialize;

/// A route manifest: the routes and, optionally, the initial location.
///
/// ```json
/// {
///   "initial": "/",
///   "routes": [
///     { "id": "root", "path": "/", "layout": true },
///     { "id": "home", "path": "/", "parent": "root", "index": true },
///     { "id": "user", "path": "/users/$id", "parent": "root" }
///   ]
/// }
/// ```
#[derive(Debug, Clone, Default, Deserialize)]
pub struct RouteManifest {
    /// The routes, in any order (parents are linked by id).
    #[serde(default)]
    pub routes: Vec<RouteEntry>,
    /// The initial location, `"/"` when absent.
    #[serde(default)]
    pub initial: Option<String>,
}

/// One route in a [`RouteManifest`].
#[derive(Debug, Clone, Deserialize)]
pub struct RouteEntry {
    /// The route's id.
    pub id: String,
    /// The route pattern (`/users/$id`, `/*`, ...).
    #[serde(alias = "pattern")]
    pub path: String,
    /// The parent route's id, when nested.
    #[serde(default)]
    pub parent: Option<String>,
    /// A layout route (renders an outlet, may share its pattern).
    #[serde(default, alias = "isLayout")]
    pub layout: bool,
    /// An index route.
    #[serde(default, alias = "isIndex")]
    pub index: bool,
    /// Whether the route has a loader.
    #[serde(default, alias = "hasLoader")]
    pub has_loader: bool,
}

/// Parses a manifest and builds its validated route tree.
///
/// # Errors
///
/// Returns a message when the JSON is invalid, the manifest is empty, an id
/// is blank, or the route tree fails [`RouteTree::validate`].
pub fn parse_manifest(json: &str) -> Result<(RouteTree, Option<String>), String> {
    let manifest: RouteManifest =
        serde_json::from_str(json).map_err(|error| format!("invalid route manifest: {error}"))?;
    let tree = tree_from_manifest(&manifest)?;
    Ok((tree, manifest.initial))
}

/// Builds and validates a [`RouteTree`] from `manifest`.
///
/// # Errors
///
/// Returns a message when there is no route, a route has a blank id, or the
/// tree fails [`RouteTree::validate`] (unknown parent, cycle, duplicate
/// pattern, ...).
pub fn tree_from_manifest(manifest: &RouteManifest) -> Result<RouteTree, String> {
    if manifest.routes.is_empty() {
        return Err("route manifest has no routes".to_string());
    }
    let mut tree = RouteTree::new();
    for entry in &manifest.routes {
        if entry.id.trim().is_empty() {
            return Err("a route in the manifest has a blank id".to_string());
        }
        tree.add_route(RouteNode {
            id: entry.id.clone(),
            pattern: RoutePattern::parse(&entry.path),
            parent: entry.parent.clone(),
            is_layout: entry.layout,
            is_index: entry.index,
            has_loader: entry.has_loader,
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
        });
    }
    tree.validate().map_err(|error| error.to_string())?;
    Ok(tree)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST: &str = r#"{
        "initial": "/",
        "routes": [
            { "id": "root", "path": "/", "layout": true },
            { "id": "home", "path": "/", "parent": "root", "index": true },
            { "id": "user", "path": "/users/$id", "parent": "root" }
        ]
    }"#;

    #[test]
    fn builds_a_valid_tree_with_aliases_and_camel_case_keys() {
        let json = r#"{
            "routes": [
                { "id": "root", "pattern": "/", "isLayout": true },
                { "id": "home", "path": "/", "parent": "root", "isIndex": true },
                { "id": "user", "path": "/users/$id", "parent": "root", "hasLoader": true }
            ]
        }"#;
        let (tree, initial) = parse_manifest(json).expect("parses");
        assert!(initial.is_none());
        assert_eq!(tree.len(), 3);
        let (params, node) = tree.match_path("/users/7").expect("matches");
        assert_eq!(node.id, "user");
        assert_eq!(params.get("id").map(String::as_str), Some("7"));
        assert!(node.has_loader);
    }

    #[test]
    fn rejects_empty_and_invalid_manifests() {
        assert!(parse_manifest("not json").is_err());
        assert!(parse_manifest(r#"{ "routes": [] }"#).is_err());
        assert!(parse_manifest(r#"{ "routes": [{ "id": " ", "path": "/" }] }"#).is_err());
        let unknown_parent = r#"{ "routes": [{ "id": "a", "path": "/a", "parent": "nope" }] }"#;
        assert!(parse_manifest(unknown_parent).is_err());
    }

    #[test]
    fn exposes_the_manifest_initial_location() {
        let (tree, initial) = parse_manifest(MANIFEST).expect("parses");
        assert_eq!(initial.as_deref(), Some("/"));
        assert_eq!(tree.len(), 3);
    }
}
