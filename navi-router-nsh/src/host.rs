//! The NSH runtime seam: a concrete [`RouterHost`] (tasks on the engine
//! thread under the surface's `Owner`, refresh through an NSH `Signal`) and
//! an explicit [`NshRouter`] handle per surface.
//!
//! Nothing here reads a thread-local router: every component takes its
//! [`NshRouter`] explicitly, as NSH forbids process-wide singletons.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use navi_core::WindowKey;
use navi_router::{
    Location, NavigateOptions, Navigator, RouteTree, RouterHandle, RouterHost, RouterOptions,
};
use nsh_core::element::{AnyElement, Owner, Signal, SignalEquals, signal_with, spawn};

/// Builds the [`RouterHost`] for an NSH surface from its revision signal.
///
/// * `spawn` runs the future on the engine thread under the `Owner` current
///   when the host was made (the surface's component owner): the task ends
///   with that owner, so closing the surface cancels pending loaders.
/// * `refresh` bumps `revision`, which every router component subscribes to
///   (`Outlet`, `Link`, `ScrollRestoration`, ...).
///
/// Must be called on the engine thread with an entered NSH graph (inside a
/// component).
#[must_use]
pub fn nsh_host(revision: Signal<u64>) -> RouterHost {
    let owner = Owner::current();
    RouterHost {
        refresh: Rc::new(move || {
            if let Some(current) = revision.try_get() {
                let _ = revision.try_set(current.wrapping_add(1));
            }
        }),
        spawn: Rc::new(move |future| {
            owner.run(|| {
                drop(spawn(future));
            });
        }),
    }
}

/// What a route view receives when the outlet renders it.
#[derive(Clone)]
pub struct RouteCtx {
    /// Matched route id (the key the view was registered under).
    pub route_id: String,
    /// Current pathname.
    pub pathname: String,
    /// Params extracted by the matcher.
    pub params: HashMap<String, String>,
    /// The surface's router, for links and navigation from the view.
    pub router: NshRouter,
}

impl RouteCtx {
    /// A navigator over this surface's router.
    #[must_use]
    pub fn navigator(&self) -> Navigator {
        self.router.navigator()
    }

    /// The surface's router handle.
    #[must_use]
    pub fn handle(&self) -> RouterHandle {
        self.router.handle()
    }
}

/// A native route view: returns NSH elements for the current match.
pub type RouteView = Rc<dyn Fn(RouteCtx) -> AnyElement>;

/// Per-surface route view registry (route id -> native view).
///
/// Explicit instead of navi's global `REGISTRY`: two surfaces in one
/// process keep their own views.
#[derive(Clone, Default)]
pub struct RouteViews {
    views: Rc<RefCell<HashMap<String, RouteView>>>,
}

impl RouteViews {
    /// An empty registry.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers the native view rendered for `route_id`.
    pub fn register(
        &self,
        route_id: impl Into<String>,
        view: impl Fn(RouteCtx) -> AnyElement + 'static,
    ) {
        self.views
            .borrow_mut()
            .insert(route_id.into(), Rc::new(view));
    }

    /// The view for `route_id`, if one was registered.
    #[must_use]
    pub fn get(&self, route_id: &str) -> Option<RouteView> {
        self.views.borrow().get(route_id).cloned()
    }

    /// Whether a view is registered for `route_id`.
    #[must_use]
    pub fn contains(&self, route_id: &str) -> bool {
        self.views.borrow().contains_key(route_id)
    }
}

/// A router bound to one NSH surface: the shared [`RouterHandle`], the
/// revision signal its host bumps on refresh, and the surface's route views.
#[derive(Clone)]
pub struct NshRouter {
    handle: RouterHandle,
    revision: Signal<u64>,
    routes: RouteViews,
}

impl NshRouter {
    /// Creates the surface's router: revision signal, NSH host, handle over
    /// `route_tree` starting at `initial`.
    ///
    /// Must be called on the engine thread with an entered NSH graph.
    #[must_use]
    pub fn new(route_tree: RouteTree, initial: Location, options: RouterOptions) -> Self {
        let revision = signal_with(0u64, SignalEquals::Never);
        let host = nsh_host(revision);
        let handle = RouterHandle::new_with_options(
            initial,
            WindowKey(0),
            Arc::new(route_tree),
            options,
            host,
        );
        Self {
            handle,
            revision,
            routes: RouteViews::new(),
        }
    }

    /// Wraps an existing handle and revision signal (multi-surface hosts
    /// that already built the host themselves).
    #[must_use]
    pub fn from_parts(handle: RouterHandle, revision: Signal<u64>) -> Self {
        Self {
            handle,
            revision,
            routes: RouteViews::new(),
        }
    }

    /// The shared router handle.
    #[must_use]
    pub fn handle(&self) -> RouterHandle {
        self.handle.clone()
    }

    /// The revision signal (reading it subscribes the running binding).
    #[must_use]
    pub fn revision(&self) -> Signal<u64> {
        self.revision
    }

    /// The surface's route view registry.
    #[must_use]
    pub fn routes(&self) -> RouteViews {
        self.routes.clone()
    }

    /// Registers the native view rendered for `route_id`.
    pub fn register(
        &self,
        route_id: impl Into<String>,
        view: impl Fn(RouteCtx) -> AnyElement + 'static,
    ) {
        self.routes.register(route_id, view);
    }

    /// A navigator over this surface's handle.
    #[must_use]
    pub fn navigator(&self) -> Navigator {
        Navigator::from_handle(&self.handle)
    }

    /// The current location.
    #[must_use]
    pub fn location(&self) -> Location {
        self.handle.read().current_location()
    }

    /// Navigates to `to` (path, query and hash).
    pub fn push(&self, to: impl Into<String>) {
        self.navigator().push(to);
    }

    /// Replaces the current history entry with `to`.
    pub fn replace(&self, to: impl Into<String>) {
        self.navigator().replace(to);
    }

    /// Navigates to a full [`Location`] with explicit options.
    pub fn navigate(&self, location: Location, options: &NavigateOptions) {
        self.navigator().push_location_with(location, options);
    }

    /// Goes back one history entry (no-op at the start of history).
    pub fn back(&self) {
        self.navigator().back();
    }

    /// Goes forward one history entry (no-op at the end of history).
    pub fn forward(&self) {
        self.navigator().forward();
    }

    /// Whether the router history can go back.
    #[must_use]
    pub fn can_go_back(&self) -> bool {
        self.handle.read().can_go_back()
    }

    /// The matched route context, when the current location matched a node.
    #[must_use]
    pub fn route_ctx(&self) -> Option<RouteCtx> {
        let state = self.handle.read();
        let (params, node) = state.current_match.as_ref()?;
        Some(RouteCtx {
            route_id: node.id.clone(),
            pathname: state.current_location().pathname,
            params: params.clone(),
            router: self.clone(),
        })
    }
}

impl std::fmt::Debug for NshRouter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NshRouter").finish_non_exhaustive()
    }
}
