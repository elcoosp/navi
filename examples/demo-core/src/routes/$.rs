//! Global splat (404) route.

use navi_macros::define_route;
use quoin_ui::{Node, StyleCmd};

fn not_found_node() -> Node {
    let mut page = Node::div()
        .styles([StyleCmd::FlexCol, StyleCmd::Gap(6.0), StyleCmd::Padding(12.0)])
        .child(Node::text("404 — not found"))
        .child(Node::text(
            "The splat route (`$.rs`) caught this URL. Fuzzy not-found mode renders the root layout around it.",
        ));
    // A loader-authored NotFound outcome (docs/feature-parity.md §1.2)
    // records its payload in `RouterState::not_found_data` before this page
    // renders; show it when present so the loader-outcome demo is visible.
    if let Some(data) = super::loader_outcome::recorded_not_found_data() {
        page = page.child(Node::text(format!(
            "Recorded not-found payload: {data}"
        )));
    }
    page.build()
}

define_route!(
    GlobalNotFoundRoute,
    path: "$",
    node: not_found_node,
);
