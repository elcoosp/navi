//! Backend seam for [`crate::History`]: the pluggable storage every
//! browser-style history operation drives.
//!
//! Two backends ship with the crate:
//!
//! - [`InMemory`] — the default **no-op** backend: a plain stack + cursor
//!   with zero side effects. It is what keeps the router core fusable and
//!   testable on any host — no display server, no JS runtime, no browser.
//! - `Browser` — the wasm32 backend behind the `wasm` feature (`browser.rs`),
//!   which mirrors every mutation into the real `window.history` API and
//!   re-syncs on `popstate`.

/// Callback invoked when a backend detects an out-of-band move — a position
/// change that did not go through `push` / `replace` / `back` / `forward` /
/// `go`, such as the browser's `popstate` event after a user back-swipe.
pub type ExternalMoveFn<T> = Box<dyn Fn(&T) + Send + Sync>;

/// The storage seam [`crate::History`] delegates to.
///
/// Implementors own the stack semantics; the [`crate::History`] wrapper is a
/// thin dispatcher. The trait is object-safe so hosts can install any
/// backend through [`crate::History::with_backend`].
pub trait HistoryBackend<T> {
    /// Appends `entry` after the current position, truncating any forward
    /// entries (the browser `pushState` contract).
    fn push(&mut self, entry: T);

    /// Overwrites the entry at the current position (the browser
    /// `replaceState` contract).
    fn replace(&mut self, entry: T);

    /// Moves one entry back; returns whether the move happened.
    fn back(&mut self) -> bool;

    /// Moves one entry forward; returns whether the move happened.
    fn forward(&mut self) -> bool;

    /// Moves by `delta` entries (browser `history.go` semantics).
    fn go(&mut self, delta: isize);

    /// The entry at the current position.
    fn current(&self) -> &T;

    /// Whether a back move is possible.
    fn can_go_back(&self) -> bool;

    /// Whether a forward move is possible.
    fn can_go_forward(&self) -> bool;

    /// Number of entries currently stored.
    fn len(&self) -> usize;

    /// Whether the history has no entries (never the case after
    /// [`HistoryBackend::push`] seeding via `new`).
    fn is_empty(&self) -> bool;

    /// Registers a callback for out-of-band moves (see [`ExternalMoveFn`]).
    ///
    /// The default backend never fires the callback. Callbacks must not
    /// re-enter the backend synchronously.
    fn on_external_move(&mut self, _cb: ExternalMoveFn<T>) {}

    /// Applies any out-of-band moves the backend observed asynchronously
    /// (e.g. `popstate` re-syncs queued by the wasm `Browser` backend since
    /// the previous call). Returns whether the position moved.
    ///
    /// The default backend never moves out-of-band. Backends that can move
    /// asynchronously also reconcile on every mutating call; hosts that
    /// react to external moves (render loops, devtools) poll explicitly.
    fn poll_external_moves(&mut self) -> bool {
        false
    }
}

/// The default no-op backend: a plain `Vec` + cursor, no side effects.
///
/// Invariant: `new` seeds exactly one entry, so `entries` is never empty and
/// `current` always resolves. `go` clamps past either end (the semantics the
/// router core's model-based suite pins); the wasm `Browser` backend instead
/// follows the browser's no-op-out-of-bounds rule.
pub struct InMemory<T> {
    entries: Vec<T>,
    index: usize,
}

impl<T> InMemory<T> {
    /// Creates a backend holding `initial` as the only entry.
    #[must_use]
    pub fn new(initial: T) -> Self {
        Self {
            entries: vec![initial],
            index: 0,
        }
    }

    /// Moves the cursor by `delta`, clamping past either end.
    fn move_cursor(&mut self, delta: isize) {
        let len = self.entries.len();
        if len == 0 {
            return;
        }
        // `checked_add_signed` keeps the arithmetic cast-free.
        self.index = match self.index.checked_add_signed(delta) {
            Some(index) if index < len => index,
            Some(_) => len - 1,
            None => 0,
        };
    }
}

impl<T> HistoryBackend<T> for InMemory<T> {
    fn push(&mut self, entry: T) {
        self.entries.truncate(self.index + 1);
        self.entries.push(entry);
        self.index = self.entries.len() - 1;
    }

    fn replace(&mut self, entry: T) {
        // `new` seeds one entry, so the slot always exists.
        self.entries[self.index] = entry;
    }

    fn back(&mut self) -> bool {
        if self.index > 0 {
            self.index -= 1;
            true
        } else {
            false
        }
    }

    fn forward(&mut self) -> bool {
        if self.index + 1 < self.entries.len() {
            self.index += 1;
            true
        } else {
            false
        }
    }

    fn go(&mut self, delta: isize) {
        self.move_cursor(delta);
    }

    fn current(&self) -> &T {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_in_memory_seeds_one_entry() {
        let backend = InMemory::new(7);
        assert_eq!(*backend.current(), 7);
        assert_eq!(backend.len(), 1);
        assert!(!backend.is_empty());
        assert!(!backend.can_go_back());
        assert!(!backend.can_go_forward());
    }

    #[test]
    fn test_in_memory_push_replace_and_traverse() {
        let mut backend = InMemory::new(0);
        backend.push(1);
        backend.push(2);
        assert_eq!(*backend.current(), 2);
        assert!(backend.back());
        assert_eq!(*backend.current(), 1);
        assert!(backend.forward());
        assert_eq!(*backend.current(), 2);
        backend.replace(9);
        assert_eq!(*backend.current(), 9);
        assert_eq!(backend.len(), 3);
    }

    #[test]
    fn test_in_memory_push_truncates_forward_entries() {
        let mut backend = InMemory::new(0);
        backend.push(1);
        backend.push(2);
        assert!(backend.back());
        backend.push(3);
        assert_eq!(*backend.current(), 3);
        assert!(!backend.can_go_forward());
        assert_eq!(backend.len(), 3);
    }

    #[test]
    fn test_in_memory_go_clamps_to_bounds() {
        let mut backend = InMemory::new(0);
        backend.push(1);
        backend.push(2);
        backend.go(-10);
        assert_eq!(*backend.current(), 0);
        backend.go(10);
        assert_eq!(*backend.current(), 2);
        backend.go(0);
        assert_eq!(*backend.current(), 2);
        backend.go(-10);
        backend.go(-10);
        assert_eq!(*backend.current(), 0);
    }

    #[test]
    fn test_in_memory_back_at_start_is_noop() {
        let mut backend = InMemory::new(0);
        assert!(!backend.back());
        assert!(!backend.forward());
        assert_eq!(*backend.current(), 0);
    }
}
