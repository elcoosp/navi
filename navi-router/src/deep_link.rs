//! Deep-link integration with [nexum](https://github.com/elcoosp/nexum)
//! (feature = `nexum`).
//!
//! Re-introduction of the integration dropped during the quoin migration
//! (see `docs/nexum-plan.md` on the historical `feat/para-load` branch and
//! the README's "Deep links" feature bullet): the router consumes
//! [`nexum_core`]'s framework-free primitives and turns incoming
//! `myapp://…` URLs into navigations.
//!
//! Quoin-era design (the old GPUI adapter's spawned background task has no
//! equivalent under render-driven quoin hosts):
//!
//! * [`install`] validates a [`Config`] and registers a thread-current
//!   [`DeepLinks`] instance owning a [`DeepLinkHub`] — the producer side
//!   every OS adapter (nexum-gpui / nexum-platform) can push into;
//! * [`DeepLinks::bridge`] additionally drains an externally-owned
//!   [`DeepLinkHandle`] (what the per-framework adapters hand back);
//! * [`poll`] is the consumer tick: called once per render (next to the
//!   host's driver polling), it drains the hub and every bridged handle,
//!   turns each [`nexum_core::DeepLinkEvent`] into a [`Location`]
//!   ([`Location::from_url`]) and navigates via the thread-current
//!   [`RouterHandle`]. Every attempt is recorded in a bounded log for the
//!   devtools viewer (slice 2 of the row's slice map).
//!
//! Status classification (nexum-spec §DeepLinkStatus):
//! * `ParseError` — the URL does not parse;
//! * `Blocked` — the router has armed navigation blockers, so the
//!   navigation entered the pending-navigation / `proceed()` protocol
//!   instead of committing synchronously;
//! * `Success` — the navigation committed (matched path reported).

use std::cell::RefCell;
use std::time::Duration;

use chrono::{DateTime, Local};
use nexum_core::{DeepLinkEvent, DeepLinkHandle, DeepLinkHub};
use parking_lot::Mutex;
use std::collections::VecDeque;
use std::sync::Arc;

use crate::Location;

// Host-facing re-exports: hosts construct an [`install`] `Config` and the
// devtools viewer labels `DeepLinkRecord::source` without a direct
// `nexum-core` dependency (nexum-plan.md Task 3/5 referenced
// `deep_link::Config`).
pub use nexum_core::{Config, Source};

/// Default upper bound on remembered deep-link attempts (devtools viewer
/// data source; same bounded-log pattern as the router event log).
pub const DEFAULT_DEEP_LINK_LOG_CAPACITY: usize = 128;

/// Outcome of one processed deep-link URL (nexum-spec §1.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeepLinkStatus {
    /// The URL parsed and the navigation committed.
    Success,
    /// The router has armed blockers; the navigation joined the
    /// pending-navigation protocol (`RouterState::proceed`).
    Blocked,
    /// The URL did not parse into a `Location`.
    ParseError(String),
}

/// A processed deep-link URL, as surfaced to the devtools viewer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeepLinkRecord {
    /// When the URL was processed.
    pub timestamp: DateTime<Local>,
    /// The raw URL (e.g. `naviapp://open/users/42`).
    pub url: String,
    /// How the URL reached the application.
    pub source: Source,
    /// The outcome.
    pub status: DeepLinkStatus,
}

/// Capacity-bounded, append-only log of [`DeepLinkRecord`]s.
#[derive(Clone)]
pub struct DeepLinkLog {
    records: Arc<Mutex<VecDeque<DeepLinkRecord>>>,
    capacity: usize,
}

impl DeepLinkLog {
    fn with_capacity(capacity: usize) -> Self {
        Self {
            records: Arc::new(Mutex::new(VecDeque::with_capacity(
                capacity.min(DEFAULT_DEEP_LINK_LOG_CAPACITY),
            ))),
            capacity,
        }
    }

    fn push(&self, record: DeepLinkRecord) {
        let mut records = self.records.lock();
        if self.capacity == 0 {
            return;
        }
        if records.len() >= self.capacity {
            records.pop_front();
        }
        records.push_back(record);
    }

    /// A snapshot of the most recent records (oldest first).
    #[must_use]
    pub fn get(&self) -> Vec<DeepLinkRecord> {
        self.records.lock().iter().cloned().collect()
    }

