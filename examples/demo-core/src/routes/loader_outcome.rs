//! Loader-outcome demo: a `define_route!` loader that authors runtime
//! outcomes (docs/feature-parity.md §1.2). The generated factory pipes the
//! awaited value through `IntoLoaderOutcome`, so a loader returns
//! `LoaderOutcome::Data` for a normal payload — or `LoaderOutcome::NotFound`
//! to record `not_found_data` and land on the 404 route, or
//! `LoaderOutcome::Redirect` to re-navigate (covered by the headless suite
//! in `navi-test`).
//!
//! The "Load missing payload" button flips the flag the loader reads, then
//! re-runs it through `Navigator::invalidate`; the run returns a NotFound
//! outcome (consuming the flag) and the splat 404 page renders the recorded
//! payload. The next run finds the payload again.

use navi_macros::define_route;
use navi_router::components::Awaited;
use navi_router::{LoaderOutcome, Navigator, RouterHandle, not_found};
use quoin_ui::{Node, NodeEventCtx, StyleCmd};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};

/// When set, the next loader run authors a NotFound outcome instead of
/// data; the run consumes it, so the demo recovers on the following load.
static MISSING: AtomicBool = AtomicBool::new(false);

/// No path parameters.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LoaderOutcomeParams {}

async fn load_outcome(_params: LoaderOutcomeParams) -> LoaderOutcome<String> {
    navi_router::sleep(std::time::Duration::from_millis(120)).await;
    if MISSING.swap(false, Ordering::SeqCst) {
        LoaderOutcome::NotFound(
            not_found()
                .with_route_id("LoaderOutcomeRoute")
                .with_data(serde_json::json!({
                    "reason": "the demo endpoint reported the record missing",
                })),
        )
    } else {
        LoaderOutcome::Data("found payload from the demo endpoint".to_string())
    }
}

/// One demo button: arms the flag, then re-runs the active loader.
fn outcome_button(label: &str, missing: bool) -> Node {
    let label = label.to_string();
    Node::div()
        .styles([StyleCmd::Padding(6.0)])
        .child(Node::text(label))
        .on_click(move |_ctx: &mut NodeEventCtx| {
            MISSING.store(missing, Ordering::SeqCst);
            let navigator = Navigator::new();
            navigator.invalidate();
        })
        .build()
}

fn loader_outcome_node() -> Node {
    Node::div()
        .styles([StyleCmd::FlexCol, StyleCmd::Gap(6.0), StyleCmd::Padding(12.0)])
        .child(Node::text("Loader outcome demo (define_route! §1.2)"))
        .child(
            Awaited::<LoaderOutcomeRoute>::new()
                .fallback(|| Node::text("Loading…"))
                .child(|data: String| Node::text(data))
                .build(),
        )
        .child(outcome_button("Load found payload", false))
        .child(outcome_button("Load missing payload (404 outcome)", true))
        .build()
}

define_route!(
    LoaderOutcomeRoute,
    path: "/loader_outcome",
    params: LoaderOutcomeParams,
    data: String,
    loader: |params: LoaderOutcomeParams| async move { load_outcome(params).await },
    node: loader_outcome_node,
);

/// Reads the payload the not-found outcome recorded (rendered by the
/// splat 404 page next to its regular copy).
pub fn recorded_not_found_data() -> Option<serde_json::Value> {
    RouterHandle::try_current().and_then(|handle| handle.read().not_found_data.clone())
}
