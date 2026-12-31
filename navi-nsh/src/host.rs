//! The NSH runtime seam: a concrete [`RouterHost`] (tasks on the engine
//! thread under the surface's `Owner`, refresh through a quoin `NshSignal`)
//! and an explicit [`NshRouter`] handle per surface.
//!
//! Rendering is not done here: the generic `navi-router` quoin `Node`
//! components are reused unchanged and materialized by the quoin NSH
//! renderer (`quoin-ui-nsh`).

use std::rc::Rc;

use navi_core::WindowKey;
use navi_router::{
    Location, NavigateOptions, Navigator, RouteTree, RouterHandle, RouterHost, RouterOptions,
    RouterProvider,
};
use nsh_core::element::{Owner, SignalEquals, on_back_press, set_app_url_with, signal_with, spawn};
use nsh_core::url_scheme::HistoryBehavior;
use quoin_nsh::NshSignal;
use quoin_ui::Node;

/// Builds the [`RouterHost`] for an NSH surface from its revision signal.
///
/// * `spawn` runs the future on the engine thread under the `Owner` current
///   when the host was made (the surface's component owner): the task ends
///   with that owner, so closing the surface cancels pending loaders.
/// * `refresh` bumps `revision`, which the app's render binding subscribes to.
///
/// Must be called on the engine thread with an entered NSH graph (inside a
/// component).
#[must_use]
pub fn nsh_host(revision: NshSignal<u64>) -> RouterHost {
    let owner = Owner::current();
    let raw = revision.as_nsh();
    RouterHost {
        // NSH runs effects synchronously on a signal write, and the app's
        // render reads the router state: bumping the revision from inside a
        // router mutation (an async task's navigation, a commit) would
        // re-enter the handle while its write lock is held. Defer the bump
        // to an engine task so it runs once the mutation has released it.
        refresh: Rc::new(move || {
            owner.run(|| {
                drop(spawn(async move {
                    if let Some(current) = raw.try_get() {
                        let _ = raw.try_set(current.wrapping_add(1));
                    }
                }));
            });
        }),
        spawn: Rc::new(move |future| {
            owner.run(|| {
                drop(spawn(future));
            });
        }),
    }
}

/// The relative address of `location` (`pathname?query#hash`), the form
/// published to NSH through `set_app_url_with`.
#[must_use]
pub fn address_of(location: &Location) -> String {
    const BASE: &str = "http://navi.local";
    let full = location.to_url(BASE);
    let rest = full.strip_prefix(BASE).unwrap_or(&full);
    if rest.is_empty() {
        "/".to_string()
    } else {
        rest.to_string()
    }
}

/// Intercepts the OS back request (Android back, Escape on desktop, iOS
/// back swipe) for `router`.
///
/// The navi history is the source of truth: a back request pops navi's
/// history while it can go back, and only falls through to NSH's native
/// screen pop when it cannot — so the back never doubles the pop.
pub fn intercept_os_back(router: &NshRouter) {
    let back = router.clone();
    on_back_press(move || {
        if back.can_go_back() {
            back.back();
            true
        } else {
            false
        }
    });
}

/// A router bound to one NSH surface: the shared [`RouterHandle`] and the
/// revision signal its host bumps on refresh.
#[derive(Clone)]
pub struct NshRouter {
    handle: RouterHandle,
    revision: NshSignal<u64>,
}

impl NshRouter {
    /// Creates the surface's router: revision signal, NSH host, handle over
    /// `route_tree` starting at `initial`.
    ///
    /// The handle is also installed as the thread-current router so the
    /// generic `navi-router` `Node` components (`Outlet`, `Link`, ...) work
    /// unchanged. The explicit handle remains the surface's identity for the
    /// host, OS back, deep links and address publication.
    ///
    /// Must be called on the engine thread with an entered NSH graph.
    #[must_use]
    pub fn new(route_tree: RouteTree, initial: Location, options: RouterOptions) -> Self {
        let revision = NshSignal::from_nsh(signal_with(0u64, SignalEquals::Never));
        let host = nsh_host(revision);
        let handle = RouterHandle::new_with_options(
            initial,
            WindowKey(0),
            std::sync::Arc::new(route_tree),
            options,
            host,
        );
        handle.install_current();
        Self { handle, revision }
    }

    /// Wraps an existing handle and revision signal (multi-surface hosts
    /// that already built the host themselves).
    #[must_use]
    pub fn from_parts(handle: RouterHandle, revision: NshSignal<u64>) -> Self {
        handle.install_current();
        Self { handle, revision }
    }

    /// The shared router handle.
    #[must_use]
    pub fn handle(&self) -> RouterHandle {
        self.handle.clone()
    }

    /// The revision signal (reading it from an NSH binding subscribes the
    /// running computation; the host bumps it on every router refresh).
    #[must_use]
    pub fn revision(&self) -> NshSignal<u64> {
        self.revision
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

    /// Publishes the current location to NSH as the app's address
    /// (`set_app_url_with`).
    ///
    /// # Errors
    /// Returns NSH's validation error when the address is refused.
    pub fn publish_address(&self) -> Result<(), String> {
        set_app_url_with(address_of(&self.location()), HistoryBehavior::Replace)
    }

    /// Builds the surface's `quoin_ui::Node` root: the generic
    /// [`RouterProvider`] around `children`, ready for the quoin NSH
    /// renderer (`quoin-ui-nsh`). Publishes the current address.
    #[must_use]
    pub fn provider_node(&self, children: impl Fn() -> Node + 'static) -> Node {
        self.handle.install_current();
        if let Err(error) = self.publish_address() {
            log::debug!("navi-nsh: address publication skipped: {error}");
        }
        RouterProvider::from_handle(&self.handle)
            .child(children)
            .build()
    }

    /// Navigates to `to` (path, query and hash).
    pub fn push(&self, to: impl Into<String>) {
        self.navigator().push(to);
        self.publish_address_quietly();
    }

    /// Replaces the current history entry with `to`.
    pub fn replace(&self, to: impl Into<String>) {
        self.navigator().replace(to);
        self.publish_address_quietly();
    }

    /// Navigates to a full [`Location`] with explicit options.
    pub fn navigate(&self, location: Location, options: &NavigateOptions) {
        self.navigator().push_location_with(location, options);
        self.publish_address_quietly();
    }

    /// Goes back one history entry (no-op at the start of history).
    pub fn back(&self) {
        self.navigator().back();
        self.publish_address_quietly();
    }

    /// Goes forward one history entry (no-op at the end of history).
    pub fn forward(&self) {
        self.navigator().forward();
        self.publish_address_quietly();
    }

    /// Whether the router history can go back.
    #[must_use]
    pub fn can_go_back(&self) -> bool {
        self.handle.read().can_go_back()
    }

    /// Intercepts the OS back request for this surface.
    pub fn intercept_os_back(&self) {
        intercept_os_back(self);
    }

    fn publish_address_quietly(&self) {
        if let Err(error) = self.publish_address() {
            log::debug!("navi-nsh: address publication skipped: {error}");
        }
    }
}

impl std::fmt::Debug for NshRouter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NshRouter").finish_non_exhaustive()
    }
}
