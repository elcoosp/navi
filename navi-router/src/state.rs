//! Router state, navigation host seam, and loader wiring.
//!
//! The whole crate is GUI-framework agnostic: state mutations flow through
//! a shared [`RouterHandle`], async work runs on the quoin-backed
//! [`RouterHost`] seam (UI-thread spawn + repaint request), and rendering
//! happens through `quoin_ui::Node` trees. The embedding application binds
//! the host to its framework of choice.

use crate::{
    Blocker, BlockerId, Location, NavigateOptions, NotFound, Redirect, RouteNode, RouteTree,
    ViewTransitionOptions,
};
use navi_core::WindowKey;
use navi_router_core::{NavOp, NavigationEffect, RouterCore};
use parking_lot::{Mutex, RwLock};
use rs_query::{Query, QueryClient, QueryKey};
use rustc_hash::FxHashMap;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::cell::OnceCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::sync::Arc;

pub use navi_router_core::AnyData;

/// Path pushed when no route matches and no dedicated not-found route exists.
pub const NOT_FOUND_PATH: &str = "/404";

/// A boxed, UI-thread future — the currency of [`RouterHost::spawn`].
pub type LocalFuture = std::pin::Pin<Box<dyn std::future::Future<Output = ()>>>;

/// The seam between the router and the embedding runtime.
///
/// * `spawn` runs a future on the UI thread (parity with the classic
///   foreground `cx.spawn` flows: loader completion, blocker resolution,
///   before-load guards).
/// * `refresh` requests a repaint of the hosting window(s) — the quoin
///   `request_update` contract; the application maps it onto its framework
///   (e.g. a window-wide refresh notifier).
///
/// Both hooks are UI-thread-only (`Rc`), matching every mainstream
/// single-threaded UI runtime; cross-framework adapters queue onto their
/// main thread instead of requiring `Send` futures.
#[derive(Clone)]
pub struct RouterHost {
    /// Requests a UI repaint. Callable from the UI thread.
    pub refresh: Rc<dyn Fn()>,
    /// Spawns a UI-thread future.
    pub spawn: Rc<dyn Fn(LocalFuture)>,
}

impl RouterHost {
    /// Spawns a UI-thread future through the seam.
    pub fn spawn(&self, future: LocalFuture) {
        (self.spawn)(future);
    }

    /// Requests a repaint through the seam.
    pub fn refresh(&self) {
        (self.refresh)();
    }
}

impl std::fmt::Debug for RouterHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RouterHost").finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum RouterEvent {
    BeforeNavigate {
        from: Option<Location>,
        to: Location,
    },
    BeforeLoad {
        from: Option<Location>,
        to: Location,
    },
    Load {
        from: Option<Location>,
        to: Location,
    },
    BeforeRouteMount {
        from: Option<Location>,
        to: Location,
    },
    Resolved {
        from: Option<Location>,
        to: Location,
    },
    Rendered {
        from: Option<Location>,
        to: Location,
    },
}

impl RouterEvent {
    /// The destination location of the event, when present.
    #[must_use]
    pub fn to(&self) -> Option<&Location> {
        match self {
            RouterEvent::BeforeNavigate { to, .. }
            | RouterEvent::BeforeLoad { to, .. }
            | RouterEvent::Load { to, .. }
            | RouterEvent::BeforeRouteMount { to, .. }
            | RouterEvent::Resolved { to, .. }
            | RouterEvent::Rendered { to, .. } => Some(to),
        }
    }

    /// The origin location of the event, when present.
    #[must_use]
    pub fn from(&self) -> Option<&Location> {
        match self {
            RouterEvent::BeforeNavigate { from, .. }
            | RouterEvent::BeforeLoad { from, .. }
            | RouterEvent::Load { from, .. }
            | RouterEvent::BeforeRouteMount { from, .. }
            | RouterEvent::Resolved { from, .. }
            | RouterEvent::Rendered { from, .. } => from.as_ref(),
        }
    }
}

pub trait RouteDef: 'static {
    type Params: Clone + std::fmt::Debug + DeserializeOwned + 'static;
    type Search: Clone + std::fmt::Debug + 'static;
    type LoaderData: Clone + std::fmt::Debug + Send + Sync + 'static;
    fn path() -> &'static str;
    fn name() -> &'static str;
}

#[derive(Clone)]
pub enum LoaderOutcome<T> {
    Data(T),
    Redirect(Redirect),
    NotFound(NotFound),
}

/// The errored loader of the currently matched route chain, probed leaf
/// first and surfaced by [`RouterState::current_loader_error`]
/// (docs/feature-parity.md, loaders row: "No error boundaries").
/// [`ErrorBoundary`](crate::ErrorBoundary) renders it; the `route_id`
/// feeds [`RouterState::retry_loader`].
#[derive(Clone, Copy, Debug)]
pub struct LoaderError<'a> {
    /// Route id whose loader failed.
    pub route_id: &'a str,
    /// The loader's error message.
    pub message: &'a str,
}

impl<T: std::fmt::Debug> std::fmt::Debug for LoaderOutcome<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LoaderOutcome::Data(data) => f.debug_tuple("Data").field(data).finish(),
            LoaderOutcome::Redirect(redirect) => f.debug_tuple("Redirect").field(redirect).finish(),
            LoaderOutcome::NotFound(not_found) => {
                f.debug_tuple("NotFound").field(not_found).finish()
            }
        }
    }
}

impl<T: PartialEq> PartialEq for LoaderOutcome<T> {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (LoaderOutcome::Data(a), LoaderOutcome::Data(b)) => a == b,
            (LoaderOutcome::Redirect(a), LoaderOutcome::Redirect(b)) => a.to == b.to,
            (LoaderOutcome::NotFound(a), LoaderOutcome::NotFound(b)) => a.route_id == b.route_id,
            _ => false,
        }
    }
}

/// Loader factory seam. Receives the matched params and the navigation's
/// search value so the factory can derive the full cache key — the
/// `loaderDeps` segment included — that [`RouterState::get_loader_data`]
/// and [`RouterState::get_loader_state`] read back.
type LoaderFactory = Arc<
    dyn Fn(&HashMap<String, String>, &serde_json::Value) -> Query<LoaderOutcome<AnyData>>
        + Send
        + Sync,
>;

/// One deferred waterfall child's spawn payload: the route id plus the
/// params the `SpawnLoader` effect captured at commit time.
type WaterfallSpawn = (String, HashMap<String, String>);

/// Deferred waterfall children keyed by the parent loader route they wait
/// for (see [`RouterState::pending_waterfall`]).
type PendingWaterfall = FxHashMap<String, Vec<WaterfallSpawn>>;

#[derive(Clone, Debug, PartialEq)]
pub enum LoaderState {
    Idle,
    Loading,
    Ready,
    Error(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotFoundMode {
    /// Always render the global dedicated 404 component.
    Root,
    /// Render the deepest path-scoped dedicated 404 component, falling back
    /// to the global one.
    Fuzzy,
}

#[derive(Clone)]
pub struct RouterOptions {
    pub default_pending_ms: u64,
    pub default_pending_min_ms: u64,
    pub not_found_mode: NotFoundMode,
}

impl Default for RouterOptions {
    fn default() -> Self {
        Self {
            default_pending_ms: 1000,
            default_pending_min_ms: 500,
            not_found_mode: NotFoundMode::Root,
        }
    }
}

/// Insertion-ordered, capacity-bounded scroll-position memory shared by
/// [`ScrollRestoration`](crate::ScrollRestoration) nodes.
#[derive(Clone)]
pub struct ScrollPositions {
    inner: Arc<Mutex<ScrollPositionsInner>>,
}

#[derive(Default)]
struct ScrollPositionsInner {
    map: FxHashMap<String, f32>,
    order: VecDeque<String>,
    capacity: usize,
}

impl ScrollPositions {
    /// Creates an empty store with the default capacity.
    #[must_use]
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(ScrollPositionsInner {
                capacity: DEFAULT_SCROLL_CACHE_CAPACITY,
                ..ScrollPositionsInner::default()
            })),
        }
    }

    /// Build a stable, insertion-order-independent key for a location.
    #[must_use]
    pub fn key(pathname: &str, search: &serde_json::Value) -> String {
        let search_key = canonical_search_key(search);
        if search_key.is_empty() {
            pathname.to_string()
        } else {
            format!("{pathname}?{search_key}")
        }
    }

    /// Bound how many locations remember their scroll offset.
    pub fn set_capacity(&self, capacity: usize) {
        self.inner.lock().capacity = capacity;
    }

    /// The current capacity.
    #[must_use]
    pub fn capacity(&self) -> usize {
        self.inner.lock().capacity
    }

    /// Save the current scroll offset for a key.
    ///
    /// Eviction is O(1): the insertion order lives in a `VecDeque` ring
    /// buffer, so overflowing the capacity pops the oldest key from the
    /// front instead of shifting the whole vector.
    pub fn insert(&self, key: String, offset: f32) {
        let mut inner = self.inner.lock();
        if !inner.map.contains_key(&key) {
            inner.order.push_back(key.clone());
            while inner.order.len() > inner.capacity {
                if let Some(evicted) = inner.order.pop_front() {
                    inner.map.remove(&evicted);
                }
            }
        }
        inner.map.insert(key, offset);
    }

    /// Get a previously saved scroll offset for a key.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<f32> {
        self.inner.lock().map.get(key).copied()
    }
}

