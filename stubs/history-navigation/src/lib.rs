//! Browser-style history management with pluggable backends.
//!
//! [`History`] is a thin dispatcher over a [`HistoryBackend`]: the seam that
//! lets the same history contract drive a no-op in-memory stack on native
//! hosts (fusable, headless — the default) and the real browser
//! `window.history` API on wasm32 (the `wasm` feature, `Browser`). See
//! `docs/BRAINSTORM.md` §6.13.

mod backend;

pub use backend::{ExternalMoveFn, HistoryBackend, InMemory};

#[cfg(all(feature = "wasm", target_arch = "wasm32"))]
mod browser;
#[cfg(all(feature = "wasm", target_arch = "wasm32"))]
pub use browser::Browser;

/// wasm32 + `wasm` feature: `History::new` installs the [`Browser`] backend,
/// which serializes entries into `window.history` state payloads, so the
/// entry type must round-trip through serde.
#[cfg(all(feature = "wasm", target_arch = "wasm32"))]
impl<T: Send + Sync + 'static + serde::Serialize + serde::de::DeserializeOwned> History<T> {
    /// Creates a history seeded with `initial`, driving the real
    /// `window.history` API: every push / replace / go mirrors into the
    /// browser session, and `popstate` events re-sync the mirror and fire
    /// the external-move callbacks.
    #[must_use]
    pub fn new(initial: T) -> Self {
        Self::with_backend(Box::new(Browser::new(initial)))
    }
}

/// Browser-style history stack: entries + cursor with a swappable backend.
///
/// Every mutation goes through the installed [`HistoryBackend`]. The stack is
/// owned exclusively by its consumer (every mutation goes through
/// `&mut self`), so no interior locking is needed. `T` must be `Send + Sync`
/// so the installed backend can travel across threads (the wasm `Browser`
/// backend guards its browser handles with `SendWrapper` instead).
pub struct History<T> {
    backend: Box<dyn HistoryBackend<T> + Send + Sync>,
}

