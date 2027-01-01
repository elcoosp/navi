//! Pure navigation engine: navi's [`RouterCore`] plus a small listener list.
//!
//! It has no NSH dependency, so matching, params, navigation and history are
//! unit-testable without a runtime. The NSH module layer in [`crate`] wraps
//! it with the location signal and TSX callbacks.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use navi_router_core::{Location, NavigateOptions, NavigationEffect, RouteTree, RouterCore};

/// Base used to format a [`Location`] as an address (`pathname?query#hash`).
const ADDRESS_BASE: &str = "http://navi.local";

/// The result of matching a path: the matched route's id and its dynamic
/// params.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteMatch {
    /// The matched route's id.
    pub route_id: String,
    /// Dynamic params, keyed by param name.
    pub params: BTreeMap<String, String>,
}

impl RouteMatch {
    fn from_core(
        (params, node): (HashMap<String, String>, Arc<navi_router_core::RouteNode>),
    ) -> Self {
        Self {
            route_id: node.id.clone(),
            params: params.into_iter().collect(),
        }
    }
}

/// The relative address of `location` (`pathname?query#hash`), the form TSX
/// sees as the current location and the form published to NSH.
#[must_use]
pub fn address_of(location: &Location) -> String {
    let full = location.to_url(ADDRESS_BASE);
    let rest = full.strip_prefix(ADDRESS_BASE).unwrap_or(&full);
    if rest.is_empty() {
        "/".to_string()
    } else {
        rest.to_string()
    }
}

/// The router address (`pathname?query#hash`) of an app URL: an `http(s)`
/// page URL loses its origin, any other URL (a scheme link, a relative
/// path) loses its scheme and authority. The inverse of publishing an
/// address on the web.
#[must_use]
pub(crate) fn path_of_url(url: &str) -> String {
    let path = match url.split_once("://") {
        Some((scheme, rest))
            if scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https") =>
        {
            rest.find(['/', '?', '#']).map_or("/", |at| &rest[at..])
        }
        Some((_, rest)) => rest,
        None => url,
    };
    if path.starts_with('/') {
        path.to_string()
    } else {
        format!("/{path}")
    }
}

/// A change listener: called with the new address after every committed
/// move.
type ChangeListener = Box<dyn Fn(&str) + Send + Sync>;

/// The router engine driven by the NSH module: a [`RouterCore`] over one
/// route tree, and listeners told the new address after every committed
/// navigation or history move.
pub struct NaviEngine {
    core: RouterCore,
    listeners: Vec<ChangeListener>,
}

impl NaviEngine {
    /// A router over `tree` starting at `initial` (no match is required for
    /// the initial location).
    #[must_use]
    pub fn new(tree: RouteTree, initial: &str) -> Self {
        Self {
            core: RouterCore::new(Location::new(initial), Arc::new(tree)),
            listeners: Vec::new(),
        }
    }

    /// The current location.
    #[must_use]
    pub fn location(&self) -> Location {
        self.core.current_location()
    }

    /// The current location as an address (`pathname?query#hash`).
    #[must_use]
    pub fn address(&self) -> String {
        address_of(&self.core.current_location())
    }

    /// Matches `path` (query and hash ignored) without navigating.
    #[must_use]
    pub fn route_match(&self, path: &str) -> Option<RouteMatch> {
        let pathname = Location::new(path).pathname;
        self.core.match_path(&pathname).map(RouteMatch::from_core)
    }

    /// The route currently shown, if any.
    #[must_use]
    pub fn current_match(&self) -> Option<RouteMatch> {
        self.core
            .current_match_ref()
            .map(|(params, node)| RouteMatch {
                route_id: node.id.clone(),
                params: params.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
            })
    }

    /// Registers `listener`, called with the new address after every
    /// committed move.
    pub fn on_change(&mut self, listener: impl Fn(&str) + Send + Sync + 'static) {
        self.listeners.push(Box::new(listener));
    }

    /// Pushes a new history entry for `path`. Returns whether the path
    /// matched a route and the move was committed.
    pub fn push(&mut self, path: &str) -> bool {
        self.go_to(path, false)
    }

    /// Replaces the current history entry with `path`. Returns whether the
    /// path matched a route and the move was committed.
    pub fn replace(&mut self, path: &str) -> bool {
        self.go_to(path, true)
    }

    /// Navigates to `path`, replacing the current entry when `replace` is
    /// `Some(true)`.
    pub fn navigate(&mut self, path: &str, replace: Option<bool>) -> bool {
        self.go_to(path, replace.unwrap_or(false))
    }

    /// Steps back one history entry. Returns whether the history moved.
    pub fn back(&mut self) -> bool {
        let moved = self.core.back();
        if moved {
            self.notify();
        }
        moved
    }

    /// Steps forward one history entry. Returns whether the history moved.
    pub fn forward(&mut self) -> bool {
        let moved = self.core.forward();
        if moved {
            self.notify();
        }
        moved
    }

    /// Moves `delta` entries in the history (clamped to the valid range).
    pub fn go(&mut self, delta: isize) {
        let before = self.address();
        self.core.go(delta);
        if self.address() != before {
            self.notify();
        }
    }

    /// Whether a back step is possible.
    #[must_use]
    pub fn can_go_back(&self) -> bool {
        self.core.can_go_back()
    }

    /// Whether a forward step is possible.
    #[must_use]
    pub fn can_go_forward(&self) -> bool {
        self.core.can_go_forward()
    }