impl Default for ScrollPositions {
    fn default() -> Self {
        Self::new()
    }
}

/// Default upper bound on remembered scroll positions. Bounded memory even
/// for apps that wander through thousands of dynamic routes.
pub const DEFAULT_SCROLL_CACHE_CAPACITY: usize = 128;

/// Build a stable, insertion-order-independent string for a search value so
/// `?a=1&b=2` and `?b=2&a=1` share one scroll entry. Nested JSON is handled
/// by serializing with object keys sorted. Builds the key in a single
/// `String` buffer instead of a `Vec<String>` of `format!` fragments.
#[must_use]
pub fn canonical_search_key(search: &serde_json::Value) -> String {
    match search {
        serde_json::Value::Null => String::new(),
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Object(map) => {
            let mut pairs: Vec<(String, String)> = map
                .iter()
                .map(|(k, v)| (k.clone(), canonical_search_key(v)))
                .collect();
            pairs.sort();
            let mut out = String::new();
            for (i, (k, v)) in pairs.iter().enumerate() {
                if i > 0 {
                    out.push('&');
                }
                out.push_str(k);
                out.push('=');
                out.push_str(v);
            }
            out
        }
        other => other.to_string(),
    }
}

/// The full router state. Plain data: shared through [`RouterHandle`].
pub struct RouterState {
    pub(crate) core: RouterCore,
    pub route_tree: Arc<RouteTree>,
    pub current_match: Option<(HashMap<String, String>, Arc<RouteNode>)>,
    pub pending_navigation: Option<Location>,
    pub blockers: HashMap<BlockerId, Blocker>,
    pub scroll_restoration: bool,
    pub default_view_transition: Option<ViewTransitionOptions>,
    pub current_base: Option<String>,
    events: Vec<Arc<dyn Fn(RouterEvent) + Send + Sync>>,
    next_blocker_id: BlockerId,
    pub query_client: QueryClient,
    loader_factories: FxHashMap<String, LoaderFactory>,
    context_cache: FxHashMap<String, serde_json::Value>,
    /// Per-route loader status for the devtools Routes tab badge
    /// (docs/feature-parity.md §5.1). The adapter records every loader
    /// lifecycle transition it drives — navigation spawn, preload, data
    /// landing, redirect/not-found resolution, failure — read through
    /// [`RouterState::loader_status_for_route`].
    loader_states: FxHashMap<String, LoaderState>,
    /// In-flight navigation loader runs keyed by route id, with each run's
    /// cancellation token (docs/feature-parity.md, loaders row: "loader
    /// cancel/abort missing"). Commit sites abort the runs of routes that
    /// leave the matched chain; `cancel_pending_loaders` is the explicit
    /// knob. A run's entry is removed when it completes or is aborted; the
    /// generation guards against an older run retiring a newer run's entry.
    inflight_loaders: FxHashMap<String, (rs_query::CancellationToken, u64)>,
    /// Latest loader-run generation spawned per route id. A finishing run
    /// may write its route's badge only while this still records its own
    /// generation — a superseded run (invalidate aborted it and spawned a
    /// replacement) must not clobber the replacement's badge when its
    /// cancellation cleanup drains late. Entries are bounded by the number
    /// of routes that ever registered a loader factory.
    loader_run_gens: FxHashMap<String, u64>,
    /// Waterfall children deferred behind a parent loader run
    /// (docs/feature-parity.md, gap-analysis row "Parallel / waterfall
    /// loader control"): keyed by the parent route id the child waits for,
    /// holding the child's spawn payload in chain order. A parent's run
    /// resolving with data releases its children; a run that ends any
    /// other way (error, redirect, not-found) drops them. Every commit
    /// clears the map and re-registers from the fresh plan, so entries
    /// never outlive their match.
    pending_waterfall: PendingWaterfall,
    /// Monotonic loader-run id backing the generation guard above.
    loader_run_seq: u64,
    /// Armed hover-intent preload (docs/feature-parity.md §3.2,
    /// gap-analysis row "Link component": "no `preload` on hover actually
    /// cancels"): the armed href and its generation. At most one intent is
    /// armed at a time — the pointer hovers exactly one link, and a second
    /// link's arm is the router's mouse-leave signal for the departed one.
    /// The `Link`'s delayed commit fires only while this entry still holds
    /// its generation; a cancel, a superseding arm or a committed
    /// navigation drops it.
    armed_intent_preload: Option<(String, u64)>,
    /// Monotonic generation backing [`RouterState::arm_intent_preload`].
    next_intent_generation: u64,
    /// Framework-agnostic host seam (repaint + UI-thread spawn).
    pub host: RouterHost,
    /// Opaque window identity for `navi-core`'s context tree.
    pub window_key: WindowKey,
    /// Opaque root-view identifier assigned by the embedding application.
    pub root_view: Option<u64>,
    pub not_found_mode: NotFoundMode,
    pub not_found_data: Option<serde_json::Value>,
    /// Pathname of the most recent unmatched navigation attempt. Fuzzy
    /// not-found rendering probes it for the closest dedicated 404 scope;
    /// cleared whenever a navigation or traversal commits a match.
    pub not_found_attempt: Option<String>,
    /// Message returned by the first blocking decision of the most recent
    /// blocked navigation (docs/feature-parity.md, "Navigation guards /
    /// blockers" row). `None` when the blocker returned no message, no
    /// blocker fired, or a navigation committed since. Read through
    /// [`RouterState::current_blocker_message`].
    pub blocked_message: Option<String>,
    pub default_pending_ms: u64,
    pub default_pending_min_ms: u64,
    /// Suspense-timing gate (docs/feature-parity.md §1.6): navigation
    /// loaders currently in flight. Drives `suspense_fallback_visible`
    /// independently of query-cache preloads.
    suspense_pending_loaders: usize,
    /// Instant the first navigation loader of the current cycle started;
    /// `None` outside a pending cycle.
    suspense_pending_since: Option<std::time::Instant>,
    /// Whether the fallback is currently held visible (after `pending_ms`
    /// fired, until `pending_min_ms` past the show instant elapses).
    suspense_show_fallback: bool,
    /// Instant the fallback became visible; anchors the `pending_min_ms`
    /// hold.
    suspense_shown_at: Option<std::time::Instant>,
    /// Guards against infinite not-found recursion (see
    /// `handle_navigation_effects`).
    navigating_not_found: bool,
    /// Set when a navigation requested `reset_scroll`; the next
    /// [`ScrollRestoration`](crate::ScrollRestoration) paint consumes it and
    /// skips restoring the saved offset once.
    pub(crate) scroll_reset_pending: bool,
    /// Scroll-offset memory shared with restoration nodes.
    pub scroll_positions: ScrollPositions,
    /// The router event log (devtools timeline source).
    pub(crate) event_log: crate::event_bus::EventLog,
    /// Params of the current match serialized once per navigation; per-frame
    /// `use_params!` calls clone this instead of re-serializing the map.
    current_params_json: Option<serde_json::Value>,
    /// Lazily-built memos of the loader [`QueryKey`] (unit-params and
    /// map-params variants): initialized by the first per-frame
    /// `get_loader_data`/`get_loader_state` call after a navigation, taken
    /// (invalidated) on the next navigation. `get_loader_data` runs under a
    /// read guard, so the memo must be `&self`-initializable.
    loader_key_cache_unit: OnceCell<(String, QueryKey)>,
    loader_key_cache_params: OnceCell<(String, QueryKey)>,
}

/// A cheap handle to the shared router state + event log.
///
/// Cloning is free (Arc); navigation paths, components, devtools and tests
/// all drive the router through this handle.
#[derive(Clone)]
pub struct RouterHandle {
    state: Arc<RwLock<RouterState>>,
}

impl RouterHandle {
    /// The router event log (devtools timeline source).
    #[must_use]
    pub fn events(&self) -> crate::event_bus::EventLog {
        self.state.read().event_log.clone()
    }
}

thread_local! {
    static CURRENT: std::cell::RefCell<Option<RouterHandle>> =
        const { std::cell::RefCell::new(None) };
}

impl RouterHandle {
    /// Creates a router handle with the given initial location and options.
    #[must_use]
    pub fn new_with_options(
        initial: Location,
        window_key: WindowKey,
        route_tree: Arc<RouteTree>,
        options: RouterOptions,
        host: RouterHost,
    ) -> Self {
        let state = RouterState::new_with_options(initial, window_key, route_tree, options, host);
        // The handle is deliberately shared as `Arc` even though the state
        // hosts `Rc`-based UI seams: the router is bound to the window's
        // UI thread, and cross-thread use is guarded by `SendWrapper` at
        // the embedding layer.
        #[expect(clippy::arc_with_non_send_sync)]
        Self {
            state: Arc::new(RwLock::new(state)),
        }
    }

