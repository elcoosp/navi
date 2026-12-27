//! wasm32 browser backend: mirrors every mutation into the real
//! `window.history` API and re-syncs the mirror on `popstate`.
//!
//! Design notes:
//!
//! - The mirror (`entries` + `index`) lives in plain fields so synchronous
//!   reads ([`HistoryBackend::current`], `can_go_*`) can hand out `&T`
//!   without interior-mutability guards. The `popstate` closure cannot
//!   touch those fields directly; it deposits fired states into a pending
//!   queue ([`BrowserSide::pending`]) which the next backend call drains
//!   ([`Browser::apply_pending`]) — browser events are asynchronous, so
//!   reconciliation at call boundaries matches the browser contract.
//! - Every browser state entry carries a monotonic `seq` plus the
//!   serialized entry ([`HistoryState`]), so a re-sync maps the fired
//!   position back onto the mirror exactly, and entries restored from a
//!   previous session (unknown `seq`) are re-inserted at the cursor.
//! - Traversal is optimistic-but-bounded: the mirror only pre-moves when
//!   the target index exists, matching the browser rule that an
//!   out-of-bounds `go` is a no-op (no `popstate` fires). This differs from
//!   the [`InMemory`](crate::InMemory) clamping semantics on purpose —
//!   browser semantics win on the browser backend.
//! - The `popstate` closure fires the external-move callbacks with the
//!   fired entry at event time. Browser handles are not `Send`; the
//!   workspace-standard `SendWrapper` guards the closure-side state (wasm
//!   is single-threaded).

use crate::backend::{ExternalMoveFn, HistoryBackend};

/// Serializes an entry into the browser URL payload for `pushState` /
/// `replaceState` (e.g. a `Location` -> `pathname?search#hash` renderer).
pub type UrlMapperFn<T> = Box<dyn Fn(&T) -> String + Send + Sync>;
use send_wrapper::SendWrapper;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use wasm_bindgen::prelude::Closure;
use wasm_bindgen::{JsCast, JsValue, UnwrapThrowExt};
use web_sys::{Event, History, PopStateEvent, Window};

/// The payload stored in every browser history entry: a monotonic sequence
/// number plus the serialized entry.
#[derive(Debug, Serialize, Deserialize)]
struct HistoryState<T> {
    seq: u64,
    entry: T,
}

/// Reference variant for serializing an entry still owned by the mirror
/// (avoids requiring `Clone` on `T`).
#[derive(Serialize)]
struct HistoryStateRef<'a, T> {
    seq: u64,
    entry: &'a T,
}

/// Closure-side state: the pending `popstate` re-syncs and the external-move
/// callbacks. Shared between the backend and the installed listener.
struct BrowserSide<T> {
    pending: VecDeque<HistoryState<T>>,
    externals: Vec<ExternalMoveFn<T>>,
}

/// The wasm32 `window.history` backend.
///
/// Constructed automatically by [`crate::History::new`] on wasm32 when the
/// `wasm` feature is enabled; native builds compile this module out.
pub struct Browser<T> {
    /// Mirror of the browser session: the authoritative read side. Plain
    /// fields so `current` can return `&T`.
    entries: Vec<T>,
    /// Parallel to `entries`: the `seq` each entry was pushed/replaced with.
    seqs: Vec<u64>,
    index: usize,
    next_seq: u64,
    url_of: Option<UrlMapperFn<T>>,
    /// Queue + callbacks shared with the `popstate` closure.
    side: SendWrapper<Rc<RefCell<BrowserSide<T>>>>,
    // Holds the `popstate` closure so the listener stays registered for the
    // lifetime of the backend.
    _on_popstate: SendWrapper<Closure<dyn FnMut(Event)>>,
}

impl<T: Serialize + DeserializeOwned + 'static> Browser<T> {
    /// Creates a browser backend seeded with `initial`, mirroring into
    /// `window.history` without URL synchronization.
    #[must_use]
    pub fn new(initial: T) -> Self {
        Self::with_url_mapper(initial, None)
    }

    /// Creates a browser backend whose `pushState` / `replaceState` calls
    /// synchronize the URL through `url_of` (e.g. a `Location` serializer).
    #[must_use]
    pub fn with_url_mapper(initial: T, url_of: Option<UrlMapperFn<T>>) -> Self {
        let window = web_sys::window().expect_throw("wasm targets run in a browser");
        let side = Rc::new(RefCell::new(BrowserSide {
            pending: VecDeque::new(),
            externals: Vec::new(),
        }));
        let on_popstate = install_popstate_handler(&window, Rc::clone(&side));
        Self {
            entries: vec![initial],
            seqs: vec![0],
            index: 0,
            next_seq: 1,
            url_of,
            side: SendWrapper::new(side),
            _on_popstate: SendWrapper::new(on_popstate),
        }
    }

    /// Applies any `popstate` re-syncs the listener fired since the last
    /// backend call. Returns whether the mirror moved.
    fn apply_pending(&mut self) -> bool {
        let drained: Vec<HistoryState<T>> = self.side.borrow_mut().pending.drain(..).collect();
        let mut moved = false;
        for state in drained {
            if let Some(position) = self.seqs.iter().position(|&seq| seq == state.seq) {
                // Known position: adopt the fired entry (it may have been
                // restored from a previous session) and land the cursor.
                self.entries[position] = state.entry;
                self.index = position;
            } else {
                // Unknown state (foreign entry, restored session): insert it
                // at the cursor like a fresh push.
                let after_current = self.index + 1;
                self.entries.truncate(after_current);
                self.seqs.truncate(after_current);
                self.entries.push(state.entry);
                self.seqs.push(state.seq);
                self.index = self.entries.len() - 1;
                self.next_seq = self.next_seq.max(state.seq + 1);
            }
            moved = true;
        }
        moved
    }

    /// Serializes `seq` + `entry` and writes it into the browser history.
    fn write_state(&self, history: &History, seq: u64, entry: &T, replace: bool) {
        let state = serde_wasm_bindgen::to_value(&HistoryStateRef { seq, entry })
            .expect_throw("serializing an owned entry cannot fail");
        let url = self.url_of.as_ref().map(|url_of| url_of(entry));
        let url = url.as_deref();
        let result = if replace {
            history.replace_state_with_url(&state, "", url)
        } else {
            history.push_state_with_url(&state, "", url)
        };
        result.expect_throw("window.history state write");
    }

    /// The browser `History` handle for this window.
    fn window_history() -> History {
        web_sys::window()
            .expect_throw("wasm targets run in a browser")
            .history()
            .expect_throw("window.history exists")
    }
}

