//! Waterfall layout: the parent loader of the loader-mode demo
//! (docs/feature-parity.md, Gap Analysis row "Parallel / waterfall loader
//! control"). It resolves after 400 ms; the child route (`wf/item.rs`)
//! opts into `LoaderMode::Waterfall`, so its run starts only after this
//! one resolved — instead of joining the commit-time parallel batch.

use navi_macros::define_route;
use navi_router::components::Outlet;
use quoin_ui::{Node, StyleCmd};
use serde::{Deserialize, Serialize};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// No path parameters.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct WfParams {}

/// Data produced by the layout loader.
#[derive(Clone, Debug)]
pub struct WfLayoutData {
    /// Wall-clock unix-ms when the layout loader resolved.
    pub resolved_at_ms: u64,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or_default()
}

async fn load_wf_layout(_params: WfParams) -> Result<WfLayoutData, String> {
    navi_router::sleep(Duration::from_millis(400)).await;
    Ok(WfLayoutData {
        resolved_at_ms: now_ms(),
    })
}

fn wf_layout_node() -> Node {
    Node::div()
        .styles([StyleCmd::FlexCol, StyleCmd::Gap(6.0), StyleCmd::Padding(12.0)])
        .child(Node::text("Waterfall layout (parent loader, 400 ms)"))
        .child(Node::text(
            "The child route opts into LoaderMode::Waterfall: its loader starts only after this one resolved.",
        ))
        .child(Outlet::new().build())
        .build()
}

define_route!(
    WfRoute,
    path: "/wf",
    is_layout: true,
    params: WfParams,
    data: WfLayoutData,
    loader: |params: WfParams| async move { load_wf_layout(params).await },
    node: wf_layout_node,
);