    /// Number of recorded attempts.
    #[must_use]
    pub fn len(&self) -> usize {
        self.records.lock().len()
    }

    /// Whether the log is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.records.lock().is_empty()
    }

    /// Removes all recorded attempts.
    pub fn clear(&self) {
        self.records.lock().clear();
    }

    /// The configured capacity.
    #[must_use]
    pub fn capacity(&self) -> usize {
        self.capacity
    }
}

/// The installed deep-link integration for the current thread.
pub struct DeepLinks {
    config: Config,
    /// The producer side: OS adapters and hosts push URLs here.
    hub: DeepLinkHub,
    /// The exclusive consumer handle over `hub` (nexum's transport is
    /// multi-consumer round-robin; one handle per `DeepLinks` keeps every
    /// event on this integration's queue).
    own: DeepLinkHandle,
    /// Handles owned by external OS adapters (nexum-gpui hands one back
    /// from `setup_deep_links`); drained alongside the local hub.
    bridges: Vec<DeepLinkHandle>,
    log: DeepLinkLog,
}

impl DeepLinks {
    /// Creates a deep-link integration with a validated config, owned by
    /// the caller instead of the thread-current slot (for hosts that keep
    /// one router per surface and no thread-local state).
    ///
    /// # Errors
    /// Returns the nexum error when the config fails validation (invalid
    /// scheme, app-link mismatch, ...).
    pub fn new(config: Config) -> Result<Self, nexum_core::Error> {
        config.validate()?;
        let hub = DeepLinkHub::new();
        let own = hub.handle();
        Ok(Self {
            config,
            hub,
            own,
            bridges: Vec::new(),
            log: DeepLinkLog::with_capacity(DEFAULT_DEEP_LINK_LOG_CAPACITY),
        })
    }

    /// The nexum config the integration was installed with.
    #[must_use]
    pub fn config(&self) -> &Config {
        &self.config
    }

    /// The producer-side hub: OS adapters and tests push URLs here.
    #[must_use]
    pub fn hub(&self) -> &DeepLinkHub {
        &self.hub
    }

    /// Drains an externally-owned handle alongside the local hub from now
    /// on (the quoin-era replacement for consuming a framework adapter's
    /// event channel).
    pub fn bridge(&mut self, handle: DeepLinkHandle) {
        self.bridges.push(handle);
    }

    /// The bounded log of processed attempts (devtools viewer source).
    #[must_use]
    pub fn log(&self) -> &DeepLinkLog {
        &self.log
    }

    /// Clears the record log.
    pub fn clear_log(&self) {
        self.log.clear();
    }

    /// Pushes every launch-argument URL the config recognizes (cold-start
    /// deep links) into the hub as [`Source::CommandLine`] events.
    pub fn push_launch_urls<I>(&self, args: I)
    where
        I: IntoIterator,
        I::Item: AsRef<str>,
    {
        for url in self.config.extract_launch_urls(args) {
            self.hub.push_launch_url(url);
        }
    }

    /// Drains the hub and every bridged handle into the thread-current
    /// router. Returns the records produced by this pass.
    ///
    /// Per event (nexum-plan.md Chunk 2: "Converts received URLs to Navi
    /// `Location` objects. Triggers navigation via `Navigator`"):
    /// malformed URLs record `ParseError`; with armed navigation blockers
    /// the URL joins the pending-navigation protocol and records
    /// `Blocked`; otherwise the navigation commits synchronously and
    /// records `Success` with the landed pathname.
    #[cfg(feature = "thread-local")]
    pub fn poll(&mut self) -> Vec<DeepLinkRecord> {
        let router = crate::RouterHandle::try_current();
        self.poll_inner(router.as_ref())
    }

    /// Drains the hub and every bridged handle into the given router
    /// (the explicit-handle counterpart of [`DeepLinks::poll`]).
    pub fn poll_with(&mut self, router: &crate::RouterHandle) -> Vec<DeepLinkRecord> {
        self.poll_inner(Some(router))
    }

    fn poll_inner(&mut self, router: Option<&crate::RouterHandle>) -> Vec<DeepLinkRecord> {
        let mut events: Vec<DeepLinkEvent> = self.own.drain_events();
        for handle in &self.bridges {
            events.extend(handle.drain_events());
        }
        let mut records = Vec::with_capacity(events.len());
        for event in events {
            let Some(record) = Self::process(event, router) else {
                continue;
            };
            self.log.push(record.clone());
            records.push(record);
        }
        records
    }

