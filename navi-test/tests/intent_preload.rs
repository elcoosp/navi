//! Hover-intent preload cancellation (docs/feature-parity.md §3.2,
//! gap-analysis row "Link component": "no `preload` on hover actually
//! cancels").
//!
//! The plan pins two behaviors that predate this suite:
//!
//! 1. arming a hover intent then departing the link **must cancel** the
//!    delayed preload (§3.2: "on mouse leave, drop the task to cancel");
//! 2. a committed navigation supersedes every armed intent — the pointer
//!    acted, so pending hover preloads are stale.
//!
//! The tests drive the real seams: `RouterState`'s armed-intent registry
//! (the state the `Link` hover handler arms and commits through) and
//! `RouterState::preload_location`, which runs the loader through the quoin
//! host spawn and rs-query exactly like a navigation loader.

use futures::executor::block_on;
use navi_router::state::LocalFuture;
use navi_router::{
    AnyData, LoaderMode, LoaderOutcome, LoaderState, Location, NavigateOptions, RouteNode,
    RoutePattern, RouteTree, RouterHandle, RouterHost,
};
use rs_query::{Query, QueryKey};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex, atomic::AtomicUsize, atomic::Ordering};

/// A `RouterHost` seam that queues spawned futures until drained — the
/// headless equivalent of the app render loop (same harness as
/// `tests/integration.rs`).
#[derive(Default)]
struct QueuedHost {
    queue: Mutex<Vec<LocalFuture>>,
    refresh_count: AtomicUsize,
}

impl QueuedHost {
    fn host(self: &Rc<Self>) -> RouterHost {
        let queue = Rc::clone(self);
        let refresh = Rc::clone(self);
        let spawn_queue = Rc::clone(&queue);
        let spawn = Rc::new(move |future: LocalFuture| {
            spawn_queue.queue.lock().expect("queue").push(future);
        });
        RouterHost {
            refresh: Rc::new(move || {
                refresh.refresh_count.fetch_add(1, Ordering::SeqCst);
            }),
            spawn,
        }
    }

    /// Runs every queued future to completion, including futures spawned
    /// while draining.
    fn run_until_parked(&self) {
        loop {
            let next = self.queue.lock().expect("queue").pop();
            match next {
                Some(future) => block_on(future),
                None => break,
            }
        }
    }
}

