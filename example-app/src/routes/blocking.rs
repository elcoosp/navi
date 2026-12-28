use gpui::{App, IntoElement, ParentElement, RenderOnce, Window, div};
use navi_macros::define_route;
use navi_router::{Blocker, BlockerDecision, RouterHandle};
use std::sync::atomic::{AtomicBool, Ordering};

static BLOCKER_ADDED: AtomicBool = AtomicBool::new(false);

define_route!(
    BlockingRoute,
    path: "/blocking",
    component: BlockingPage,
);

#[derive(Clone, IntoElement)]
struct BlockingPage;

impl RenderOnce for BlockingPage {
    fn render(self, _: &mut Window, _cx: &mut App) -> impl IntoElement {
        if !BLOCKER_ADDED.swap(true, Ordering::SeqCst) {
            // Decision-carrying blocker (docs/feature-parity.md, "Navigation
            // guards / blockers" row): the predicate returns a
            // `BlockerDecision` with a custom message the router surfaces
            // until the next commit (see the devtools State tab banner).
            let blocker = Blocker::new_decision(|_, _| async move {
                BlockerDecision::block().with_message("You have unsaved changes")
            });
            let handle = RouterHandle::current();
            handle.update(|state| {
                state.add_blocker(blocker);
            });
            handle.refresh();
        }

        // The current message from the most recent blocking decision, shown
        // in place so the demo is self-evident without opening devtools.
        let message = RouterHandle::current()
            .read()
            .current_blocker_message()
            .map(str::to_string);

        div()
            .child("This page blocks navigation")
            .child("Try navigating away - you'll be blocked")
            .children(message.map(|message| {
                div().child(format!("Blocked with message: \"{message}\""))
            }))
    }
}
