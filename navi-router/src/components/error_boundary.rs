//! Error boundary: renders loader failures for the matched route chain
//! (docs/feature-parity.md, loaders row: "No error boundaries").

use crate::{LoaderError, RouterHandle};
use quoin_ui::Node;

/// Renders the error slot while any loader of the currently matched route
/// chain is failed; renders the child otherwise. The pair with
/// [`RouterState::retry_errored_loaders`](crate::RouterState::retry_errored_loaders)
/// gives the boundary its reset path: the error slot re-arms the loader and
/// the next build renders the child again.
pub struct ErrorBoundary {
    child: Box<dyn Fn() -> Node>,
    error: Box<dyn Fn(&LoaderError<'_>) -> Node>,
}

impl ErrorBoundary {
    /// Creates a boundary around `child`, switching to `error` — receiving
    /// the failed chain loader's id and message — while the chain has a
    /// failed loader.
    #[must_use]
    pub fn new(
        child: impl Fn() -> Node + 'static,
        error: impl Fn(&LoaderError<'_>) -> Node + 'static,
    ) -> Self {
        Self {
            child: Box::new(child),
            error: Box::new(error),
        }
    }

    /// Builds the boundary's node tree. Without a router installed the
    /// boundary is inert and renders the child.
    #[must_use]
    pub fn build(self) -> Node {
        let Some(handle) = RouterHandle::try_current() else {
            log::debug!("ErrorBoundary without a router: rendering the child");
            return (self.child)();
        };
        let state = handle.read();
        if let Some(err) = state.current_loader_error() {
            let rendered = (self.error)(&err);
            drop(state);
            return rendered;
        }
        drop(state);
        (self.child)()
    }
}

impl std::fmt::Debug for ErrorBoundary {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ErrorBoundary").finish_non_exhaustive()
    }
}