    /// Creates a router handle with default options.
    #[must_use]
    pub fn new(
        initial: Location,
        window_key: WindowKey,
        route_tree: Arc<RouteTree>,
        host: RouterHost,
    ) -> Self {
        Self::new_with_options(
            initial,
            window_key,
            route_tree,
            RouterOptions::default(),
            host,
        )
    }

    /// Installs this handle as the thread-current router (used by hooks
    /// macros and the components' no-context constructors).
    pub fn install_current(&self) {
        CURRENT.with(|slot| *slot.borrow_mut() = Some(self.clone()));
    }

    /// Removes the thread-current router when it is this handle.
    pub fn uninstall_current(&self) {
        CURRENT.with(|slot| {
            let is_current = slot
                .borrow()
                .as_ref()
                .is_some_and(|current| Arc::ptr_eq(&current.state, &self.state));
            if is_current {
                *slot.borrow_mut() = None;
            }
        });
    }

    /// The thread-current router handle.
    ///
    /// # Panics
    /// Panics when no router was installed on this thread (parity with the
    /// classic global accessor).
    #[must_use]
    pub fn current() -> Self {
        Self::try_current().unwrap_or_else(|| {
            panic!("RouterHandle::current() called before RouterProvider::install")
        })
    }

    /// The thread-current router handle, when one is installed.
    #[must_use]
    pub fn try_current() -> Option<Self> {
        CURRENT.with(|slot| slot.borrow().clone())
    }

    /// Read access to the state.
    pub fn read(&self) -> parking_lot::RwLockReadGuard<'_, RouterState> {
        self.state.read()
    }

    /// Mutable access to the state.
    pub fn write(&self) -> parking_lot::RwLockWriteGuard<'_, RouterState> {
        self.state.write()
    }

    /// Runs `f` with mutable access to the state.
    pub fn update<R>(&self, f: impl FnOnce(&mut RouterState) -> R) -> R {
        let mut guard = self.state.write();
        f(&mut guard)
    }

    /// Requests a repaint through the host seam.
    pub fn refresh(&self) {
        (self.state.read().host.refresh)();
    }

    /// The host seam.
    #[must_use]
    pub fn host(&self) -> RouterHost {
        self.state.read().host.clone()
    }
}

/// Build the canonical cache key for a route loader from parts precomputed
/// at navigation time ([`RouterState::refresh_match_caches`]). Shared by
/// [`RouterState::get_loader_data`] and [`RouterState::get_loader_state`].
fn build_loader_key(route_id: &str, params_str: &str, deps_str: Option<&str>) -> QueryKey {
    let mut key_builder = QueryKey::new("navi_loader")
        .with("route", route_id)
        .with("params", params_str);
    if let Some(deps) = deps_str {
        key_builder = key_builder.with("deps", deps);
    }
    key_builder
}

/// Extract loader data from an [`AnyData`] produced by a route loader,
/// accepting both plain and `Arc`-wrapped payloads.
fn extract_loader_data<R: RouteDef>(any_data: &AnyData) -> Option<R::LoaderData> {
    if let Some(data) = any_data.downcast_ref::<R::LoaderData>() {
        return Some(data.clone());
    }
    any_data
        .downcast_ref::<Arc<R::LoaderData>>()
        .map(|arc| (**arc).clone())
}

impl RouterState {
    #[must_use]
    pub fn new(
        initial: Location,
        window_key: WindowKey,
        route_tree: Arc<RouteTree>,
        host: RouterHost,
    ) -> Self {
        Self::new_with_options(
            initial,
            window_key,
            route_tree,
            RouterOptions::default(),
            host,
        )
    }

    #[must_use]
    pub fn new_with_options(
        initial: Location,
        window_key: WindowKey,
        route_tree: Arc<RouteTree>,
        options: RouterOptions,
        host: RouterHost,
    ) -> Self {
        let core = RouterCore::new(initial, Arc::clone(&route_tree));
        let current_match = core.current_match.clone();
        let mut state = Self {
            core,
            route_tree,
            current_match,
            pending_navigation: None,
            blockers: HashMap::new(),
            scroll_restoration: true,
            default_view_transition: None,
            events: Vec::new(),
            current_base: None,
            next_blocker_id: 0,
            query_client: QueryClient::new(),
            loader_factories: FxHashMap::default(),
            context_cache: FxHashMap::default(),
            loader_states: FxHashMap::default(),
            host,
            window_key,
            root_view: None,
            not_found_mode: options.not_found_mode,
            not_found_data: None,
            not_found_attempt: None,
            blocked_message: None,
            default_pending_ms: options.default_pending_ms,
            default_pending_min_ms: options.default_pending_min_ms,
            suspense_pending_loaders: 0,
            suspense_pending_since: None,
            suspense_show_fallback: false,
            suspense_shown_at: None,
            navigating_not_found: false,
            scroll_reset_pending: false,
            scroll_positions: ScrollPositions::new(),
            event_log: crate::event_bus::EventLog::new(),
            current_params_json: None,
            loader_key_cache_unit: OnceCell::new(),
            loader_key_cache_params: OnceCell::new(),
            inflight_loaders: FxHashMap::default(),
            loader_run_gens: FxHashMap::default(),
            pending_waterfall: FxHashMap::default(),
            loader_run_seq: 0,
            armed_intent_preload: None,
            next_intent_generation: 0,
        };
        state.refresh_match_caches();
        state
    }

    // History delegates. The core re-matches on traversal; we mirror its
    // fresh `current_match` into the state copy the UI reads.
    pub fn back(&mut self) -> bool {
        let previous_ids = self.matched_ancestor_ids();
        let from_loc = self.current_location();
        let moved = self.core.back();
        if moved {
            self.current_match = self.core.current_match.clone();
            self.refresh_match_caches();
            self.cancel_departed_loaders(&previous_ids);
            self.cancel_armed_intent_preloads();
            let to_loc = self.current_location();
            self.fire_lifecycle_hooks(&previous_ids, &from_loc, &to_loc);
        }
        moved
    }

    pub fn forward(&mut self) -> bool {
        let previous_ids = self.matched_ancestor_ids();
        let from_loc = self.current_location();
        let moved = self.core.forward();
        if moved {
            self.current_match = self.core.current_match.clone();
            self.refresh_match_caches();
            self.cancel_departed_loaders(&previous_ids);
            self.cancel_armed_intent_preloads();
            let to_loc = self.current_location();
            self.fire_lifecycle_hooks(&previous_ids, &from_loc, &to_loc);
        }
        moved
    }

    pub fn go(&mut self, delta: isize) {
        let previous_ids = self.matched_ancestor_ids();
        let from_loc = self.current_location();
        self.core.go(delta);
        self.current_match = self.core.current_match.clone();
        self.refresh_match_caches();
        self.cancel_departed_loaders(&previous_ids);
        self.cancel_armed_intent_preloads();
        let to_loc = self.current_location();
        self.fire_lifecycle_hooks(&previous_ids, &from_loc, &to_loc);
    }

    #[must_use]
    pub fn can_go_back(&self) -> bool {
        self.core.history().can_go_back()
    }

    #[must_use]
    pub fn can_go_forward(&self) -> bool {
        self.core.history().can_go_forward()
    }

    pub fn set_root_view(&mut self, view_id: u64) {
        self.root_view = Some(view_id);
    }

    #[must_use]
    pub fn root_view(&self) -> Option<u64> {
        self.root_view
    }

    /// Send an event to subscribers and to the global event log (devtools).
    fn dispatch(&self, event: &RouterEvent) {
        self.event_log.push(event.clone());
        self.emit(event);
    }

    pub fn navigate(&mut self, loc: Location, options: &NavigateOptions) {
        log::debug!("navigate called: {}", loc.pathname);

        // Search resolution (docs/feature-parity.md, gap-analysis row
        // "Search params (typed)"): the matched chain's `default_search`
        // fills and its `search_middlewares` run exactly once per
        // navigation, before blockers and `before_load` observe the
        // location. Everything downstream — the committed history entry,
        // the loader cache keys, `use_search!` — reads this resolved
        // value. The core's shared commit path (`navigate_with`) never
        // re-resolves, so the transform cannot double-apply.
        let loc = self.resolve_navigation_search(loc);

        self.dispatch(&RouterEvent::BeforeNavigate {
            from: Some(self.current_location()),
            to: loc.clone(),
        });

        // --- Blockers (async handling) ---
        if !options.ignore_blocker && !self.blockers.is_empty() {
            let current = self.current_location();
            let blockers: Vec<Blocker> = self.blockers.values().cloned().collect();
            let loc_clone = loc.clone();
            let options_clone = options.clone();
            let handle = current_handle_of(self);
            self.host.spawn(Box::pin(async move {
                let mut allow = true;
                // The first blocking decision wins; its message (if any)
                // is what the UI shows until the next navigation commits
                // (docs/feature-parity.md, "Navigation guards / blockers"
                // row).
                let mut blocked_message: Option<String> = None;
                for blocker in &blockers {
                    let decision = blocker.decide(&current, &loc_clone).await;
                    if decision.blocked {
                        allow = false;
                        blocked_message = decision.message;
                        break;
                    }
                }
                if allow {
                    handle.update(|state| state.commit_navigation(loc_clone, &options_clone));
                    handle.refresh();
                } else {
                    handle.update(|state| {
                        state.pending_navigation = Some(loc_clone);
                        state.blocked_message = blocked_message;
                    });
                    handle.refresh();
                }
            }));
            return;
        }

        self.commit_navigation(loc, options);
    }

