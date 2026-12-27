//! Error-boundary demo: a loader that fails on the first run, rendered
//! through `ErrorBoundary` with a retry button that recovers it.

use navi_macros::define_route;
use navi_router::components::{Awaited, ErrorBoundary};
use navi_router::RouterHandle;
use quoin_ui::{Node, StyleCmd};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};

/// Flipped to `true` by the retry button, simulating the endpoint coming
/// back up.
static ENDPOINT_HEALTHY: AtomicBool = AtomicBool::new(false);

/// No path parameters.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ErrorDemoParams {}

async fn load_error_demo(_params: ErrorDemoParams) -> Result<String, String> {
    navi_router::sleep(std::time::Duration::from_millis(150)).await;
    if ENDPOINT_HEALTHY.load(Ordering::SeqCst) {
        Ok("Recovered payload from the demo endpoint".to_string())
    } else {
        Err("boom: the demo endpoint is down".to_string())
    }
}

/// Retry affordance inside the error slot: flips the simulated endpoint
/// health, then re-runs the errored chain loader through the router.
fn retry_button() -> Node {
    Node::div()
        .styles([StyleCmd::Padding(6.0)])
        .child(Node::text("Retry loader"))
        .on_click(move |_ctx: &mut quoin_ui::NodeEventCtx| {
            ENDPOINT_HEALTHY.store(true, Ordering::SeqCst);
            if let Some(handle) = RouterHandle::try_current() {
                handle.update(|state| {
                    state.retry_errored_loaders();
                });
                handle.refresh();
            }
        })
        .build()
}

fn error_demo_node() -> Node {
    Node::div()
        .styles([StyleCmd::FlexCol, StyleCmd::Gap(6.0), StyleCmd::Padding(12.0)])
        .child(Node::text("Error boundary demo (first load fails)"))
        .child(
            ErrorBoundary::new(
                // Healthy chain: the route's own awaited data.
                || {
                    Node::div()
                        .child(
                            Awaited::<ErrorDemoRoute>::new()
                                .fallback(|| Node::text("Loading…"))
                                .child(|data: String| Node::text(data))
                                .build(),
                        )
                        .build()
                },
                // Failed chain loader: the boundary slot with a reset path.
                |err| {
                    Node::div()
                        .styles([StyleCmd::FlexCol, StyleCmd::Gap(6.0)])
                        .child(Node::text(format!(
                            "Loader failed on {} — {}",
                            err.route_id, err.message
                        )))
                        .child(retry_button())
                        .build()
                },
            )
            .build(),
        )
        .build()
}

define_route!(
    ErrorDemoRoute,
    path: "/error_demo",
    params: ErrorDemoParams,
    data: String,
    loader: |params: ErrorDemoParams| async move { load_error_demo(params).await },
    node: error_demo_node,
);
