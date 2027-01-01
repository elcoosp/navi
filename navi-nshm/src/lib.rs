//! Native Shell (NSH) native module exposing navi's Rust router engine to
//! TSX.
//!
//! The router logic stays in Rust (`navi-router-core`): this crate wraps
//! [`NaviEngine`] into an NSH [`module`] registered under the
//! `#[native_module("navi-router")]` specifier. A TSX app imports `Navi`
//! from `"navi-router"` and gets route matching, `push`/`replace`/`back`,
//! the current location as a reactive accessor, and change subscriptions.
//! NSH generates the TypeScript declarations from these Rust signatures
//! into `.nsh/types/navi-router.d.ts`.
//!
//! ```
//! use navi_nshm::install;
//! use navi_router_core::{RouteTree, RoutePattern, RouteNode, LoaderMode};
//! use std::collections::HashMap;
//!
//! let tree = RouteTree::from_nodes([RouteNode {
//!     id: "home".into(),
//!     pattern: RoutePattern::parse("/"),
//!     parent: None,
//!     is_layout: false,
//!     is_index: true,
//!     has_loader: false,
//!     loader_stale_time: None,
//!     loader_gc_time: None,
//!     preload_stale_time: None,
//!     loader_mode: LoaderMode::Parallel,
//!     before_load: None,
//!     on_enter: None,
//!     on_leave: None,
//!     loader_deps: None,
//!     context_fn: None,
//!     meta: HashMap::new(),
//!     default_search: None,
//!     search_middlewares: Vec::new(),
//! }]);
//! assert_eq!(install(tree, "/"), "/");
//! ```

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use nsh_core::element::set_app_url_with;
use nsh_core::prelude::*;
use nsh_core::url_scheme::HistoryBehavior;
use parking_lot::Mutex;

mod engine;
mod manifest;

pub use engine::{NaviEngine, RouteMatch, address_of};
pub use manifest::{RouteEntry, RouteManifest, parse_manifest, tree_from_manifest};

use navi_router_core::RouteTree;

/// The error code a bad manifest or route table carries.
pub const ERR_MANIFEST: &str = "ERR_NAVI_MANIFEST";

static ENGINE: LazyLock<Mutex<NaviEngine>> =
    LazyLock::new(|| Mutex::new(NaviEngine::new(RouteTree::new(), "/")));

static SYNC_ADDRESS: AtomicBool = AtomicBool::new(false);

static NEXT_LISTENER: AtomicU64 = AtomicU64::new(0);

thread_local! {
    static LISTENERS: RefCell<HashMap<u64, Callback<String>>> = RefCell::new(HashMap::new());
}

/// The current location as TSX sees it. A dedicated type is not possible
/// here because the accessor must read a plain `string`.
fn location_signal() -> Option<Signal<String>> {
    try_global::<String>()
}

/// Pushes `address` to the reactive location signal, the NSH app URL (when
/// [`Navi::sync_address`] turned that on) and the TSX change listeners.
///
/// Without an entered reactive runtime (a module-level call, such as the
/// app's startup `configure`) the core's ambient state cannot be touched:
/// there is no signal to update, no URL to set and no TSX listener yet, so
/// there is nothing to publish.
fn publish(address: &str) {
    let Some(signal) = location_signal() else {
        return;
    };
    if signal.get_untracked() != address {
        let _ = signal.try_set(address.to_string());
    }
    if SYNC_ADDRESS.load(Ordering::Relaxed) {
        let _ = set_app_url_with(address, HistoryBehavior::Replace);
    }
    LISTENERS.with(|listeners| {
        for listener in listeners.borrow().values() {
            listener.post(address.to_string());
        }
    });
}

fn with_engine<R>(f: impl FnOnce(&mut NaviEngine) -> R) -> R {
    f(&mut ENGINE.lock())
}

fn commit(f: impl FnOnce(&mut NaviEngine) -> bool) -> bool {
    let (changed, address) = {
        let mut engine = ENGINE.lock();
        let changed = f(&mut engine);
        (changed, engine.address())
    };
    if changed {
        publish(&address);
    }
    changed
}