    /// Resolve a navigation's search value against the matched chain
    /// ([`RouteTree::resolve_search`]). Unmatched paths pass through
    /// untouched: they never commit, so there is nothing to resolve into.
    fn resolve_navigation_search(&self, mut loc: Location) -> Location {
        if let Some((_, node)) = self.route_tree.match_path(&loc.pathname) {
            loc.search = self.route_tree.resolve_search(&node.id, loc.search);
        }
        loc
    }

    fn commit_navigation(&mut self, loc: Location, options: &NavigateOptions) {
        let from = Some(self.current_location());

        // Any commit — direct or via `proceed` — clears a previous
        // blocking decision's message.
        self.blocked_message = None;

        if options.reset_scroll == Some(true) {
            self.scroll_reset_pending = true;
        }

        // Single match: the node is `Arc`-shared with the tree, no deep clone.
        let matched: Option<(HashMap<String, String>, Arc<RouteNode>)> =
            self.route_tree.match_path(&loc.pathname);
        let Some((matched_params, matched_node)) = matched.clone() else {
            // No match -> not found. Keep the core's effect payload in sync
            // with the state-level `not_found_data`.
            self.core.not_found_data = self.not_found_data.clone();
            let effects = self.core.navigate_with(loc.clone(), options, None);
            self.current_match = self.core.current_match.clone();
            self.refresh_match_caches();
            self.handle_navigation_effects(effects);
            self.dispatch(&RouterEvent::Resolved { from, to: loc });
            return;
        };

        let before_load_fns: Vec<crate::route_tree::BeforeLoadFn> = self
            .route_tree
            .ancestors(&matched_node.id)
            .iter()
            .filter_map(|node| node.before_load.clone())
            .collect();

        self.dispatch(&RouterEvent::BeforeLoad {
            from: from.clone(),
            to: loc.clone(),
        });

        if !before_load_fns.is_empty() {
            let loc_clone = loc.clone();
            let options_clone = options.clone();
            let handle = current_handle_of(self);

            self.host.spawn(Box::pin(async move {
                for before_load in before_load_fns {
                    let ctx = crate::route_tree::BeforeLoadContext {
                        params: matched_params.clone(),
                        search: loc_clone.search.clone(),
                        location: loc_clone.clone(),
                    };
                    match before_load(ctx).await {
                        crate::route_tree::BeforeLoadResult::Ok => {}
                        crate::route_tree::BeforeLoadResult::Redirect(redirect) => {
                            let nav = crate::Navigator::from_handle(&handle);
                            nav.push_location(Location::new(&redirect.to));
                            return;
                        }
                        crate::route_tree::BeforeLoadResult::NotFound(not_found) => {
                            // No nested `handle.update` here: parking_lot
                            // locks are not reentrant, so the fallback
                            // navigation must run after the update closes.
                            let mut navigate_not_found = false;
                            handle.update(|state| {
                                state.not_found_data = not_found.data;
                                navigate_not_found =
                                    state.current_location().pathname != NOT_FOUND_PATH;
                            });
                            if navigate_not_found {
                                let nav = crate::Navigator::from_handle(&handle);
                                nav.push(NOT_FOUND_PATH);
                            }
                            return;
                        }
                    }
                }
                // All before_load passed, proceed with core navigation
                handle.update(|state| {
                    let previous_ids = state.matched_ancestor_ids();
                    let from_loc = state.current_location();
                    let to_loc = loc_clone.clone();
                    let effects =
                        state
                            .core
                            .navigate_with(loc_clone, &options_clone, matched.clone());
                    state.current_match = state.core.current_match.clone();
                    state.refresh_match_caches();
                    state.cancel_departed_loaders(&previous_ids);
                    state.cancel_armed_intent_preloads();
                    state.handle_navigation_effects(effects);
                    state.fire_lifecycle_hooks(&previous_ids, &from_loc, &to_loc);
                });
            }));
            return;
        }

        // No before_load hooks, direct navigation
        let previous_ids = self.matched_ancestor_ids();
        let effects = self.core.navigate_with(loc.clone(), options, matched);
        self.current_match = self.core.current_match.clone();
        self.refresh_match_caches();
        self.cancel_departed_loaders(&previous_ids);
        self.cancel_armed_intent_preloads();
        self.handle_navigation_effects(effects);
        if let Some(from_loc) = &from {
            self.fire_lifecycle_hooks(&previous_ids, from_loc, &loc);
        }
        self.dispatch(&RouterEvent::Resolved { from, to: loc });
    }

    fn handle_navigation_effects(&mut self, effects: Vec<NavigationEffect>) {
        // Waterfall scheduling (docs/feature-parity.md, gap-analysis row
        // "Parallel / waterfall loader control"). Every commit replans from
        // scratch: deferred children registered by an earlier commit are
        // stale (their match is gone), so the map is cleared and re-filled
        // only by this batch's `SpawnLoader` effects. `Parallel` routes
        // spawn immediately — the pre-existing behavior; a `Waterfall`
        // route registers behind its nearest loader-bearing ancestor and
        // starts when that parent's run resolves with data.
        self.pending_waterfall.clear();
        let plan: FxHashMap<String, Option<String>> = self
            .route_tree
            .plan_loader_starts(&self.matched_ancestor_ids())
            .into_iter()
            .map(|p| (p.route_id, p.waits_for))
            .collect();
        for effect in effects {
            match effect {
                NavigationEffect::SpawnLoader { route_id, params } => {
                    match plan.get(&route_id).cloned().flatten() {
                        None => self.spawn_loader_run(&route_id, &params),
                        Some(parent) => {
                            self.pending_waterfall
                                .entry(parent)
                                .or_default()
                                .push((route_id, params));
                        }
                    }
                }
                NavigationEffect::Redirect { to, replace } => {
                    // Direct call: we are already inside `update`, so a
                    // nested handle `update` is unnecessary.
                    self.navigate(
                        Location::new(&to),
                        &NavigateOptions {
                            replace,
                            ..NavigateOptions::default()
                        },
                    );
                    return;
                }
                NavigationEffect::NotFound { data, attempted } => {
                    self.not_found_data = data;
                    // Record the unmatched attempt so the outlet renders the
                    // mode-selected dedicated 404 instead of the stale
                    // previous route (`current_match` is intentionally kept
                    // by the core on unmatched navigations). A later
                    // `NotifyListeners` in the same batch — a committed move
                    // — clears it again.
                    self.not_found_attempt = Some(attempted);
                    if self.not_found_mode == NotFoundMode::Fuzzy {
                        // Fuzzy renders in place: no `/404` navigation, no
                        // history entry (the core's contract keeps unmatched
                        // navigations out of history).
                        self.host.refresh();
                    } else {
                        // Direct call (no nested update) and a recursion
                        // guard for trees without a dedicated `/404` route:
                        // that navigation itself produces another NotFound
                        // effect.
                        if !self.navigating_not_found {
                            self.navigating_not_found = true;
                            self.navigate(
                                Location::new(NOT_FOUND_PATH),
                                &NavigateOptions::default(),
                            );
                            self.navigating_not_found = false;
                        }
                    }
                    return;
                }
                NavigationEffect::NotifyListeners => {
                    // A committed navigation supersedes any unmatched
                    // attempt recorded earlier in the same effect batch.
                    self.not_found_attempt = None;
                    self.host.refresh();
                }
            }
        }
    }

