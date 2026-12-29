//! Waterfall child: the row's noun on the demo surface
//! (docs/feature-parity.md, Gap Analysis row "Parallel / waterfall loader
//! control"). The `loader_mode: Waterfall` key defers this route's run
//! behind the nearest loader-bearing ancestor — the 400 ms layout loader
//! above — instead of starting at commit time; the timestamps it renders
//! prove the ordering (the child starts after the layout resolved).

use navi_macros::define_route;
use quoin_ui::{Node, StyleCmd};
use serde::{Deserialize, Serialize};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// No path parameters.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct WfItemParams {}

/// Data produced by the child loader.
#[derive(Clone, Debug)]
pub struct WfItemData {
    /// Wall-clock unix-ms when the child loader started — later than the
    /// layout loader's `resolved_at_ms` under waterfall scheduling.
    pub started_at_ms: u64,
    /// Wall-clock unix-ms when the child loader resolved.
    pub resolved_at_ms: u64,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or_default()
}

async fn load_wf_item(_params: WfItemParams) -> Result<WfItemData, String> {
    let started_at_ms = now_ms();
    navi_router::sleep(Duration::from_millis(150)).await;
    Ok(WfItemData {
        started_at_ms,
        resolved_at_ms: now_ms(),
    })
}

fn wf_item_node() -> Node {
    Node::div()
        .styles([StyleCmd::FlexCol, StyleCmd::Gap(6.0), StyleCmd::Padding(12.0)])
        .child(Node::text(
            "Waterfall child (loader starts after the layout resolved)",
        ))
        .build()
}

define_route!(
    WfItemRoute,
    path: "/wf/item",
    params: WfItemParams,
    data: WfItemData,
    loader: |params: WfItemParams| async move { load_wf_item(params).await },
    // Gap row "Parallel / waterfall loader control": this route opts out
    // of the commit-time parallel batch — its run starts when the /wf
    // layout loader has resolved.
    loader_mode: navi_router::LoaderMode::Waterfall,
    node: wf_item_node,
);