impl<T: Serialize + DeserializeOwned + 'static> HistoryBackend<T> for Browser<T> {
    fn push(&mut self, entry: T) {
        self.apply_pending();
        let after_current = self.index + 1;
        self.entries.truncate(after_current);
        self.seqs.truncate(after_current);
        self.entries.push(entry);
        self.seqs.push(self.next_seq);
        self.index = self.entries.len() - 1;
        let seq = self.next_seq;
        self.next_seq += 1;
        let entry_ref = self.entries.get(self.index).expect("pushed above");
        self.write_state(&Self::window_history(), seq, entry_ref, false);
    }

    fn replace(&mut self, entry: T) {
        self.apply_pending();
        self.entries[self.index] = entry;
        self.seqs[self.index] = self.next_seq;
        let seq = self.next_seq;
        self.next_seq += 1;
        let entry_ref = self.entries.get(self.index).expect("replaced above");
        self.write_state(&Self::window_history(), seq, entry_ref, true);
    }

    fn back(&mut self) -> bool {
        self.apply_pending();
        let moved = self.index > 0;
        if moved {
            self.index -= 1;
            Self::window_history()
                .back()
                .expect_throw("window.history.back()");
        }
        moved
    }

    fn forward(&mut self) -> bool {
        self.apply_pending();
        let moved = self.index + 1 < self.entries.len();
        if moved {
            self.index += 1;
            Self::window_history()
                .forward()
                .expect_throw("window.history.forward()");
        }
        moved
    }

    fn go(&mut self, delta: isize) {
        self.apply_pending();
        // The browser treats an out-of-bounds go as a no-op (no popstate
        // fires), so the mirror pre-move is bounded the same way.
        if let Some(target) = self
            .index
            .checked_add_signed(delta)
            .filter(|&target| target < self.entries.len())
        {
            self.index = target;
            if delta != 0 {
                Self::window_history()
                    .go_with_delta(go_arg(delta))
                    .expect_throw("window.history.go()");
            }
        }
    }

    fn current(&self) -> &T {
        self.entries
            .get(self.index)
            .expect("the mirror is never empty after seeding")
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

    fn on_external_move(&mut self, cb: ExternalMoveFn<T>) {
        self.side.borrow_mut().externals.push(cb);
    }

    fn poll_external_moves(&mut self) -> bool {
        self.apply_pending()
    }
}

/// Converts the `go` delta to the `i32` the web API takes, saturating
/// instead of casting (an out-of-bounds `go` is a browser no-op anyway).
fn go_arg(delta: isize) -> i32 {
    i32::try_from(delta).unwrap_or(if delta > 0 { i32::MAX } else { i32::MIN })
}

/// Installs the `popstate` listener: deposits the fired state into the
/// pending queue and notifies the external-move callbacks at event time.
fn install_popstate_handler<T: Serialize + DeserializeOwned + 'static>(
    window: &Window,
    side: Rc<RefCell<BrowserSide<T>>>,
) -> Closure<dyn FnMut(Event)> {
    let closure = Closure::<dyn FnMut(Event)>::new(move |event: Event| {
        let pop_state = event.unchecked_ref::<PopStateEvent>();
        // `PopStateEvent::state` yields the raw state `JsValue`; null means
        // the browser fired for an entry with no state payload (e.g. the
        // initial document entry) — nothing to re-sync in that case.
        let state_js: JsValue = pop_state.state();
        if state_js.is_null() || state_js.is_undefined() {
            return;
        }
        if let Ok(state) = serde_wasm_bindgen::from_value::<HistoryState<T>>(state_js) {
            let mut side = side.borrow_mut();
            for cb in &side.externals {
                cb(&state.entry);
            }
            side.pending.push_back(state);
        }
    });
    window
        .add_event_listener_with_callback("popstate", closure.as_ref().unchecked_ref())
        .expect_throw("popstate listener registration");
    closure
}