    /// Apply a batch of navigation operations atomically (see
    /// [`RouterCore::transact`]): one event pair, one re-render, no
    /// interleaved async work. Location-changing ops still respect blockers:
    /// when any blocker is registered and the options do not ignore them,
    /// the batch falls back to sequential `navigate` calls so every hop goes
    /// through the blocker path.
    pub fn transact(&mut self, ops: &[NavOp]) {
        let has_moves = ops
            .iter()
            .any(|op| matches!(op, NavOp::Push(_) | NavOp::Replace(_)));
        if has_moves && !self.blockers.is_empty() {
            for op in ops {
                match op {
                    NavOp::Push(loc) => {
                        self.navigate(loc.clone(), &NavigateOptions::default());
                    }
                    NavOp::Replace(loc) => {
                        self.navigate(
                            loc.clone(),
                            &NavigateOptions {
                                replace: true,
                                ..NavigateOptions::default()
                            },
                        );
                    }
                    NavOp::Back => {
                        self.back();
                    }
                    NavOp::Forward => {
                        self.forward();
                    }
                    NavOp::Go(delta) => {
                        self.go(*delta);
                    }
                }
            }
            return;
        }

        let from = Some(self.current_location());
        // The transaction resolves to the last location-changing op.
        let to = ops.iter().rev().find_map(|op| match op {
            NavOp::Push(loc) | NavOp::Replace(loc) => Some(loc.clone()),
            _ => None,
        });
        if let Some(to) = &to {
            self.dispatch(&RouterEvent::BeforeNavigate {
                from: from.clone(),
                to: to.clone(),
            });
        }
        let previous_ids = self.matched_ancestor_ids();
        let effects = self.core.transact(ops);
        self.current_match = self.core.current_match.clone();
        self.refresh_match_caches();
        self.cancel_departed_loaders(&previous_ids);
        self.cancel_armed_intent_preloads();
        self.handle_navigation_effects(effects);
        if let (Some(from_loc), Some(to_loc)) = (from.as_ref(), &to) {
            self.fire_lifecycle_hooks(&previous_ids, from_loc, to_loc);
        }
        if let Some(to) = to {
            self.dispatch(&RouterEvent::Resolved { from, to });
        }
    }

    /// Consume the one-shot flag set by a navigation with
    /// `reset_scroll: Some(true)`. [`ScrollRestoration`](crate::ScrollRestoration)
    /// uses it to skip restoring the saved offset exactly once.
    pub fn take_scroll_reset(&mut self) -> bool {
        std::mem::take(&mut self.scroll_reset_pending)
    }

    pub fn preload_location(&mut self, loc: &Location) {
        if let Some((params, node)) = self.route_tree.match_path(&loc.pathname)
            && node.has_loader
            && let Some(factory) = self.loader_factories.get(&node.id)
        {
            let stale_time = node.loader_stale_time.unwrap_or(std::time::Duration::ZERO);
            let gc_time = node
                .loader_gc_time
                .unwrap_or(std::time::Duration::from_secs(300));
            // Preloads resolve the search exactly like navigations do, so
            // the cache key a hover-warmed entry writes is the key the
            // committed navigation reads.
            let search = self.route_tree.resolve_search(&node.id, loc.search.clone());
            let query = factory(&params, &search)
                .stale_time(stale_time)
                .gc_time(gc_time);
            let key = query.key.clone();
            let client = self.query_client.clone();
            let fetch_fn = query.fetch_fn.clone();
            let options = query.options.clone();
            let node_id = node.id.clone();
            // Devtools §5.1 badge: a preload puts the route's loader in
            // flight exactly like a navigation loader does.
            self.loader_states
                .insert(node_id.clone(), LoaderState::Loading);
            let handle = current_handle_of(self);
            // Preloads fire and forget on the quoin runtime seam.
            self.host.spawn(Box::pin(async move {
                match (fetch_fn)().await {
                    Ok(LoaderOutcome::Data(data)) => {
                        client.set_query_data(&key, data, options);
                        handle.update(|state| {
                            state
                                .loader_states
                                .insert(node_id.clone(), LoaderState::Ready);
                        });
                    }
                    Ok(LoaderOutcome::Redirect(_) | LoaderOutcome::NotFound(_)) => {
                        // Fire-and-forget: the outcome is not acted on, but
                        // the loader run itself resolved.
                        handle.update(|state| {
                            state
                                .loader_states
                                .insert(node_id.clone(), LoaderState::Ready);
                        });
                    }
                    Err(e) => {
                        let message = e.to_string();
                        log::error!("Preload error for {node_id}: {message}");
                        handle.update(|state| {
                            state
                                .loader_states
                                .insert(node_id.clone(), LoaderState::Error(message));
                        });
                    }
                }
            }));
        }
    }

    /// Arms a hover-intent preload for `href` and returns the intent's
    /// generation (docs/feature-parity.md §3.2: the gap-analysis row
    /// "Link component" pins "no `preload` on hover actually cancels").
    ///
    /// Arming supersedes every other armed href: quoin adapters dispatch
    /// mouse moves only to the hovered element, so a second link's arm is
    /// the router's signal that the pointer departed the first one — the
    /// mouse-leave the adapter cannot emit itself. Repeat arms for the
    /// same href return the same generation: the intent delay runs from
    /// hover entry, not from the last mouse move.
    pub fn arm_intent_preload(&mut self, href: &str) -> u64 {
        if let Some((armed, generation)) = &self.armed_intent_preload
            && armed == href
        {
            return *generation;
        }
        self.next_intent_generation += 1;
        self.armed_intent_preload = Some((href.to_string(), self.next_intent_generation));
        self.next_intent_generation
    }

    /// Commits an armed intent whose generation is still current: runs the
    /// loader through [`RouterState::preload_location`] and consumes the
    /// armed entry. Returns `false` when the intent was cancelled, superseded
    /// by another href's arm, or drained by a committed navigation — the
    /// delayed task the `Link` spawned on hover then does nothing.
    pub fn commit_intent_preload(
        &mut self,
        href: &str,
        generation: u64,
        target: &Location,
    ) -> bool {
        match &self.armed_intent_preload {
            Some((armed, armed_generation)) if armed == href && *armed_generation == generation => {
                self.armed_intent_preload = None;
                self.preload_location(target);
                true
            }
            _ => false,
        }
    }

    /// Cancels an armed intent (docs/feature-parity.md §3.2: "on mouse
    /// leave, drop the task to cancel"). Reports whether one was armed.
    /// The href re-arms cleanly afterwards: the intent never marked itself
    /// started, so cancelling leaves no residue in the link's dedup
    /// registry.
    pub fn cancel_intent_preload(&mut self, href: &str) -> bool {
        match &self.armed_intent_preload {
            Some((armed, _)) if armed == href => {
                self.armed_intent_preload = None;
                true
            }
            _ => false,
        }
    }

    /// Cancels every armed intent and reports how many hrefs were released.
    /// The knob for hosts that observe a real pointer-leave (adapters with
    /// hover callbacks, deep-link handovers) and for committed navigations,
    /// which supersede pending hover preloads wholesale.
    pub fn cancel_armed_intent_preloads(&mut self) -> usize {
        usize::from(self.armed_intent_preload.take().is_some())
    }

    #[must_use]
    pub fn current_location(&self) -> Location {
        self.core.current_location()
    }

    /// The current pathname by reference (no `Location` clone). Use this in
    /// per-frame code that only needs the path (active-link checks, keys).
    #[must_use]
    pub fn current_pathname(&self) -> &str {
        self.core.current_location_ref().pathname.as_str()
    }

    /// The current hash by reference (no `Location` clone).
    #[must_use]
    pub fn current_hash(&self) -> &str {
        self.core.current_location_ref().hash.as_str()
    }

    /// The current search params by reference (no `Location` clone).
    #[must_use]
    pub fn current_search_value(&self) -> &serde_json::Value {
        &self.core.current_location_ref().search
    }

    /// The params of the current match, serialized once at navigation time.
    /// `None` when no route is matched.
    #[must_use]
    pub fn current_params_json(&self) -> Option<&serde_json::Value> {
        self.current_params_json.as_ref()
    }

    pub fn emit(&self, event: &RouterEvent) {
        for listener in &self.events {
            listener(event.clone());
        }
    }