    /// Processes one URL into a record; `None` skips recording (no router
    /// installed — a host setup error, logged and dropped).
    ///
    /// Navigation always goes through [`Navigator::push_location`]: with
    /// armed blockers the navigation enters the router's async
    /// pending-navigation protocol (`RouterState::proceed` to release),
    /// which the record surfaces as [`DeepLinkStatus::Blocked`].
    fn process(
        event: DeepLinkEvent,
        router: Option<&crate::RouterHandle>,
    ) -> Option<DeepLinkRecord> {
        let status = match Location::from_url(&event.url) {
            Err(error) => DeepLinkStatus::ParseError(error.to_string()),
            Ok(loc) => {
                let Some(router) = router else {
                    log::warn!("deep link {} dropped: no router installed", event.url);
                    return None;
                };
                let blocked = router.read().has_blockers();
                crate::Navigator::from_handle(router).push_location(loc);
                if blocked {
                    DeepLinkStatus::Blocked
                } else {
                    DeepLinkStatus::Success
                }
            }
        };
        Some(DeepLinkRecord {
            timestamp: Local::now(),
            url: event.url,
            source: event.source,
            status,
        })
    }
}

thread_local! {
    static DEEP_LINKS: RefCell<Option<Arc<Mutex<DeepLinks>>>> = const { RefCell::new(None) };
}

/// Installs the deep-link integration for the current thread with a
/// validated config. The OS-level scheme registration stays with the
/// per-framework nexum adapters; hosts bridge their adapter handle via
/// [`DeepLinks::bridge`].
///
/// # Errors
/// Returns the nexum error when the config fails validation (invalid
/// scheme, app-link mismatch, ...).
#[cfg(feature = "thread-local")]
pub fn install(config: Config) -> Result<Arc<Mutex<DeepLinks>>, nexum_core::Error> {
    let deep_links = Arc::new(Mutex::new(DeepLinks::new(config)?));
    DEEP_LINKS.with(|slot| *slot.borrow_mut() = Some(Arc::clone(&deep_links)));
    Ok(deep_links)
}

/// The thread-current installation, if any.
#[must_use]
pub fn try_current() -> Option<Arc<Mutex<DeepLinks>>> {
    DEEP_LINKS.with(|slot| slot.borrow().clone())
}

/// The thread-current installation.
///
/// # Panics
/// Panics when [`install`] has not run on this thread.
#[must_use]
pub fn current() -> Arc<Mutex<DeepLinks>> {
    try_current().expect("deep_link::install has not run on this thread")
}

/// Drains the thread-current installation. No-op without an installation.
#[cfg(feature = "thread-local")]
pub fn poll() {
    if let Some(deep_links) = try_current() {
        deep_links.lock().poll();
    }
}

/// Convenience: pushes every launch-argument URL the config recognizes
/// (cold-start deep links) into the hub as [`Source::CommandLine`] events.
#[cfg(feature = "thread-local")]
pub fn push_launch_urls<I>(args: I)
where
    I: IntoIterator,
    I::Item: AsRef<str>,
{
    let deep_links = try_current();
    let Some(deep_links) = deep_links else {
        return;
    };
    let deep_links = deep_links.lock();
    deep_links.push_launch_urls(args);
}