/// Installs `tree` as the router's route table, starting at `initial`.
///
/// For a Rust host that builds its [`RouteTree`] directly. TSX apps use
/// [`Navi::configure`] (a JSON manifest) instead. Returns the initial
/// address.
pub fn install(tree: RouteTree, initial: &str) -> String {
    SYNC_ADDRESS.store(false, Ordering::Relaxed);
    let address = {
        let mut engine = ENGINE.lock();
        *engine = NaviEngine::new(tree, initial);
        engine.address()
    };
    publish(&address);
    address
}

/// A matched route: its id and dynamic params.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct MatchedRoute {
    /// The matched route's id.
    pub route_id: String,
    /// The dynamic params, keyed by name.
    pub params: BTreeMap<String, String>,
}

impl From<RouteMatch> for MatchedRoute {
    fn from(matched: RouteMatch) -> Self {
        Self {
            route_id: matched.route_id,
            params: matched.params,
        }
    }
}

/// The app's router: navi's Rust route matching and history, exposed to
/// TSX.
#[module]
pub struct Navi;

/// Installs the route table from a JSON manifest, starting at `initial`
/// (the manifest's `initial`, else `"/"`).
fn configure_manifest(manifest: &str, initial: Option<String>) -> Result<(), JsError> {
    let (tree, manifest_initial) = parse_manifest(manifest)
        .map_err(|message| JsError::Error(message).with_code(ERR_MANIFEST))?;
    let initial = initial
        .or(manifest_initial)
        .unwrap_or_else(|| "/".to_string());
    let _ = install(tree, &initial);
    Ok(())
}

#[module]
impl Navi {
    /// Installs the route table from a JSON manifest, starting at
    /// `initial` (the manifest's `initial`, else `"/"`).
    ///
    /// The manifest is `{ "initial"?: string, "routes": [{ "id", "path",
    /// "parent"?, "layout"?, "index"?, "hasLoader"? }] }`. Throws an error
    /// with code `ERR_NAVI_MANIFEST` when the manifest or the tree is
    /// invalid.
    ///
    /// # Errors
    ///
    /// Fails when the manifest is invalid or the route tree fails
    /// validation; the error carries code `ERR_NAVI_MANIFEST`.
    #[expect(
        clippy::needless_pass_by_value,
        reason = "the NSH module boundary takes owned JS strings"
    )]
    pub fn configure(
        manifest: String,
        initial: Option<String>,
        _cx: &mut ModuleCx,
    ) -> Result<(), JsError> {
        configure_manifest(&manifest, initial)
    }

    /// Matches `path` against the route table without navigating; returns
    /// `{ routeId, params }`, or `null` when no route matches.
    #[must_use]
    #[expect(
        clippy::needless_pass_by_value,
        reason = "the NSH module boundary takes owned JS strings"
    )]
    pub fn match_path(path: String) -> Option<MatchedRoute> {
        with_engine(|engine| engine.route_match(&path)).map(MatchedRoute::from)
    }

    /// The current location (`pathname`, query and hash), for example
    /// `"/users/42?tab=posts"`.
    #[must_use]
    pub fn current() -> String {
        with_engine(|engine| engine.address())
    }

    /// The current location as a reactive accessor: reading it in JSX
    /// updates when the location changes.
    pub fn location(_cx: &mut ModuleCx) -> Signal<String> {
        let signal = global::<String>();
        let current = with_engine(|engine| engine.address());
        if signal.get_untracked() != current {
            let _ = signal.try_set(current);
        }
        signal
    }

    /// Calls `listener` with the new location after every committed
    /// navigation or history move. Returns a function that stops it.
    pub fn on_change(#[args(location)] listener: Callback<String>) -> Stop {
        let id = NEXT_LISTENER.fetch_add(1, Ordering::Relaxed);
        LISTENERS.with(|listeners| listeners.borrow_mut().insert(id, listener));
        Stop::new(move || {
            LISTENERS.with(|listeners| {
                listeners.borrow_mut().remove(&id);
            });
        })
    }

    /// Navigates to `path`, pushing a history entry (or replacing the
    /// current one when `replace` is true). Resolves with whether a route
    /// matched and the move was committed.
    #[must_use]
    #[expect(
        clippy::needless_pass_by_value,
        reason = "the NSH module boundary takes owned JS strings"
    )]
    pub fn navigate(path: String, replace: Option<bool>, _cx: &mut ModuleCx) -> bool {
        commit(|engine| engine.navigate(&path, replace))
    }

    /// Pushes a new history entry for `path`. Resolves with whether a
    /// route matched and the move was committed.
    #[must_use]
    #[expect(
        clippy::needless_pass_by_value,
        reason = "the NSH module boundary takes owned JS strings"
    )]
    pub fn push(path: String, _cx: &mut ModuleCx) -> bool {
        commit(|engine| engine.push(&path))
    }

    /// Replaces the current history entry with `path`. Resolves with
    /// whether a route matched and the move was committed.
    #[must_use]
    #[expect(
        clippy::needless_pass_by_value,
        reason = "the NSH module boundary takes owned JS strings"
    )]
    pub fn replace(path: String, _cx: &mut ModuleCx) -> bool {
        commit(|engine| engine.replace(&path))
    }

    /// Steps back one history entry. Resolves with whether the history
    /// moved.
    #[must_use]
    pub fn back(_cx: &mut ModuleCx) -> bool {
        commit(NaviEngine::back)
    }

    /// Steps forward one history entry. Resolves with whether the history
    /// moved.
    #[must_use]
    pub fn forward(_cx: &mut ModuleCx) -> bool {
        commit(NaviEngine::forward)
    }

    /// Moves `delta` entries in the history (clamped to the valid range).
    pub fn go(delta: i32, _cx: &mut ModuleCx) {
        let _ = commit(|engine| {
            let before = engine.address();
            engine.go(delta as isize);
            engine.address() != before
        });
    }

    /// Whether a back step is possible.
    #[must_use]
    pub fn can_go_back() -> bool {
        with_engine(|engine| engine.can_go_back())
    }

    /// Whether a forward step is possible.
    #[must_use]
    pub fn can_go_forward() -> bool {
        with_engine(|engine| engine.can_go_forward())
    }

    /// Turns publication of the current location as the app's URL
    /// (`UrlScheme`'s `setUrl`, off by default) on or off; resolves with
    /// the new state. Deep-link intake (`UrlScheme.on("open", ...)`) stays
    /// in TSX.
    #[must_use]
    pub fn sync_address(enabled: Option<bool>, _cx: &mut ModuleCx) -> bool {
        let enabled = enabled.unwrap_or(true);
        SYNC_ADDRESS.store(enabled, Ordering::Relaxed);
        if enabled {
            let address = with_engine(|engine| engine.address());
            let _ = set_app_url_with(&address, HistoryBehavior::Replace);
        }
        enabled
    }
}