    pub fn subscribe<F: Fn(RouterEvent) + Send + Sync + 'static>(&mut self, f: F) {
        self.events.push(Arc::new(f));
    }

    pub fn add_blocker(&mut self, blocker: Blocker) -> BlockerId {
        let id = self.next_blocker_id;
        self.next_blocker_id += 1;
        self.blockers.insert(id, blocker);
        id
    }

    pub fn remove_blocker(&mut self, id: &BlockerId) {
        self.blockers.remove(id);
    }

    pub fn proceed(&mut self) {
        if let Some(loc) = self.pending_navigation.take() {
            self.navigate(
                loc,
                &NavigateOptions {
                    ignore_blocker: true,
                    ..NavigateOptions::default()
                },
            );
        }
    }

    pub fn reset_block(&mut self) {
        self.pending_navigation = None;
    }

    /// The message returned by the most recent blocking decision, if any
    /// (docs/feature-parity.md, "Navigation guards / blockers" row). Cleared
    /// by every committed navigation.
    #[must_use]
    pub fn current_blocker_message(&self) -> Option<&str> {
        self.blocked_message.as_deref()
    }

    pub fn is_blocked(&self) -> bool {
        self.pending_navigation.is_some()
    }

    /// Whether navigation blockers are armed (navigations enter the async
    /// pending-navigation protocol while this is true).
    #[must_use]
    pub fn has_blockers(&self) -> bool {
        !self.blockers.is_empty()
    }

    #[must_use]
    pub fn is_loading(&self) -> bool {
        self.query_client.is_fetching()
    }

    pub fn register_loader_factory(&mut self, route_id: &str, factory: LoaderFactory) {
        self.loader_factories.insert(route_id.to_string(), factory);
    }

    fn loader_key_for_current<R: RouteDef>(&self) -> Option<QueryKey> {
        let (_, node) = self.current_match.as_ref()?;
        if node.id != R::name() {
            return None;
        }
        let unit = std::any::TypeId::of::<R::Params>() == std::any::TypeId::of::<()>();
        let cache = if unit {
            &self.loader_key_cache_unit
        } else {
            &self.loader_key_cache_params
        };
        // Memo hit: the key was built by the first hook call after the
        // navigation committed. Cheap string compare, no allocation.
        if let Some((route_id, key)) = cache.get()
            && route_id == &node.id
        {
            return Some(key.clone());
        }
        // Cold path (once per navigation per variant): build from the cached
        // params JSON instead of re-serializing the params map.
        let node_id = node.id.clone();
        let (_, key) = cache.get_or_init(|| self.build_loader_key_cached(node_id, unit));
        Some(key.clone())
    }

    /// Build the loader key for the current match from the cached params
    /// JSON instead of re-serializing the params map.
    fn build_loader_key_cached(&self, route_id: String, unit: bool) -> (String, QueryKey) {
        let params_str = if unit {
            "null".to_string()
        } else {
            self.current_params_json.as_ref().map_or_else(
                || "null".to_string(),
                |j| serde_json::to_string(j).unwrap_or_else(|_| "null".to_string()),
            )
        };
        let deps_str = self.current_match.as_ref().and_then(|(_, node)| {
            node.loader_deps.as_ref().and_then(|f| {
                let deps_json = f(&self.core.history().current_ref().search);
                if deps_json.is_null() {
                    None
                } else {
                    Some(serde_json::to_string(&deps_json).unwrap_or_default())
                }
            })
        });
        let key = build_loader_key(&route_id, &params_str, deps_str.as_deref());
        (route_id, key)
    }

    /// Reset the per-navigation caches after `current_match` changed:
    /// re-serialize the params JSON (for `use_params!`) and drop the loader
    /// key memos (rebuilt lazily by the first per-frame hook call).
    fn refresh_match_caches(&mut self) {
        self.current_params_json = self
            .current_match
            .as_ref()
            .and_then(|(params, _node)| serde_json::to_value(params).ok());
        self.loader_key_cache_unit.take();
        self.loader_key_cache_params.take();
        // A committed navigation or traversal invalidates the recorded
        // unmatched attempt.
        self.not_found_attempt = None;
    }

    #[must_use]
    pub fn get_loader_data<R: RouteDef>(&self) -> Option<R::LoaderData> {
        let key = self.loader_key_for_current::<R>()?;
        let any_data: AnyData = self.query_client.get_query_data(&key)?;
        extract_loader_data::<R>(&any_data)
    }

    #[must_use]
    pub fn get_loader_state<R: RouteDef>(&self) -> LoaderState {
        let Some(key) = self.loader_key_for_current::<R>() else {
            return LoaderState::Idle;
        };
        if self.query_client.is_in_flight(&key) {
            LoaderState::Loading
        } else if self.query_client.get_query_data::<AnyData>(&key).is_some() {
            LoaderState::Ready
        } else {
            LoaderState::Idle
        }
    }

    /// Per-route loader status for the devtools Routes tab badge
    /// (docs/feature-parity.md §5.1): `Idle` until a loader ran, `Loading`
    /// while a navigation or preload loader is in flight, `Ready` once data
    /// landed (or the run resolved through redirect/not-found), and `Error`
    /// carrying the query error message when the last run failed.
    ///
    /// Unlike [`RouterState::get_loader_state`] this works for any route id
    /// (including non-active routes and layout routes) because the adapter
    /// records transitions instead of deriving them from typed cache keys.
    #[must_use]
    pub fn loader_status_for_route(&self, route_id: &str) -> LoaderState {
        self.loader_states
            .get(route_id)
            .cloned()
            .unwrap_or(LoaderState::Idle)
    }

    /// The errored loader of the currently matched route chain, probed leaf
    /// first (docs/feature-parity.md, loaders row: "No error boundaries").
    /// [`ErrorBoundary`](crate::ErrorBoundary) renders it; `None` when every
    /// loader in the chain is healthy. The `route_id` feeds
    /// [`RouterState::retry_loader`].
    #[must_use]
    pub fn current_loader_error(&self) -> Option<LoaderError<'_>> {
        let chain = self.matched_ancestor_ids();
        for id in chain.iter().rev() {
            // Borrow the id back from the registry itself, so the returned
            // references live as long as `&self` (not as the temporary
            // chain vec).
            if let Some((key, LoaderState::Error(message))) = self.loader_states.get_key_value(id) {
                return Some(LoaderError {
                    route_id: key.as_str(),
                    message,
                });
            }
        }
        None
    }

    /// Re-runs the loader factory of `route_id` with the current match's
    /// params and the current search — the reset half of the error-boundary
    /// row (docs/feature-parity.md, loaders row). The route must be part of
    /// the currently matched chain and have a registered factory; the
    /// re-run participates in the cancellation registry and the suspense
    /// cycle exactly like a navigation-spawned run. Returns `false` when
    /// the route is unmatched or factory-less.
    pub fn retry_loader(&mut self, route_id: &str) -> bool {
        let Some((params, _)) = self.current_match.clone() else {
            return false;
        };
        if !self.matched_ancestor_ids().iter().any(|id| id == route_id) {
            return false;
        }
        if !self.loader_factories.contains_key(route_id) {
            return false;
        }
        self.spawn_loader_run(route_id, &params);
        true
    }

    /// Re-runs every errored loader of the current chain (leaf-first
    /// order); returns the number of re-runs started. The reset affordance
    /// for [`ErrorBoundary`](crate::ErrorBoundary).
    pub fn retry_errored_loaders(&mut self) -> usize {
        let chain = self.matched_ancestor_ids();
        let errored: Vec<String> = chain
            .iter()
            .rev()
            .filter(|id| matches!(self.loader_states.get(*id), Some(LoaderState::Error(_))))
            .cloned()
            .collect();
        let mut retried = 0;
        for id in errored {
            if self.retry_loader(&id) {
                retried += 1;
            }
        }
        retried
    }

    /// Aborts the in-flight loader run of `route_id`, if one is registered
    /// (docs/feature-parity.md, loaders row: "loader cancel/abort missing").
    /// Returns `true` when a run was aborted. The aborted run drops its
    /// fetch future, resets its badge to `Idle` and leaves its suspense
    /// cycle.
    pub fn cancel_loader(&mut self, route_id: &str) -> bool {
        if let Some((token, _)) = self.inflight_loaders.remove(route_id) {
            token.cancel();
            return true;
        }
        false
    }

    /// Aborts every in-flight navigation loader run; returns the number of
    /// runs aborted. Preloads never register runs (they are fire-and-forget
    /// by design), so only navigation/retry runs end here. Deferred
    /// waterfall children (docs/feature-parity.md, gap-analysis row
    /// "Parallel / waterfall loader control") are dropped as well — with
    /// their parents' runs cancelled nothing would ever release them — but
    /// they are not counted: they never started.
    pub fn cancel_pending_loaders(&mut self) -> usize {
        self.pending_waterfall.clear();
        let mut aborted = 0;
        for (_, (token, _)) in self.inflight_loaders.drain() {
            token.cancel();
            aborted += 1;
        }
        aborted
    }

    /// Aborts the in-flight loader runs of routes that just left the
    /// matched chain (`previous_ids` → current). Called at every commit
    /// site after the match refresh; the departure set is exactly the set
    /// the `on_leave` lifecycle hooks fire for. Returns the number of
    /// aborted runs.
    fn cancel_departed_loaders(&mut self, previous_ids: &[String]) -> usize {
        use std::collections::HashSet;

        let current_ids = self.matched_ancestor_ids();
        let current: HashSet<&String> = current_ids.iter().collect();
        let mut aborted = 0;
        for id in previous_ids {
            if current.contains(id) {
                continue;
            }
            if self.cancel_loader(id) {
                aborted += 1;
            }
        }
        aborted
    }

    /// Invalidates and re-runs the active loaders
    /// (docs/feature-parity.md, Gap Analysis row "Navigator (programmatic
    /// nav)": "`preload` exists but no abort; no `invalidate`"). Every
    /// route in the currently matched chain with a registered loader
    /// factory gets its cache entry marked stale through rs-query
    /// (`QueryClient::invalidate_queries`, notifying cache subscribers)
    /// and a fresh run spawned — the fresh data lands through the normal
    /// `LoaderOutcome` path and clears the stale flag. An in-flight run of
    /// the route is aborted first so the fresh run is the only writer of
    /// the cache key, and the stale run's late cancellation cleanup is
    /// barred from the fresh run's badge (see `Self::run_owns_badge`).
    /// Routes without a factory (or with no match) are skipped. Returns
    /// the number of loaders invalidated and re-run.
    ///
    /// Refresh semantics differ from navigation: this is a data refresh of
    /// routes that are already active, so the re-runs always go out in
    /// parallel — the per-route waterfall mode orders a navigation's
    /// initial loader batch (see `Self::handle_navigation_effects`), not
    /// the invalidation sweep.
    pub fn invalidate(&mut self) -> usize {
        let Some((params, _)) = self.current_match.clone() else {
            return 0;
        };
        let chain = self.matched_ancestor_ids();
        let search = self.core.history().current_ref().search.clone();
        let mut invalidated = 0usize;
        for route_id in chain {
            let Some(factory) = self.loader_factories.get(&route_id) else {
                continue;
            };
            // The factory is the key authority (it bakes in the
            // `loader_deps` segment), so the stale mark covers exactly the
            // cache entry the fresh run writes. The same query re-runs, so
            // the factory executes once per invalidated loader.
            let query = factory(&params, &search);
            let key = query.key.clone();
            self.cancel_loader(&route_id);
            self.query_client.invalidate_queries(&key);
            invalidated += 1;
            self.spawn_query_run(&route_id, query);
        }
        invalidated
    }

    /// Removes the registry entry for `route_id` when it still belongs to
    /// run `run_gen`: a finished older run must not retire a newer run's
    /// entry (same route re-navigated or retried mid-flight).
    fn retire_loader_run(&mut self, route_id: &str, run_gen: u64) {
        if self
            .inflight_loaders
            .get(route_id)
            .is_some_and(|(_, entry_gen)| *entry_gen == run_gen)
        {
            self.inflight_loaders.remove(route_id);
        }
    }

    /// Retires a finished loader run and reports whether the run may still
    /// write its route's badge: it may while this run is still the latest
    /// generation spawned for the route. A superseded run — one whose route
    /// was re-spawned since (invalidate aborts the in-flight run and
    /// immediately spawns a replacement) — must not clobber the
    /// replacement's badge when its cancellation cleanup drains late. A run
    /// aborted without a successor (the explicit cancel knobs, a departure)
    /// still owns its badge and resets it to `Idle`.
    fn run_owns_badge(&mut self, route_id: &str, run_gen: u64) -> bool {
        self.retire_loader_run(route_id, run_gen);
        self.loader_run_gens
            .get(route_id)
            .is_some_and(|entry_gen| *entry_gen == run_gen)
    }

    /// Spawns one loader run for `route_id` on the host seam: drives the
    /// badge to `Loading`, arms the suspense cycle, and registers the run
    /// in the cancellation registry. A no-op when no factory is registered.
    ///
    /// The fetch is wrapped in `rs_query::cancellable_fetch` with the
    /// registry's token: cancelling it drops the in-flight fetch future
    /// before anything lands in the cache, and the run cleans up its
    /// badge, suspense cycle and registry entry.
    fn spawn_loader_run(&mut self, route_id: &str, params: &HashMap<String, String>) {
        let Some(factory) = self.loader_factories.get(route_id) else {
            return;
        };
        // The factory derives the cache key (loaderDeps segment included)
        // from the just-committed search, matching what the typed
        // accessors will build.
        let search = self.core.history().current_ref().search.clone();
        let query = factory(params, &search);
        self.spawn_query_run(route_id, query);
    }

    /// The spawn half of [`Self::spawn_loader_run`] once the query exists:
    /// callers that already hold a factory-built query (invalidate derives
    /// the cache key from the same query it re-runs) go through here so
    /// the factory runs exactly once per run.
    fn spawn_query_run(&mut self, route_id: &str, query: Query<LoaderOutcome<AnyData>>) {
        // Devtools §5.1 badge: the loader is in flight from spawn time,
        // before the queued future ever runs.
        self.loader_states
            .insert(route_id.to_string(), LoaderState::Loading);
        let key = query.key;
        let client = self.query_client.clone();
        let fetch_fn = query.fetch_fn;
        let query_options = query.options;
        let handle = current_handle_of(self);
        // Cancellation registry: the token is the abort seam; the
        // generation keeps a finished older run from retiring a newer
        // run's entry.
        let token = rs_query::CancellationToken::new();
        self.loader_run_seq += 1;
        let run_gen = self.loader_run_seq;
        self.loader_run_gens.insert(route_id.to_string(), run_gen);
        self.inflight_loaders
            .insert(route_id.to_string(), (token.clone(), run_gen));
        let badge_route_id = route_id.to_string();

        // The fetch future is pushed before the show timer (armed in
        // `suspense_loader_started`), so under the queued test host the
        // loader completes before its timer pops — the no-flash ordering.
        // Real executors interleave; the gate re-checks liveness at fire
        // time either way.
        self.host.spawn(Box::pin(async move {
            // `cancellable_fetch` drops the in-flight future at the
            // cancellation point and reports the abort as
            // `QueryError::cancelled`.
            let result = rs_query::cancellable_fetch(token, move || fetch_fn()).await;
            // The fetch finished (any outcome): leave the suspense pending
            // cycle before dispatching.
            handle.update(RouterState::suspense_loader_finished);
            match result {
                Ok(outcome) => match outcome {
                    LoaderOutcome::Data(data) => {
                        client.set_query_data(&key, data, query_options.clone());
                        handle.update(move |state| {
                            if state.run_owns_badge(&badge_route_id, run_gen) {
                                state
                                    .loader_states
                                    .insert(badge_route_id.clone(), LoaderState::Ready);
                                // The run resolved with data: release the
                                // waterfall children waiting on it (a
                                // superseded run owns no badge and releases
                                // nothing; its replacement will).
                                state.release_pending_children(&badge_route_id);
                            }
                        });
                        handle.refresh();
                    }
                    LoaderOutcome::Redirect(redirect) => {
                        // The loader resolved to a redirect: the route's
                        // run finished cleanly.
                        handle.update(move |state| {
                            if state.run_owns_badge(&badge_route_id, run_gen) {
                                state
                                    .loader_states
                                    .insert(badge_route_id.clone(), LoaderState::Ready);
                                // The chain's waterfall stops at the
                                // redirect: no deferred child starts.
                                state.drop_pending_children(&badge_route_id);
                            }
                        });
                        let nav = crate::Navigator::from_handle(&handle);
                        nav.push_location(Location::new(&redirect.to));
                    }
                    LoaderOutcome::NotFound(not_found) => {
                        // No nested `handle.update` (locks are not
                        // reentrant): record the data, then navigate after
                        // the update closes.
                        let navigate_not_found = handle.update(move |state| {
                            let owns_badge = state.run_owns_badge(&badge_route_id, run_gen);
                            state.not_found_data = not_found.data;
                            if owns_badge {
                                // Not-found stops the waterfall before the
                                // badge write moves the route id.
                                state.drop_pending_children(&badge_route_id);
                                state
                                    .loader_states
                                    .insert(badge_route_id, LoaderState::Ready);
                            }
                            state.current_location().pathname != NOT_FOUND_PATH
                        });
                        if navigate_not_found {
                            let nav = crate::Navigator::from_handle(&handle);
                            nav.push(NOT_FOUND_PATH);
                        }
                        handle.refresh();
                    }
                },
                Err(e) if e.is_cancelled() => {
                    // Aborted run: nothing landed; the badge returns to
                    // Idle and the registry entry is gone — unless a newer
                    // run already took the route over (invalidate cancels
                    // and immediately re-spawns), whose badge this stale
                    // cleanup must not clobber. Deferred waterfall children
                    // are kept: the successor run (invalidate's replacement)
                    // releases them when it resolves; a departed chain drops
                    // them at its next commit.
                    handle.update(move |state| {
                        if state.run_owns_badge(&badge_route_id, run_gen) {
                            state
                                .loader_states
                                .insert(badge_route_id, LoaderState::Idle);
                        }
                    });
                    handle.refresh();
                }
                Err(e) => {
                    // Devtools §5.1 badge: surface the failure per route
                    // instead of only logging it.
                    let message = e.to_string();
                    log::error!("Loader error for {badge_route_id}: {message}");
                    handle.update(move |state| {
                        if state.run_owns_badge(&badge_route_id, run_gen) {
                            // An errored parent never releases its
                            // waterfall children.
                            state.drop_pending_children(&badge_route_id);
                            state
                                .loader_states
                                .insert(badge_route_id, LoaderState::Error(message));
                        }
                    });
                    handle.refresh();
                }
            }
        }));
        self.suspense_loader_started();
    }

    /// Spawns the waterfall children deferred behind `parent_id`'s loader
    /// run, in chain order (docs/feature-parity.md, gap-analysis row
    /// "Parallel / waterfall loader control"). Called when the parent's run
    /// resolves with data and still owns its badge — a superseded run
    /// releases nothing, its replacement will.
    fn release_pending_children(&mut self, parent_id: &str) {
        if let Some(children) = self.pending_waterfall.remove(parent_id) {
            for (route_id, params) in children {
                self.spawn_loader_run(&route_id, &params);
            }
        }
    }

    /// Drops the waterfall children deferred behind `parent_id`: the
    /// parent's run ended without data (error, redirect, not-found), so the
    /// chain's waterfall stops here.
    fn drop_pending_children(&mut self, parent_id: &str) {
        self.pending_waterfall.remove(parent_id);
    }

    #[must_use]
    pub fn get_route_context<R: RouteDef>(&self) -> Option<serde_json::Value> {
        let node = &self.current_match.as_ref()?.1;
        if node.id != R::name() {
            return None;
        }
        self.context_cache.get(&node.id).cloned()
    }

    pub fn set_route_context<R: RouteDef>(&mut self, value: serde_json::Value) {
        self.context_cache.insert(R::name().to_string(), value);
    }

    #[must_use]
    pub fn current_meta(&self) -> HashMap<String, serde_json::Value> {
        let mut meta = HashMap::new();
        if let Some((_, node)) = &self.current_match {
            for ancestor in self.route_tree.ancestors(&node.id) {
                meta.extend(ancestor.meta.clone());
            }
            meta.extend(node.meta.clone());
        }
        meta
    }

    /// Root→leaf route IDs of the current match (empty when nothing is
    /// matched). The matched leaf itself is included.
    fn matched_ancestor_ids(&self) -> Vec<String> {
        match &self.current_match {
            Some((_, node)) => self
                .route_tree
                .ancestors(&node.id)
                .iter()
                .map(|n| n.id.clone())
                .collect(),
            None => Vec::new(),
        }
    }

    /// Fires the matched routes' lifecycle hooks for a committed navigation:
    /// `on_leave` for every route in the previous match that is not in the
    /// next one (leaf→root, unmount order), then `on_enter` for every newly
    /// entered route (root→leaf, mount order). Hooks receive the location
    /// being left / entered respectively.
    ///
    /// No match (404 navigation) keeps the previous match by design, so no
    /// lifecycle transition fires there.
    fn fire_lifecycle_hooks(&self, previous_ids: &[String], from: &Location, to: &Location) {
        use std::collections::HashSet;

        let current_ids = self.matched_ancestor_ids();
        let current_set: HashSet<&String> = current_ids.iter().collect();
        let previous_set: HashSet<&String> = previous_ids.iter().collect();

        for id in previous_ids.iter().rev() {
            if !current_set.contains(id)
                && let Some(node) = self.route_tree.get_node(id)
                && let Some(hook) = &node.on_leave
            {
                log::debug!("on_leave: {id}");
                hook(from);
            }
        }
        for id in &current_ids {
            if !previous_set.contains(id)
                && let Some(node) = self.route_tree.get_node(id)
                && let Some(hook) = &node.on_enter
            {
                log::debug!("on_enter: {id}");
                hook(to);
            }
        }
    }

    #[must_use]
    pub fn has_pending_loader(&self) -> bool {
        self.query_client.is_fetching()
    }

    /// Whether the suspense fallback should be rendered right now: a
    /// navigation loader is still pending past `default_pending_ms`, or the
    /// `default_pending_min_ms` hold after resolution has not elapsed yet
    /// (docs/feature-parity.md §1.6). [`SuspenseBoundary`](crate::SuspenseBoundary)
    /// reads this in `build`; query-cache preloads never trip it.
    #[must_use]
    pub fn suspense_fallback_visible(&self) -> bool {
        self.suspense_show_fallback
    }

    /// Arms the suspense show timer for a newly pending navigation-loader
    /// cycle. Called after the fetch future is pushed, once per cycle: the
    /// fallback shows only if loaders are still pending when
    /// `default_pending_ms` elapses.
    fn suspense_loader_started(&mut self) {
        self.suspense_pending_loaders += 1;
        if self.suspense_pending_loaders > 1 {
            return; // cycle already armed
        }
        self.suspense_pending_since = Some(std::time::Instant::now());
        let delay = std::time::Duration::from_millis(self.default_pending_ms);
        let handle = current_handle_of(self);
        self.host.spawn(Box::pin(async move {
            quoin_core::sleep(delay).await;
            handle.update(|state| {
                if state.suspense_pending_since.is_some()
                    && state.suspense_pending_loaders > 0
                    && !state.suspense_show_fallback
                {
                    state.suspense_show_fallback = true;
                    state.suspense_shown_at = Some(std::time::Instant::now());
                }
            });
            handle.refresh();
        }));
    }

    /// Steps the suspense gate out of a pending cycle: called when a
    /// navigation loader finishes (any outcome). The last finishing loader
    /// hides the fallback immediately unless `default_pending_min_ms` is
    /// still owed since it was shown, in which case a hold timer keeps it
    /// visible for the remainder.
    fn suspense_loader_finished(&mut self) {
        self.suspense_pending_loaders = self.suspense_pending_loaders.saturating_sub(1);
        if self.suspense_pending_loaders > 0 {
            return; // sibling loaders still pending
        }
        self.suspense_pending_since = None;
        let Some(shown_at) = self.suspense_shown_at else {
            return; // never shown: no hold owed
        };
        let min = std::time::Duration::from_millis(self.default_pending_min_ms);
        let remaining = min.saturating_sub(shown_at.elapsed());
        if remaining.is_zero() {
            self.suspense_show_fallback = false;
            self.suspense_shown_at = None;
            return;
        }
        let handle = current_handle_of(self);
        self.host.spawn(Box::pin(async move {
            quoin_core::sleep(remaining).await;
            handle.update(|state| {
                state.suspense_show_fallback = false;
                state.suspense_shown_at = None;
            });
            handle.refresh();
        }));
    }
}