/// Sleep helper re-exported for host drivers (parity with the router's
/// quoin `sleep` re-export); deep links themselves are poll-driven.
#[must_use]
pub fn poll_interval() -> Duration {
    Duration::from_millis(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{RouteTree, RouterHandle, RouterHost, RouterState};
    use navi_core::WindowKey;
    use navi_router_core::RouteNode;
    use std::collections::HashMap;
    use std::rc::Rc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    // Mirrors the navi-test QueuedHost: spawned futures are parked until
    // the test drains them.
    struct QueuedHost {
        queue: Mutex<Vec<crate::state::LocalFuture>>,
        refresh_count: AtomicUsize,
    }

    impl QueuedHost {
        fn host(self: &Rc<Self>) -> RouterHost {
            let refresh = Rc::clone(self);
            let spawn_queue = Rc::clone(self);
            RouterHost {
                refresh: Rc::new(move || {
                    refresh.refresh_count.fetch_add(1, Ordering::SeqCst);
                }),
                spawn: Rc::new(move |future| {
                    spawn_queue.queue.lock().push(future);
                }),
            }
        }

        fn run_until_parked(&self) {
            loop {
                let Some(future) = self.queue.lock().pop() else {
                    break;
                };
                futures::executor::block_on(future);
            }
        }
    }

    fn node(id: &str, pat: &str) -> RouteNode {
        RouteNode {
            id: id.to_string(),
            pattern: navi_router_core::RoutePattern::parse(pat),
            parent: None,
            is_layout: false,
            is_index: false,
            has_loader: false,
            loader_stale_time: None,
            loader_gc_time: None,
            preload_stale_time: None,
            loader_mode: navi_router_core::route_tree::LoaderMode::Parallel,
            before_load: None,
            on_enter: None,
            on_leave: None,
            loader_deps: None,
            context_fn: None,
            meta: HashMap::new(),
            default_search: None,
            search_middlewares: Vec::new(),
        }
    }

    fn setup_router() -> Rc<QueuedHost> {
        let queued = Rc::new(QueuedHost {
            queue: Mutex::new(Vec::new()),
            refresh_count: AtomicUsize::new(0),
        });
        let mut tree = RouteTree::new();
        tree.add_route(node("home", "/"));
        tree.add_route(node("user", "/users/$id"));
        let handle = RouterHandle::new(
            Location::new("/"),
            WindowKey(1),
            Arc::new(tree),
            queued.host(),
        );
        handle.install_current();
        queued
    }

    fn install_naviapp() {
        install(Config::new(["naviapp"])).expect("valid config");
    }

    // nexum-spec §1.2: "Seamless navigation to the appropriate route when
    // a deep link is received" — the acceptance criterion of the
    // deep-links re-introduction row (README follow-ups; nexum-plan.md
    // Chunk 2 "Converts received URLs to Navi Location objects. Triggers
    // navigation via Navigator").
    #[test]
    fn test_deep_link_url_navigates_and_records_success() {
        let _queued = setup_router();
        install_naviapp();
        current()
            .lock()
            .hub()
            .push_url("naviapp://open/users/42?tab=info");

        poll();

        let handle = RouterHandle::try_current().expect("router installed");
        let state = handle.read();
        assert_eq!(state.current_pathname(), "/users/42");
        assert_eq!(
            state
                .current_search_value()
                .get("tab")
                .and_then(|v| v.as_str()),
            Some("info")
        );
        drop(state);

        let records = current().lock().log().get();
        assert_eq!(records.len(), 1, "one processed URL");
        assert_eq!(records[0].url, "naviapp://open/users/42?tab=info");
        assert_eq!(records[0].status, DeepLinkStatus::Success);
        assert_eq!(records[0].source, Source::System);
    }

    // nexum-spec §1.2: status "Navigation was blocked by a router
    // blocker".
    #[test]
    fn test_deep_link_blocked_records_blocked_and_stays() {
        let queued = setup_router();
        install_naviapp();
        let handle = RouterHandle::current();
        handle.update(|state| {
            let blocker = crate::Blocker::new_sync(|_, _| true);
            state.add_blocker(blocker);
        });

        current().lock().hub().push_url("naviapp://open/users/42");
        poll();
        // The blocker resolution runs on the host seam; drain it.
        queued.run_until_parked();

        let records = current().lock().log().get();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].status, DeepLinkStatus::Blocked);
        let state = handle.read();
        assert_eq!(state.current_pathname(), "/", "navigation must not commit");
        assert!(state.is_blocked(), "URL joins the pending protocol");
    }

    // nexum-spec §1.2: status "URL parsing failed".
    #[test]
    fn test_deep_link_malformed_url_records_parse_error() {
        let _queued = setup_router();
        install_naviapp();
        current().lock().hub().push_url("not a url \u{1f600}");

        poll();

        let records = current().lock().log().get();
        assert_eq!(records.len(), 1);
        assert!(matches!(records[0].status, DeepLinkStatus::ParseError(_)));
        let router = RouterHandle::current();
        let state = router.read();
        assert_eq!(state.current_pathname(), "/");
    }

    // nexum-plan.md Chunk 2: cold-start URLs from the command line are
    // handled too (`Source::CommandLine`).
    #[test]
    fn test_launch_args_navigate() {
        let _queued = setup_router();
        install_naviapp();

        push_launch_urls(["--flag", "naviapp://open/users/9"]);
        poll();

        let router = RouterHandle::current();
        let state = router.read();
        assert_eq!(state.current_pathname(), "/users/9");
        let records = current().lock().log().get();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].source, Source::CommandLine);
        assert_eq!(records[0].status, DeepLinkStatus::Success);
    }

    // nexum-plan.md Chunk 1: the integration consumes a framework
    // adapter's event stream — modeled here by bridging an external
    // `DeepLinkHandle` alongside the local hub.
    #[test]
    fn test_bridged_handle_is_drained() {
        let _queued = setup_router();
        install_naviapp();
        let hub = DeepLinkHub::new();
        hub.push_url("naviapp://open/users/7");
        current().lock().bridge(hub.handle());

        poll();

        let router = RouterHandle::current();
        let state = router.read();
        assert_eq!(state.current_pathname(), "/users/7");
        assert_eq!(current().lock().log().len(), 1);
    }

    // nexum-plan.md Chunk 2: malformed input never blocks the UI thread
    // and never navigates; multiple URLs in one pass are all processed.
    #[test]
    fn test_poll_drains_all_pending_and_survives_malformed() {
        let _queued = setup_router();
        install_naviapp();
        {
            let deep_links = current();
            let guard = deep_links.lock();
            let hub = guard.hub();
            hub.push_url("naviapp://open/users/1");
            hub.push_url("no-scheme-path");
            hub.push_url("naviapp://open/users/2");
        }

        poll();

        let records = current().lock().log().get();
        assert_eq!(records.len(), 3, "every pending URL is processed");
        assert!(matches!(records[0].status, DeepLinkStatus::Success));
        assert!(matches!(records[1].status, DeepLinkStatus::ParseError(_)));
        assert!(matches!(records[2].status, DeepLinkStatus::Success));
        let router = RouterHandle::current();
        let state = router.read();
        assert_eq!(state.current_pathname(), "/users/2", "last URL wins");
    }

    // nexum-spec §1.2: the bounded log is the devtools data source.
    #[test]
    fn test_log_is_capacity_bounded() {
        let _queued = setup_router();
        install_naviapp();
        {
            let deep_links = current();
            let guard = deep_links.lock();
            let hub = guard.hub();
            for i in 0..(DEFAULT_DEEP_LINK_LOG_CAPACITY + 16) {
                hub.push_url(format!("naviapp://open/users/{i}"));
            }
        }
        poll();
        let log = current().lock().log().clone();
        assert_eq!(log.len(), DEFAULT_DEEP_LINK_LOG_CAPACITY);
        let records = log.get();
        let last = records.last().expect("records");
        assert_eq!(
            last.url,
            format!(
                "naviapp://open/users/{}",
                DEFAULT_DEEP_LINK_LOG_CAPACITY + 15
            )
        );
        log.clear();
        assert!(log.is_empty());
    }

    // nexum-plan.md Chunk 1: `init` validates the config up front.
    #[test]
    fn test_install_rejects_invalid_config() {
        let _queued = setup_router();
        let invalid = Config::new(["not a scheme!"]);
        assert!(install(invalid).is_err());
    }

    // Router options flow: deep-link navigation uses default options —
    // the pending protocol stays intact after `reset_block`.
    #[test]
    fn test_reset_block_allows_next_deep_link() {
        let queued = setup_router();
        install_naviapp();
        let handle = RouterHandle::current();
        handle.update(|state| {
            state.add_blocker(crate::Blocker::new_sync(|_, _| true));
        });
        current().lock().hub().push_url("naviapp://open/users/1");
        poll();
        queued.run_until_parked();
        assert!(handle.read().is_blocked());
        handle.update(RouterState::reset_block);

        current().lock().hub().push_url("naviapp://open/users/2");
        poll();
        assert!(
            matches!(
                current().lock().log().get().last().expect("record").status,
                DeepLinkStatus::Blocked
            ),
            "still armed blocker => blocked again"
        );
        // Settle the second navigation's blocker check: the URL lands in
        // the pending protocol again...
        queued.run_until_parked();
        assert!(handle.read().is_blocked());
        // ...and `proceed` releases it, ignoring the blocker.
        handle.update(RouterState::proceed);
        queued.run_until_parked();
        assert_eq!(handle.read().current_pathname(), "/users/2");
    }
}
