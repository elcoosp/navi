use crate::location::Location;
use futures::future::BoxFuture;
use std::sync::Arc;

pub type BlockerId = usize;

/// The outcome of a blocker predicate: allow, or block with an optional
/// human-readable message (docs/feature-parity.md, gap-analysis row
/// "Navigation guards / blockers": "Blocker cannot return a custom
/// message"). The adapter surfaces the message of the first blocking
/// decision until the next navigation commits.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BlockerDecision {
    /// Whether the navigation is blocked.
    pub blocked: bool,
    /// Custom message returned by the blocker ("Unsaved changes", …);
    /// `None` for plain bool-style blockers.
    pub message: Option<String>,
}

impl BlockerDecision {
    /// A decision that allows the navigation.
    #[must_use]
    pub fn allow() -> Self {
        Self {
            blocked: false,
            message: None,
        }
    }

    /// A decision that blocks the navigation, without a message.
    #[must_use]
    pub fn block() -> Self {
        Self {
            blocked: true,
            message: None,
        }
    }

    /// Attaches a custom message to the decision (returned by the
    /// blocking predicate, shown by devtools and confirm-style demos).
    #[must_use]
    pub fn with_message(mut self, message: impl Into<String>) -> Self {
        self.message = Some(message.into());
        self
    }
}

/// Async predicate deciding whether a navigation should be blocked.
pub type ShouldBlockFn =
    Arc<dyn Fn(&Location, &Location) -> BoxFuture<'static, BlockerDecision> + Send + Sync>;

#[derive(Clone)]
pub struct Blocker {
    pub should_block_fn: ShouldBlockFn,
    pub enable_before_unload: bool,
}

impl Blocker {
    #[must_use]
    pub fn new<F, Fut>(f: F) -> Self
    where
        F: Fn(&Location, &Location) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = bool> + Send + 'static,
    {
        Self {
            should_block_fn: Arc::new(move |a, b| {
                // Call the predicate synchronously and own its future, so
                // the boxed block stays `'static` while we post-process
                // the bool into a full decision.
                let fut = f(a, b);
                Box::pin(async move {
                    let blocked = fut.await;
                    if blocked {
                        BlockerDecision::block()
                    } else {
                        BlockerDecision::allow()
                    }
                })
            }),
            enable_before_unload: false,
        }
    }

    /// A blocker whose predicate returns a full [`BlockerDecision`], so it
    /// can carry a custom message (docs/feature-parity.md, "Navigation
    /// guards / blockers" row). Bool-style authors keep using [`Blocker::new`]
    /// / [`Blocker::new_sync`].
    pub fn new_decision<F, Fut>(f: F) -> Self
    where
        F: Fn(&Location, &Location) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = BlockerDecision> + Send + 'static,
    {
        Self {
            should_block_fn: Arc::new(move |a, b| Box::pin(f(a, b))),
            enable_before_unload: false,
        }
    }

    #[must_use]
    pub fn new_sync<F>(f: F) -> Self
    where
        F: Fn(&Location, &Location) -> bool + Send + Sync + 'static,
    {
        Self::new(move |a, b| {
            let r = f(a, b);
            async move { r }
        })
    }
    /// The full blocking decision for a navigation.
    pub fn decide(&self, a: &Location, b: &Location) -> BoxFuture<'static, BlockerDecision> {
        (self.should_block_fn)(a, b)
    }
    /// The bool view of the decision (allow = not blocked).
    pub fn should_allow(&self, a: &Location, b: &Location) -> BoxFuture<'static, bool> {
        let fut = self.decide(a, b);
        Box::pin(async move { !fut.await.blocked })
    }
    #[must_use]
    pub fn with_before_unload(mut self) -> Self {
        self.enable_before_unload = true;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::location::Location;
    use futures::executor::block_on;

    #[test]
    fn test_sync_blocker_allows() {
        let blocker = Blocker::new_sync(|_, _| false);
        let from = Location::new("/from");
        let to = Location::new("/to");
        let allow = block_on(blocker.should_allow(&from, &to));
        assert!(allow);
    }

    #[test]
    fn test_sync_blocker_blocks() {
        let blocker = Blocker::new_sync(|_, _| true);
        let from = Location::new("/from");
        let to = Location::new("/to");
        let allow = block_on(blocker.should_allow(&from, &to));
        assert!(!allow);
    }

    #[test]
    fn test_async_blocker() {
        let blocker = Blocker::new(|_, _| async move { true });
        let from = Location::new("/from");
        let to = Location::new("/to");
        let allow = block_on(blocker.should_allow(&from, &to));
        assert!(!allow);
    }

    /// Decision-carrying blockers return the message they were given
    /// (docs/feature-parity.md, "Navigation guards / blockers" row).
    #[test]
    fn test_decision_blocker_carries_message() {
        let blocker = Blocker::new_decision(|_, _| async move {
            BlockerDecision::block().with_message("Unsaved changes")
        });
        let from = Location::new("/from");
        let to = Location::new("/to");
        let decision = block_on(blocker.decide(&from, &to));
        assert!(decision.blocked);
        assert_eq!(decision.message.as_deref(), Some("Unsaved changes"));
        // The bool view agrees with the decision.
        assert!(!block_on(blocker.should_allow(&from, &to)));
    }

    #[test]
    fn test_decision_allow_and_block_defaults() {
        assert!(!BlockerDecision::allow().blocked);
        assert!(BlockerDecision::block().blocked);
        assert_eq!(BlockerDecision::block().message, None);
        assert_eq!(
            BlockerDecision::block().with_message("m").message,
            Some("m".to_string())
        );
        // Bool-style blockers surface no message.
        let blocker = Blocker::new_sync(|_, _| true);
        let decision = block_on(blocker.decide(&Location::new("/a"), &Location::new("/b")));
        assert!(decision.blocked);
        assert_eq!(decision.message, None);
    }

    #[test]
    fn test_with_before_unload() {
        let blocker = Blocker::new_sync(|_, _| false).with_before_unload();
        assert!(blocker.enable_before_unload);
        // The predicate still decides: the before-unload flag only opts
        // the host into beforeunload plumbing, it does not block.
        let from = Location::new("/from");
        let to = Location::new("/to");
        let allow = block_on(blocker.should_allow(&from, &to));
        assert!(allow);
    }
}
