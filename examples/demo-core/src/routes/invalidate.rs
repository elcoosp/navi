//! Invalidate demo: a refetch affordance for the active loaders — the
//! `Navigator::invalidate` surface (docs/feature-parity.md, Gap Analysis
//! row "Navigator (programmatic nav)"). The button invalidates every
//! factory-bearing route of the current match: cache entries are marked
//! stale through rs-query and the loaders re-run, so the timestamp below
//! changes on every click.

use navi_macros::define_route;
use navi_router::components::Awaited;
use navi_router::Navigator;
use quoin_ui::{Node, StyleCmd};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// How many times the demo loader has run since process start.
static LOADER_RUNS: AtomicU64 = AtomicU64::new(0);

/// No path parameters.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct InvalidateParams {}

/// Data produced by the demo loader: the wall-clock fetch time and the
/// run number, so every invalidated refetch renders visibly fresh data.
#[derive(Clone, Debug)]
pub struct InvalidateData {
    /// Wall-clock unix-milliseconds when the loader produced data.
    pub fetched_at_ms: u64,
    /// 1-based count of loader runs.
    pub run: u64,
}

async fn load_invalidate(_params: InvalidateParams) -> Result<InvalidateData, String> {
    let run = LOADER_RUNS.fetch_add(1, Ordering::SeqCst) + 1;
    Ok(InvalidateData {
        fetched_at_ms: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or_default(),
        run,
    })
}

/// The row's noun on the demo surface: one call re-runs every active
/// loader of the matched chain.
fn invalidate_button() -> Node {
    Node::div()
        .styles([StyleCmd::Padding(6.0)])
        .child(Node::text("Invalidate & refetch active loaders"))
        .on_click(move |_ctx: &mut quoin_ui::NodeEventCtx| {
            let navigator = Navigator::new();
            navigator.invalidate();
        })
        .build()
}

fn invalidate_node() -> Node {
    Node::div()
        .styles([StyleCmd::FlexCol, StyleCmd::Gap(6.0), StyleCmd::Padding(12.0)])
        .child(Node::text("Invalidate demo (Navigator::invalidate)"))
        .child(
            Awaited::<InvalidateRoute>::new()
                .fallback(|| Node::text("Loading…"))
                .child(|data: InvalidateData| {
                    Node::text(format!(
                        "Fetched at {} ms since epoch (run #{})",
                        data.fetched_at_ms, data.run
                    ))
                })
                .build(),
        )
        .child(invalidate_button())
        .build()
}

define_route!(
    InvalidateRoute,
    path: "/invalidate",
    params: InvalidateParams,
    data: InvalidateData,
    loader: |params: InvalidateParams| async move { load_invalidate(params).await },
    node: invalidate_node,
);