    fn go_to(&mut self, path: &str, replace: bool) -> bool {
        let options = NavigateOptions {
            replace,
            ..NavigateOptions::default()
        };
        let effects = self.core.navigate(Location::new(path), &options);
        let committed = effects
            .iter()
            .any(|effect| matches!(effect, NavigationEffect::NotifyListeners));
        if committed {
            self.notify();
        }
        committed
    }

    fn notify(&self) {
        let address = self.address();
        for listener in &self.listeners {
            listener(&address);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use navi_router_core::{LoaderMode, RouteNode, RoutePattern};

    use super::*;

    fn node(id: &str, pattern: &str, parent: Option<&str>) -> RouteNode {
        RouteNode {
            id: id.to_string(),
            pattern: RoutePattern::parse(pattern),
            parent: parent.map(str::to_string),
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
        let mut root = node("root", "/", None);
        root.is_layout = true;
        let mut home = node("home", "/", Some("root"));
        home.is_index = true;
        RouteTree::from_nodes([
            root,
            home,
            node("user", "/users/$id", Some("root")),
            node("post", "/posts/$postId/comments/$commentId", Some("root")),
        ])
    }

    #[test]
    fn matches_static_and_dynamic_routes_with_params() {
        let engine = NaviEngine::new(tree(), "/");
        let home = engine.route_match("/").expect("home matches");
        assert_eq!(home.route_id, "home");
        assert!(home.params.is_empty());

        let user = engine.route_match("/users/42").expect("user matches");
        assert_eq!(user.route_id, "user");
        assert_eq!(user.params.get("id").map(String::as_str), Some("42"));

        let post = engine
            .route_match("/posts/7/comments/9")
            .expect("post matches");
        assert_eq!(post.params.get("postId").map(String::as_str), Some("7"));
        assert_eq!(post.params.get("commentId").map(String::as_str), Some("9"));

        assert!(engine.route_match("/missing").is_none());
    }

    #[test]
    fn match_ignores_query_and_hash() {
        let engine = NaviEngine::new(tree(), "/");
        let user = engine
            .route_match("/users/42?tab=posts#top")
            .expect("user matches");
        assert_eq!(user.route_id, "user");
        assert_eq!(user.params.get("id").map(String::as_str), Some("42"));
    }

    #[test]
    fn push_commits_and_keeps_history() {
        let mut engine = NaviEngine::new(tree(), "/");
        assert_eq!(engine.address(), "/");
        assert!(engine.push("/users/1"));
        assert_eq!(engine.address(), "/users/1");
        assert_eq!(
            engine.current_match().map(|m| m.route_id),
            Some("user".to_string())
        );
        assert!(engine.can_go_back());

        assert!(engine.push("/users/2"));
        assert_eq!(engine.address(), "/users/2");
        assert!(engine.back());
        assert_eq!(engine.address(), "/users/1");
        assert!(engine.forward());
        assert_eq!(engine.address(), "/users/2");
    }

    #[test]
    fn replace_overwrites_the_current_entry() {
        let mut engine = NaviEngine::new(tree(), "/");
        assert!(engine.replace("/users/1"));
        assert_eq!(engine.address(), "/users/1");
        assert!(!engine.can_go_back());
        assert!(!engine.back());
        assert_eq!(engine.address(), "/users/1");
    }

    #[test]
    fn unmatched_push_does_not_commit() {
        let mut engine = NaviEngine::new(tree(), "/");
        assert!(!engine.push("/missing"));
        assert_eq!(engine.address(), "/");
    }

    #[test]
    fn navigate_honours_the_replace_flag_and_keeps_search() {
        let mut engine = NaviEngine::new(tree(), "/");
        assert!(engine.navigate("/users/1?tab=posts", None));
        assert_eq!(engine.address(), "/users/1?tab=posts");
        assert!(engine.navigate("/users/2", Some(true)));
        assert_eq!(engine.address(), "/users/2");
        assert!(engine.can_go_back());
        assert!(engine.back());
        assert_eq!(engine.address(), "/");
    }

    #[test]
    fn listeners_hear_every_committed_move() {
        let mut engine = NaviEngine::new(tree(), "/");
        let heard = Arc::new(parking_lot::Mutex::new(Vec::<String>::new()));
        let sink = Arc::clone(&heard);
        engine.on_change(move |address| sink.lock().push(address.to_string()));
        assert!(engine.push("/users/1"));
        assert!(engine.replace("/users/2"));
        assert!(engine.back());
        assert!(!engine.push("/missing"));
        assert_eq!(
            *heard.lock(),
            vec![
                "/users/1".to_string(),
                "/users/2".to_string(),
                "/".to_string()
            ]
        );
    }

    #[test]
    fn app_urls_map_to_router_addresses() {
        for (url, path) in [
            (
                "http://127.0.0.1:4173/users/42?tab=posts#top",
                "/users/42?tab=posts#top",
            ),
            ("https://example.com", "/"),
            ("https://example.com/", "/"),
            ("https://example.com?q=1", "/?q=1"),
            ("myapp://person/42", "/person/42"),
            ("myapp:///person/42?q=1", "/person/42?q=1"),
            ("/already/a/path", "/already/a/path"),
            ("", "/"),
        ] {
            assert_eq!(path_of_url(url), path, "{url}");
        }
    }

    #[test]
    fn go_clamps_to_history_bounds() {
        let mut engine = NaviEngine::new(tree(), "/");
        assert!(engine.push("/users/1"));
        engine.go(-5);
        assert_eq!(engine.address(), "/");
        engine.go(5);
        assert_eq!(engine.address(), "/users/1");
    }
}