impl<T: Send + Sync + 'static> History<T> {
    /// Creates a history seeded with `initial`.
    ///
    /// Backend selection: the no-op [`InMemory`] backend on native targets
    /// (headless-safe, no side effects).
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32")))]
    #[must_use]
    pub fn new(initial: T) -> Self {
        Self::with_backend(Box::new(InMemory::new(initial)))
    }

    /// Creates a history driving an explicitly installed backend.
    #[must_use]
    pub fn with_backend(backend: Box<dyn HistoryBackend<T> + Send + Sync>) -> Self {
        Self { backend }
    }

    /// Appends `entry` after the current position, truncating any forward
    /// entries (the browser `pushState` contract).
    pub fn push(&mut self, entry: T) {
        self.backend.push(entry);
    }

    /// Overwrites the entry at the current position (the browser
    /// `replaceState` contract).
    pub fn replace(&mut self, entry: T) {
        self.backend.replace(entry);
    }

    /// Moves one entry back; returns whether the move happened.
    #[must_use]
    pub fn back(&mut self) -> bool {
        self.backend.back()
    }

    /// Moves one entry forward; returns whether the move happened.
    #[must_use]
    pub fn forward(&mut self) -> bool {
        self.backend.forward()
    }

    /// Moves by `delta` entries (browser `history.go` semantics).
    pub fn go(&mut self, delta: isize) {
        self.backend.go(delta);
    }

    /// The entry at the current position.
    #[must_use]
    pub fn current(&self) -> &T {
        self.backend.current()
    }

    /// Whether a back move is possible.
    #[must_use]
    pub fn can_go_back(&self) -> bool {
        self.backend.can_go_back()
    }

    /// Whether a forward move is possible.
    #[must_use]
    pub fn can_go_forward(&self) -> bool {
        self.backend.can_go_forward()
    }

    /// Number of entries currently stored.
    #[must_use]
    pub fn len(&self) -> usize {
        self.backend.len()
    }

    /// Whether the history has no entries (never the case after `new`).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.backend.is_empty()
    }

    /// Registers a callback for out-of-band moves — position changes that
    /// did not go through [`History::push`] / [`History::replace`] /
    /// [`History::back`] / [`History::forward`] / [`History::go`], such as
    /// the browser's `popstate` event after a user back-swipe.
    ///
    /// The default [`InMemory`] backend never fires the callback; the wasm
    /// `Browser` backend fires it on every `popstate` re-sync. Callbacks
    /// must not re-enter the history synchronously.
    pub fn on_external_move(&mut self, cb: ExternalMoveFn<T>) {
        self.backend.on_external_move(cb);
    }

    /// Applies any out-of-band moves the backend observed asynchronously
    /// (wasm `Browser`: `popstate` re-syncs queued since the previous call).
    /// Returns whether the current position moved.
    ///
    /// Mutating calls reconcile automatically; render loops and devtools
    /// that react to external moves poll explicitly at frame boundaries.
    pub fn poll_external_moves(&mut self) -> bool {
        self.backend.poll_external_moves()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn h() -> History<i32> {
        History::new(0)
    }

    #[test]
    fn test_new_starts_at_initial() {
        let history = h();
        assert_eq!(*history.current(), 0);
        assert_eq!(history.len(), 1);
        assert!(!history.is_empty());
    }

    #[test]
    fn test_push_moves_forward() {
        let mut history = h();
        history.push(1);
        history.push(2);
        assert_eq!(*history.current(), 2);
        assert_eq!(history.len(), 3);
    }

    #[test]
    fn test_back_forward() {
        let mut history = h();
        history.push(1);
        assert!(history.back());
        assert_eq!(*history.current(), 0);
        assert!(history.forward());
        assert_eq!(*history.current(), 1);
        assert!(!history.forward());
        assert!(history.back(), "can go back again after forward");
        assert_eq!(*history.current(), 0);
    }

    #[test]
    fn test_replace_keeps_position() {
        let mut history = h();
        history.push(1);
        history.replace(9);
        assert_eq!(*history.current(), 9);
        assert_eq!(history.len(), 2);
        assert!(history.can_go_back());
    }

    #[test]
    fn test_push_truncates_redo_stack() {
        let mut history = h();
        history.push(1);
        history.push(2);
        assert!(history.back());
        history.push(3);
        assert_eq!(*history.current(), 3);
        assert!(!history.can_go_forward());
        assert_eq!(history.len(), 3);
    }

    #[test]
    fn test_go_clamps_to_bounds() {
        let mut history = h();
        history.push(1);
        history.push(2);
        history.go(-10);
        assert_eq!(*history.current(), 0);
        history.go(10);
        assert_eq!(*history.current(), 2);
        history.go(0);
        assert_eq!(*history.current(), 2);
    }

    #[test]
    fn test_can_go_flags() {
        let mut history = h();
        assert!(!history.can_go_back());
        assert!(!history.can_go_forward());
        history.push(1);
        assert!(history.can_go_back());
        assert!(!history.can_go_forward());
    }

    // ------------------------------------------------------------------
    // Backend-seam contract (docs/BRAINSTORM.md §6.13): `History` must
    // delegate to a pluggable `HistoryBackend`, defaulting to `InMemory`.
    // ------------------------------------------------------------------

    /// Test-only recording backend: counts calls in shared atomics to prove
    /// that `History` dispatches every operation through the installed
    /// backend rather than its own stack.
    struct Recording {
        entries: Vec<i32>,
        index: usize,
        counters: Arc<Mutex<Counters>>,
    }

    #[derive(Default)]
    struct Counters {
        push: usize,
        replace: usize,
        back: usize,
        forward: usize,
        go: usize,
    }

    /// Which backend operation to count.
    #[derive(Clone, Copy)]
    enum Call {
        Push,
        Replace,
        Back,
        Forward,
        Go,
    }

    impl Recording {
        fn new(initial: i32) -> (Self, Arc<Mutex<Counters>>) {
            let counters = Arc::new(Mutex::new(Counters::default()));
            (
                Self {
                    entries: vec![initial],
                    index: 0,
                    counters: Arc::clone(&counters),
                },
                counters,
            )
        }

        fn bump(counters: &Arc<Mutex<Counters>>, which: Call) {
            let mut counters = counters.lock().expect("counters");
            match which {
                Call::Push => counters.push += 1,
                Call::Replace => counters.replace += 1,
                Call::Back => counters.back += 1,
                Call::Forward => counters.forward += 1,
                Call::Go => counters.go += 1,
            }
        }
    }

    impl HistoryBackend<i32> for Recording {
        fn push(&mut self, entry: i32) {
            Self::bump(&self.counters, Call::Push);
            self.entries.truncate(self.index + 1);
            self.entries.push(entry);
            self.index = self.entries.len() - 1;
        }

        fn replace(&mut self, entry: i32) {
            Self::bump(&self.counters, Call::Replace);
            self.entries[self.index] = entry;
        }

        fn back(&mut self) -> bool {
            Self::bump(&self.counters, Call::Back);
            if self.index > 0 {
                self.index -= 1;
                true
            } else {
                false
            }
        }

        fn forward(&mut self) -> bool {
            Self::bump(&self.counters, Call::Forward);
            if self.index + 1 < self.entries.len() {
                self.index += 1;
                true
            } else {
                false
            }
        }

        fn go(&mut self, delta: isize) {
            Self::bump(&self.counters, Call::Go);
            let len = self.entries.len();
            self.index = match self.index.checked_add_signed(delta) {
                Some(index) if index < len => index,
                Some(_) => len - 1,
                None => 0,
            };
        }

        fn current(&self) -> &i32 {
            &self.entries[self.index]
        }

        fn can_go_back(&self) -> bool {
            self.index > 0
        }

        fn can_go_forward(&self) -> bool {
            self.index + 1 < self.entries.len()
        }

        fn len(&self) -> usize {
            self.entries.len()
        }

        fn is_empty(&self) -> bool {
            self.entries.is_empty()
        }
    }

    #[test]
    fn test_with_backend_routes_through_the_installed_backend() {
        let (backend, counters) = Recording::new(0);
        let mut history = History::with_backend(Box::new(backend));
        history.push(1);
        history.replace(9);
        assert!(history.back());
        assert!(history.forward());
        history.go(-1);
        let counters = counters.lock().expect("counters");
        assert_eq!((counters.push, counters.replace), (1, 1));
        assert_eq!((counters.back, counters.forward, counters.go), (1, 1, 1));
        assert_eq!(
            *history.current(),
            0,
            "the backend's own cursor state is served (go(-1) from index 1)"
        );
        assert_eq!(
            history.len(),
            2,
            "len comes from the backend, not a local stack"
        );
    }

    #[test]
    fn test_history_matches_in_memory_default() {
        // The default `new` path must behave exactly like an explicitly
        // installed `InMemory` backend (the no-op headless contract).
        let mut default_history = History::new("/");
        let mut explicit_history = History::with_backend(Box::new(InMemory::new("/")));
        for path in ["/a", "/b", "/c"] {
            default_history.push(path);
            explicit_history.push(path);
        }
        let _moved_default = default_history.back();
        let _moved_explicit = explicit_history.back();
        default_history.go(2);
        explicit_history.go(2);
        assert_eq!(
            default_history.current().to_string(),
            *explicit_history.current()
        );
        assert_eq!(default_history.len(), explicit_history.len());
        assert_eq!(
            default_history.can_go_back(),
            explicit_history.can_go_back()
        );
    }

    #[test]
    fn test_default_backend_never_fires_external_moves() {
        let mut history = History::new(0);
        let calls = Arc::new(AtomicUsize::new(0));
        let calls_clone = Arc::clone(&calls);
        history.on_external_move(Box::new(move |_entry: &i32| {
            calls_clone.fetch_add(1, Ordering::SeqCst);
        }));
        history.push(1);
        history.replace(2);
        let _moved_back = history.back();
        let _moved_forward = history.forward();
        history.go(-1);
        // Polling reports no out-of-band move either (the no-op contract).
        assert!(!history.poll_external_moves());
        assert_eq!(
            calls.load(Ordering::SeqCst),
            0,
            "the no-op backend has no external moves"
        );
    }

    #[test]
    fn test_recording_backend_boundary_moves() {
        let (backend, counters) = Recording::new(0);
        let mut history = History::with_backend(Box::new(backend));
        // Back at the seeded start reports no move.
        assert!(!history.back(), "back at the seeded start");
        history.push(1);
        // Forward at the fresh end reports no move.
        assert!(!history.forward(), "forward at the fresh end");
        // go() clamps past either end through the backend's cursor.
        history.go(100);
        assert_eq!(*history.current(), 1, "clamped to the last entry");
        assert!(history.can_go_back());
        assert!(!history.can_go_forward());
        history.go(isize::MIN);
        assert_eq!(*history.current(), 0, "wrapped to the first entry");
        assert!(!history.is_empty(), "the backend owns the emptiness answer");
        // Polling the default seam reports no out-of-band moves.
        assert!(!history.poll_external_moves());
        let counters = counters.lock().expect("counters");
        assert_eq!((counters.back, counters.forward), (1, 1));
        assert_eq!(counters.go, 2, "both clamping moves routed through");
    }

    #[test]
    fn test_default_backend_go_wraps_to_first_entry() {
        // `go` past the negative end clamps to the first entry (the
        // InMemory contract the router core's model-based suite pins).
        let mut history = History::new("/");
        history.push("/a");
        history.go(isize::MIN);
        assert_eq!(*history.current(), "/");
    }
}
