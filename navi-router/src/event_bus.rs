//! Router event log shared with the devtools timeline.
//!
//! The log is a bounded ring buffer (`Arc<Mutex<VecDeque>>`) owned by the
//! router state; the thread-current handle (installed by
//! [`RouterProvider::install`](crate::RouterProvider::install)) is what the
//! free functions below address, mirroring the classic global API shape.

use crate::RouterEvent;
use chrono::{DateTime, Local};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::Arc;

/// Default upper bound on remembered events. Long sessions no longer grow
/// the log without bound; the devtools timeline sees the most recent
/// [`DEFAULT_EVENT_LOG_CAPACITY`] events.
pub const DEFAULT_EVENT_LOG_CAPACITY: usize = 1024;

#[derive(Clone, Serialize, Deserialize)]
pub struct TimedEvent {
    pub timestamp: DateTime<Local>,
    pub event: RouterEvent,
}

/// A shared, append-only, capacity-bounded event log.
#[derive(Clone)]
pub struct EventLog {
    events: Arc<Mutex<VecDeque<TimedEvent>>>,
    capacity: usize,
}

impl EventLog {
    /// Creates an empty log with the default capacity.
    #[must_use]
    pub fn new() -> Self {
        Self::with_capacity(DEFAULT_EVENT_LOG_CAPACITY)
    }

    /// Creates an empty log that remembers at most `capacity` events
    /// (oldest evicted first).
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            events: Arc::new(Mutex::new(VecDeque::with_capacity(capacity.min(64)))),
            capacity,
        }
    }

    /// Appends an event, evicting the oldest one when the log is full.
    pub fn push(&self, event: RouterEvent) {
        let mut events = self.events.lock();
        if self.capacity == 0 {
            return;
        }
        if events.len() >= self.capacity {
            events.pop_front();
        }
        events.push_back(TimedEvent {
            timestamp: Local::now(),
            event,
        });
    }

    /// A snapshot of the most recent recorded events (bounded by capacity).
    #[must_use]
    pub fn get(&self) -> Vec<TimedEvent> {
        self.events.lock().iter().cloned().collect()
    }

    /// Number of recorded events.
    #[must_use]
    pub fn len(&self) -> usize {
        self.events.lock().len()
    }

    /// Whether the log is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.events.lock().is_empty()
    }

    /// Removes all recorded events.
    pub fn clear(&self) {
        self.events.lock().clear();
    }

    /// The configured capacity.
    #[must_use]
    pub fn capacity(&self) -> usize {
        self.capacity
    }
}

impl Default for EventLog {
    fn default() -> Self {
        Self::new()
    }
}

/// Initializes the thread-current event log (no-op: the log lives on the
/// router handle; kept for API parity with the classic `init_event_log`).
pub fn init_event_log() {
    // The event log is created with the router handle; this function is a
    // compatibility no-op.
}

/// Appends an event to the thread-current router's log.
///
/// # Panics
/// Panics when no router is installed on this thread.
#[cfg(feature = "thread-local")]
pub fn push_event(event: RouterEvent) {
    crate::RouterHandle::current().events().push(event);
}

/// Appends an event to the given log.
pub fn push_event_to(log: &EventLog, event: RouterEvent) {
    log.push(event);
}

/// A snapshot of the thread-current router's event log (empty when no
/// router is installed).
#[must_use]
#[cfg(feature = "thread-local")]
pub fn get_event_log() -> Vec<TimedEvent> {
    crate::RouterHandle::try_current().map_or_default(|handle| handle.events().get())
}

/// Clears the thread-current router's event log.
#[cfg(feature = "thread-local")]
pub fn clear_event_log() {
    if let Some(handle) = crate::RouterHandle::try_current() {
        handle.events().clear();
    }
}
