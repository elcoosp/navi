//! Deep-link intake for an NSH surface (feature = `nexum`).
//!
//! Consumes `navi-router`'s existing `deep_link` integration (feature
//! `nexum`) with an explicit handle: no thread-local router and no
//! `nexum-nsh` dependency — the OS registration stays with NSH/nexum; a
//! surface pushes URLs it received (or its launch arguments) and polls them
//! into its own router.

use std::sync::Arc;

use navi_router::RouterHandle;
use navi_router::deep_link::{Config, DeepLinkRecord, DeepLinks};
use parking_lot::Mutex;

/// A deep-link integration owned by one surface.
#[derive(Clone)]
pub struct SurfaceDeepLinks {
    inner: Arc<Mutex<DeepLinks>>,
}

impl SurfaceDeepLinks {
    /// Creates an integration with a validated nexum config.
    ///
    /// # Errors
    /// Returns the nexum validation error rendered as text.
    pub fn new(config: Config) -> Result<Self, String> {
        DeepLinks::new(config)
            .map(|links| Self {
                inner: Arc::new(Mutex::new(links)),
            })
            .map_err(|error| error.to_string())
    }

    /// The underlying `navi-router` integration.
    #[must_use]
    pub fn inner(&self) -> Arc<Mutex<DeepLinks>> {
        Arc::clone(&self.inner)
    }

    /// Pushes a received URL (`myapp://orders/42`) into the hub.
    pub fn push_url(&self, url: impl Into<String>) {
        self.inner.lock().hub().push_url(url);
    }

    /// Pushes the launch-argument URLs the config recognizes (cold start).
    pub fn push_launch_urls<I, S>(&self, args: I)
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        self.inner.lock().push_launch_urls(args);
    }

    /// Drains the hub and bridged handles into `router`, returning the
    /// records produced by this pass.
    pub fn poll(&self, router: &RouterHandle) -> Vec<DeepLinkRecord> {
        self.inner.lock().poll_with(router)
    }
}

impl std::fmt::Debug for SurfaceDeepLinks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SurfaceDeepLinks").finish_non_exhaustive()
    }
}