fn node(id: &str, pat: &str) -> RouteNode {
    RouteNode {
        id: id.to_string(),
        pattern: RoutePattern::parse(pat),
        parent: None,
        is_layout: false,
        is_index: false,
        has_loader: false,
        loader_stale_time: None,
        loader_gc_time: None,
        preload_stale_time: None,
        loader_mode: LoaderMode::Parallel,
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

/// A router whose `/posts` and `/about` routes carry loaders — two links
/// the pointer can move between.
fn setup_router() -> (Rc<QueuedHost>, RouterHandle) {
    let queued = Rc::new(QueuedHost::default());
    let mut tree = RouteTree::new();
    tree.add_route(node("home", "/"));
    let mut posts = node("posts", "/posts");
    posts.has_loader = true;
    tree.add_route(posts);
    let mut about = node("about", "/about");
    about.has_loader = true;
    tree.add_route(about);
    let handle = RouterHandle::new(
        Location::new("/"),
        navi_core::WindowKey(1),
        Arc::new(tree),
        queued.host(),
    );
    handle.install_current();
    handle.update(|state| {
        for route in ["posts", "about"] {
            let key = route.to_string();
            let payload = format!("{route} data");
            state.register_loader_factory(
                route,
                Arc::new(
                    move |_params: &HashMap<String, String>, _search: &serde_json::Value| {
                        let key = key.clone();
                        let payload = payload.clone();
                        Query::new(QueryKey::new("navi").with("route", key), move || {
                            let payload = payload.clone();
                            async move { Ok(LoaderOutcome::Data(AnyData::new(payload))) }
                        })
                    },
                ),
            );
        }
    });
    (queued, handle)
}

/// §3.2 happy path stays intact: arming then committing (the delay elapsed
/// with the pointer still over the link) runs the loader through the real
/// preload path.
#[test]
fn arm_then_commit_preloads_the_href() {
    let (queued, handle) = setup_router();
    let generation = handle.update(|state| state.arm_intent_preload("/posts"));
    let target = Location::new("/posts");
    let committed =
        handle.update(|state| state.commit_intent_preload("/posts", generation, &target));
    assert!(committed, "an armed, un-cancelled intent commits");
    queued.run_until_parked();
    assert_eq!(
        handle.read().loader_status_for_route("posts"),
        LoaderState::Ready,
        "the committed preload ran the loader to data"
    );
}

/// THE acceptance test (§3.2: "on mouse leave, drop the task to cancel"):
/// a cancelled intent never preloads, leaves no residue (the href can be
/// re-armed with a fresh generation — the old registry poisoned the slot at
/// arm time), and the cancel is observable as `false` from the commit.
#[test]
fn cancel_before_commit_never_preloads_and_allows_rearm() {
    let (queued, handle) = setup_router();
    let generation = handle.update(|state| state.arm_intent_preload("/posts"));
    assert!(
        handle.update(|state| state.cancel_intent_preload("/posts")),
        "cancelling an armed intent reports it"
    );
    let target = Location::new("/posts");
    let committed =
        handle.update(|state| state.commit_intent_preload("/posts", generation, &target));
    assert!(
        !committed,
        "a cancelled intent must not fire the delayed preload"
    );
    assert_eq!(
        handle.read().loader_status_for_route("posts"),
        LoaderState::Idle,
        "no loader run was spawned for the cancelled intent"
    );
    // No residue: the departed hover may re-arm with a fresh generation.
    let re_generation = handle.update(|state| state.arm_intent_preload("/posts"));
    assert_ne!(
        re_generation, generation,
        "re-arming after a cancel issues a new generation"
    );
    assert!(
        handle.update(|state| state.commit_intent_preload("/posts", re_generation, &target)),
        "the fresh intent commits"
    );
    queued.run_until_parked();
    assert_eq!(
        handle.read().loader_status_for_route("posts"),
        LoaderState::Ready
    );
}

/// The pointer can hover only one link at a time: when a second link's
/// hover arms, the departed link's armed intent is cancelled (§3.2's
/// mouse-leave signal, delivered by the next link's arm).
#[test]
fn arming_another_href_supersedes_the_departed_one() {
    let (queued, handle) = setup_router();
    let generation = handle.update(|state| state.arm_intent_preload("/posts"));
    // The pointer moves from `/posts` onto `/about`: that link's arm.
    let _ = handle.update(|state| state.arm_intent_preload("/about"));
    let target = Location::new("/posts");
    assert!(
        !handle.update(|state| state.commit_intent_preload("/posts", generation, &target)),
        "the departed link's intent was cancelled by the other arm"
    );
    assert_eq!(
        handle.read().loader_status_for_route("posts"),
        LoaderState::Idle,
        "no loader ran for the departed intent"
    );
    queued.run_until_parked();
}

/// Repeat mouse moves over one link must not restart the delay: the armed
/// generation is stable, so exactly one commit succeeds.
#[test]
fn repeat_arms_stabilize_the_generation() {
    let (_queued, handle) = setup_router();
    let gen1 = handle.update(|state| state.arm_intent_preload("/posts"));
    let gen2 = handle.update(|state| state.arm_intent_preload("/posts"));
    assert_eq!(gen1, gen2, "re-hovering the armed link keeps one intent");
    let target = Location::new("/posts");
    assert!(handle.update(|state| state.commit_intent_preload("/posts", gen1, &target)));
    assert!(
        !handle.update(|state| state.commit_intent_preload("/posts", gen2, &target)),
        "the armed entry is consumed by the first commit"
    );
}

/// A committed navigation supersedes every armed intent: the pointer acted,
/// pending hover preloads are stale.
#[test]
fn committed_navigation_cancels_armed_intents() {
    let (queued, handle) = setup_router();
    let generation = handle.update(|state| state.arm_intent_preload("/posts"));
    handle.update(|state| {
        state.navigate(Location::new("/about"), &NavigateOptions::default());
    });
    queued.run_until_parked();
    let target = Location::new("/posts");
    assert!(
        !handle.update(|state| state.commit_intent_preload("/posts", generation, &target)),
        "navigation drains armed intents"
    );
}

/// The bulk drain reports how many intents it released (the knob for hosts
/// that observe a real pointer-leave, e.g. adapters with hover callbacks).
#[test]
fn draining_armed_intents_reports_the_count() {
    let (_queued, handle) = setup_router();
    handle.update(|state| {
        // Two distinct hrefs; the /about arm supersedes the /posts arm, so
        // exactly one intent is armed at drain time.
        state.arm_intent_preload("/posts");
        state.arm_intent_preload("/about");
    });
    let drained = handle.update(navi_router::RouterState::cancel_armed_intent_preloads);
    assert_eq!(drained, 1, "one armed href remained");
    // A drained href re-arms cleanly and commits like any fresh intent.
    let target = Location::new("/posts");
    let armed = handle.update(|state| state.arm_intent_preload("/posts"));
    assert!(
        handle.update(|state| state.commit_intent_preload("/posts", armed, &target)),
        "post-drain re-arm commits"
    );
    assert!(
        !handle.update(|state| state.cancel_intent_preload("/posts")),
        "the committed intent left nothing to cancel"
    );
}
