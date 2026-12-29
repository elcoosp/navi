use crate::location::Location;
use history_navigation::History as BrowserHistory;

/// Browser-style history stack.
///
/// The stack is owned exclusively by [`crate::RouterCore`] (every mutation
/// goes through `&mut self`), so the old `Arc<Mutex<...>>` wrapper was pure
/// overhead: locking and refcount traffic on a single-owner structure.
pub struct History {
    inner: BrowserHistory<Location>,
    listeners: Vec<LocationListener>,
}

impl History {
    #[must_use]
    pub fn new(initial: Location) -> Self {
        // Backend selection happens inside `history-navigation`: the no-op
        // `InMemory` stack on native hosts, the real `window.history`
        // `Browser` backend on wasm32 with the `wasm` feature (see
        // docs/BRAINSTORM.md §6.13). The wasm branch additionally syncs the
        // browser URL from the location on every push/replace.
        #[cfg(all(feature = "wasm", target_arch = "wasm32"))]
        let inner =
            BrowserHistory::with_backend(Box::new(history_navigation::Browser::with_url_mapper(
                initial,
                Some(Box::new(location_history_url)),
            )));
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32")))]
        let inner = BrowserHistory::new(initial);
        Self {
            inner,
            listeners: Vec::new(),
        }
    }

    /// Installs an explicit backend (the injection seam mirroring
    /// [`history_navigation::History::with_backend`]): hosts that own their
    /// out-of-band move source — tests, embedded shells — provide their own
    /// storage, and `poll_external_moves` re-syncs the listeners exactly
    /// like the wasm `popstate` path.
    #[must_use]
    pub fn with_backend(
        backend: Box<dyn history_navigation::HistoryBackend<Location> + Send + Sync>,
    ) -> Self {
        Self {
            inner: BrowserHistory::with_backend(backend),
            listeners: Vec::new(),
        }
    }

    pub fn push(&mut self, loc: Location) {
        // Notify first so the entry can be moved into the store unchanged.
        self.notify_listeners(&loc);
        self.inner.push(loc);
    }

    pub fn replace(&mut self, loc: Location) {
        self.notify_listeners(&loc);
        self.inner.replace(loc);
    }

    pub fn back(&mut self) -> bool {
        if self.inner.back() {
            self.notify_current();
            true
        } else {
            false
        }
    }

    pub fn forward(&mut self) -> bool {
        if self.inner.forward() {
            self.notify_current();
            true
        } else {
            false
        }
    }

    pub fn go(&mut self, delta: isize) {
        self.inner.go(delta);
        self.notify_current();
    }

    #[must_use]
    pub fn current(&self) -> Location {
        self.inner.current().clone()
    }

    /// The current location by reference — avoids the full `Location` clone
    /// in read-only paths (adapters, matching, active-state checks).
    #[must_use]
    pub fn current_ref(&self) -> &Location {
        self.inner.current()
    }

    pub fn listen<F: Fn(&Location) + Send + Sync + 'static>(&mut self, f: F) {
        self.listeners.push(Box::new(f));
    }

    #[must_use]
    pub fn can_go_back(&self) -> bool {
        self.inner.can_go_back()
    }

    #[must_use]
    pub fn can_go_forward(&self) -> bool {
        self.inner.can_go_forward()
    }

    /// Number of entries currently stored.
    #[must_use]
    pub fn len(&self) -> usize {
        self.inner.len()
    }

    /// Whether the history has no entries (never the case after `new`).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }

    fn notify_listeners(&self, loc: &Location) {
        for l in &self.listeners {
            l(loc);
        }
    }

    fn notify_current(&self) {
        // Borrowed read of the current entry: no `Location` clone.
        let loc = self.inner.current();
        self.notify_listeners(loc);
    }

    /// Applies any out-of-band browser moves the backend queued since the
    /// last call (wasm `popstate` re-syncs after a user back-swipe or
    /// traversal the router did not initiate) and notifies the registered
    /// listeners so hosts can re-render.
    ///
    /// Browser events arrive asynchronously; mutating calls reconcile
    /// automatically, and hosts with a render loop poll this explicitly at
    /// frame boundaries. Always `false` on native (the no-op backend never
    /// moves out-of-band).
    pub fn poll_external_moves(&mut self) -> bool {
        let moved = self.inner.poll_external_moves();
        if moved {
            self.notify_current();
        }
        moved
    }
}