/// The native module set: what TSX imports from `"navi-router"`.
#[native_module("navi-router")]
fn native(registry: &mut Registry) {
    registry.module::<Navi>();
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

    fn push(path: &str) -> bool {
        commit(|engine| engine.push(path))
    }

    fn replace(path: &str) -> bool {
        commit(|engine| engine.replace(path))
    }

    #[test]
    fn module_api_drives_the_rust_engine() {
        configure_manifest(MANIFEST, None).expect("configures");
        assert_eq!(Navi::current(), "/");

        let matched = Navi::match_path("/users/42".to_string()).expect("matches");
        assert_eq!(matched.route_id, "user");
        assert_eq!(matched.params.get("id").map(String::as_str), Some("42"));
        assert!(Navi::match_path("/nope".to_string()).is_none());

        assert!(push("/users/1"));
        assert_eq!(Navi::current(), "/users/1");
        assert!(Navi::can_go_back());
        assert!(commit(NaviEngine::back));
        assert_eq!(Navi::current(), "/");
        assert!(commit(NaviEngine::forward));
        assert_eq!(Navi::current(), "/users/1");
        assert!(replace("/users/2"));
        assert_eq!(Navi::current(), "/users/2");
        assert!(commit(|engine| engine.navigate("/users/3", Some(true))));
        assert_eq!(Navi::current(), "/users/3");
        assert!(!push("/nope"));
        assert_eq!(Navi::current(), "/users/3");
        assert!(Navi::can_go_back());
        assert!(commit(NaviEngine::back));
        assert_eq!(Navi::current(), "/");
        assert!(!Navi::can_go_back());
    }

    #[test]
    fn bad_manifest_throws_a_coded_error() {
        let error = configure_manifest("{}", None).expect_err("empty manifest fails");
        assert!(matches!(error, JsError::Fields(_)));
    }
}