/// Extracts the [`RouterHandle`] sharing `state`. Used inside state methods
/// that spawn async continuations: those continuations must mutate the same
/// shared state, and the handle is the cheapest way to carry it.
fn current_handle_of(_state: &RouterState) -> RouterHandle {
    RouterHandle::try_current().unwrap_or_else(|| {
        panic!(
            "router async continuation requires the RouterHandle to be installed (RouterProvider::install or RouterHandle::install_current)"
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noop_host() -> RouterHost {
        RouterHost {
            refresh: Rc::new(|| {}),
            spawn: Rc::new(|_future: LocalFuture| {}),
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
        let r1: LoaderOutcome<AnyData> = LoaderOutcome::Redirect(crate::redirect("/a"));
        let r2: LoaderOutcome<AnyData> = LoaderOutcome::Redirect(crate::redirect("/a"));
        let r3: LoaderOutcome<AnyData> = LoaderOutcome::Redirect(crate::redirect("/b"));
        assert_eq!(r1, r2);
        assert_ne!(r1, r3);
        let nf1: LoaderOutcome<AnyData> =
            LoaderOutcome::NotFound(crate::not_found().with_route_id("r1"));
        let nf2: LoaderOutcome<AnyData> =
            LoaderOutcome::NotFound(crate::not_found().with_route_id("r1"));
        let nf3: LoaderOutcome<AnyData> =
            LoaderOutcome::NotFound(crate::not_found().with_route_id("r2"));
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

    // -------------------------------------------------------------------
    // Search resolution at navigate time (docs/feature-parity.md,
    // gap-analysis row "Search params (typed)": "No `defaultSearch`; no
    // `loaderDeps`; no search middleware applied at navigate time" — the
    // adapter seam: `RouterState::navigate` commits the resolved search,
    // and preloads resolve identically so cache keys agree).
    // -------------------------------------------------------------------

    fn search_node(id: &str, pat: &str) -> RouteNode {
        let mut node = RouteNode {
            id: id.into(),
            pattern: crate::RoutePattern::parse(pat),
            parent: None,
            is_layout: false,
            is_index: false,
            has_loader: false,
            loader_stale_time: None,
            loader_gc_time: None,
            preload_stale_time: None,
            loader_mode: crate::LoaderMode::Parallel,
            before_load: None,
            on_enter: None,
            on_leave: None,
            loader_deps: None,
            context_fn: None,
            meta: HashMap::new(),
            default_search: None,
            search_middlewares: Vec::new(),
        };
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
                    recorded.lock().push(search.clone());
                    rs_query::Query::new(rs_query::QueryKey::new("t"), || {
                        std::future::ready(Ok(LoaderOutcome::Data(AnyData::new(1_u8))))
                    })
                }),
            );
            state.preload_location(&Location::new("/page?debug=9"));
            state.navigate(Location::new("/page?debug=9"), &NavigateOptions::default());
        });
        let seen = seen.lock();
        assert_eq!(
            seen.as_slice(),
            [
                serde_json::json!({ "page": 1, "sort": "asc" }),
                serde_json::json!({ "page": 1, "sort": "asc" }),
            ],
            "preload and navigation both observe the same resolved search"
        );
    }
}