/// Builds the browser URL for a location — the `pushState` / `replaceState`
/// payload: `pathname?search#hash` with form-encoded query pairs.
#[cfg(all(feature = "wasm", target_arch = "wasm32"))]
fn location_history_url(loc: &Location) -> String {
    let mut url = loc.pathname.clone();
    if let serde_json::Value::Object(map) = &loc.search
        && !map.is_empty()
    {
        let mut serializer = url::form_urlencoded::Serializer::new(String::new());
        for (key, value) in map {
            crate::location::append_search_value(&mut serializer, key, value);
        }
        url.push('?');
        url.push_str(&serializer.finish());
    }
    if !loc.hash.is_empty() {
        // The hash field may or may not carry its leading `#`.
        let fragment = loc.hash.strip_prefix('#').unwrap_or(&loc.hash);
        url.push('#');
        url.push_str(fragment);
    }
    url
}

type LocationListener = Box<dyn Fn(&Location) + Send + Sync>;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::location::Location;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn test_push_and_current() {
        let mut history = History::new(Location::new("/"));
        history.push(Location::new("/about"));
        assert_eq!(history.current().pathname, "/about");
        assert_eq!(history.len(), 2);
        assert!(!history.is_empty());
    }

    #[test]
    fn test_back_and_forward() {
        let mut history = History::new(Location::new("/"));
        history.push(Location::new("/about"));
        assert!(history.back());
        assert_eq!(history.current().pathname, "/");
        assert!(history.forward());
        assert_eq!(history.current().pathname, "/about");
    }

    #[test]
    fn test_back_at_start_is_noop() {
        let mut history = History::new(Location::new("/"));
        assert!(!history.back());
        assert!(!history.forward());
    }

    #[test]
    fn test_can_go_back_and_forward() {
        let mut history = History::new(Location::new("/"));
        assert!(!history.can_go_back());
        history.push(Location::new("/about"));
        assert!(history.can_go_back());
        assert!(!history.can_go_forward());
        history.back();
        assert!(history.can_go_forward());
    }

    #[test]
    fn test_replace() {
        let mut history = History::new(Location::new("/"));
        history.replace(Location::new("/about"));
        assert_eq!(history.current().pathname, "/about");
        assert!(!history.can_go_back());
        assert_eq!(history.len(), 1);
    }

    #[test]
    fn test_go() {
        let mut history = History::new(Location::new("/"));
        history.push(Location::new("/a"));
        history.push(Location::new("/b"));
        history.go(-2);
        assert_eq!(history.current().pathname, "/");
        history.go(10);
        assert_eq!(history.current().pathname, "/b");
        history.go(-10);
        assert_eq!(history.current().pathname, "/");
    }

    #[test]
    fn test_push_truncates_forward_entries() {
        let mut history = History::new(Location::new("/"));
        history.push(Location::new("/a"));
        history.push(Location::new("/b"));
        history.back();
        history.push(Location::new("/c"));
        assert!(!history.can_go_forward());
        assert_eq!(history.current().pathname, "/c");
        assert_eq!(history.len(), 3);
    }

    #[test]
    fn test_listeners_notified_on_push_replace_and_traversal() {
        let mut history = History::new(Location::new("/"));
        let calls = Arc::new(AtomicUsize::new(0));
        let calls_clone = Arc::clone(&calls);
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen_clone = Arc::clone(&seen);
        history.listen(move |loc: &Location| {
            calls_clone.fetch_add(1, Ordering::SeqCst);
            seen_clone.lock().expect("seen").push(loc.pathname.clone());
        });
        history.push(Location::new("/a"));
        history.replace(Location::new("/b"));
        history.back();
        history.forward();
        history.go(-1);
        assert_eq!(calls.load(Ordering::SeqCst), 5);
        assert_eq!(
            *seen.lock().expect("seen"),
            vec!["/a", "/b", "/", "/b", "/"]
        );
    }

    #[test]
    fn test_history_is_send_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<History>();
    }

    #[test]
    fn test_current_ref_matches_current() {
        let mut history = History::new(Location::new("/a?b=1"));
        assert_eq!(history.current_ref().pathname, "/a");
        assert_eq!(history.current_ref().search["b"], serde_json::json!(1));
        history.push(Location::new("/c#frag"));
        assert_eq!(history.current_ref().pathname, "/c");
        assert_eq!(history.current_ref().hash, "frag");
        assert_eq!(history.current(), history.current_ref().clone());
    }

    #[test]
    fn test_poll_external_moves_is_noop_on_native() {
        // The no-op backend never moves out-of-band: polling is always
        // false and the current location is untouched.
        let mut history = History::new(Location::new("/"));
        history.push(Location::new("/a"));
        assert!(!history.poll_external_moves());
        assert_eq!(history.current_ref().pathname, "/a");
    }

    /// A backend that reports one out-of-band move on its first poll — the
    /// headless stand-in for the wasm `popstate` re-sync.
    struct ExternalMover {
        pending: bool,
        entry: Option<Location>,
    }

    impl ExternalMover {
        fn new(entry: Location) -> Self {
            Self {
                pending: true,
                entry: Some(entry),
            }
        }
    }

    impl history_navigation::HistoryBackend<Location> for ExternalMover {
        fn push(&mut self, entry: Location) {
            self.entry = Some(entry);
        }
        fn replace(&mut self, entry: Location) {
            self.entry = Some(entry);
        }
        fn back(&mut self) -> bool {
            false
        }
        fn forward(&mut self) -> bool {
            false
        }
        fn go(&mut self, _delta: isize) {}
        fn current(&self) -> &Location {
            self.entry.as_ref().expect("seeded entry")
        }
        fn can_go_back(&self) -> bool {
            false
        }
        fn can_go_forward(&self) -> bool {
            false
        }
        fn len(&self) -> usize {
            1
        }
        fn is_empty(&self) -> bool {
            false
        }
        fn poll_external_moves(&mut self) -> bool {
            let pending = self.pending;
            self.pending = false;
            pending
        }
    }

    #[test]
    fn test_poll_external_moves_notifies_listeners() {
        let mut history =
            History::with_backend(Box::new(ExternalMover::new(Location::new("/browser-back"))));
        // The wrapper delegates every mutating call to the installed
        // backend: push, replace, traversal and length.
        history.push(Location::new("/pushed"));
        assert_eq!(history.current_ref().pathname, "/pushed");
        history.replace(Location::new("/replaced"));
        assert_eq!(history.current().pathname, "/replaced");
        assert_eq!(history.len(), 1);
        assert!(!history.is_empty());
        assert!(!history.can_go_back());
        assert!(!history.can_go_forward());
        history.go(3);
        assert_eq!(history.current_ref().pathname, "/replaced");
        // The out-of-band backend never traverses: back/forward report no
        // move and the current entry stays.
        assert!(!history.back());
        assert!(!history.forward());
        assert_eq!(history.current_ref().pathname, "/replaced");
        let notified = Arc::new(AtomicUsize::new(0));
        let notified_clone = Arc::clone(&notified);
        history.listen(move |_entry: &Location| {
            notified_clone.fetch_add(1, Ordering::SeqCst);
        });
        // First poll: the backend moved out-of-band, so the listener fires.
        assert!(history.poll_external_moves());
        assert_eq!(notified.load(Ordering::SeqCst), 1, "listener notified");
        // Second poll: nothing queued, no notification.
        assert!(!history.poll_external_moves());
        assert_eq!(notified.load(Ordering::SeqCst), 1);
    }
}
