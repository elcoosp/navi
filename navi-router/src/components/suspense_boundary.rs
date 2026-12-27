//! Suspense boundary: fallback while a navigation loader is pending past
//! the router's `default_pending_ms`, held visible for at least
//! `default_pending_min_ms` after resolution (docs/feature-parity.md §1.6).

use crate::RouterHandle;
use quoin_ui::Node;

pub struct SuspenseBoundary {
    fallback: Box<dyn Fn() -> Node>,
}

impl SuspenseBoundary {
    #[must_use]
    pub fn new(fallback: impl Fn() -> Node + 'static) -> Self {
        Self {
            fallback: Box::new(fallback),
        }
    }

    /// Builds the boundary's node tree. The show/hide decision is the
    /// router's suspense gate (`RouterState::suspense_fallback_visible`):
    /// no flash for loaders that resolve within `pending_ms`, no flicker
    /// for fallbacks held past `pending_min_ms`.
    #[must_use]
    pub fn build(self) -> Node {
        let show_fallback = RouterHandle::try_current()
            .is_some_and(|handle| handle.read().suspense_fallback_visible());
        if show_fallback {
            (self.fallback)()
        } else {
            super::Outlet::new().build()
        }
    }
}
