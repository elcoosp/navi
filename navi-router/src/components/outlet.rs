//! Route outlet: renders the registered component for the matched route.

use crate::RouterHandle;
use crate::state::NotFoundMode;
use navi_router_core::NOT_FOUND_ROOT_ID;
use quoin_ui::Node;
use rustc_hash::FxHashMap;
use std::sync::{Arc, LazyLock, Mutex};

use crate::state::RouterState;

type NodeConstructor = Arc<dyn Fn() -> Node + Send + Sync>;

static REGISTRY: LazyLock<Mutex<FxHashMap<String, NodeConstructor>>> =
    LazyLock::new(|| Mutex::new(FxHashMap::default()));

/// Register the node constructor rendered by an [`Outlet`] for a route id.
///
/// # Panics
/// Panics if the global route registry mutex is poisoned.
pub fn register_route_component<F>(route_id: &str, constructor: F)
where
    F: Fn() -> Node + Send + Sync + 'static,
{
    REGISTRY
        .lock()
        .expect("route registry lock")
        .insert(route_id.to_string(), Arc::new(constructor));
}

/// The registered constructor for `route_id`, if any.
///
/// # Panics
/// Panics if the route-component registry lock is poisoned.
#[must_use]
pub fn route_component(route_id: &str) -> Option<NodeConstructor> {
    REGISTRY
        .lock()
        .expect("route registry lock")
        .get(route_id)
        .cloned()
}

/// The dedicated not-found constructor selected by `not_found_mode` for an
/// attempted path. `Root` always renders the global dedicated 404;
/// `Fuzzy` probes path-prefix scopes longest-first (see
/// `navi_router_core::not_found_probe_ids`) and falls back to the root
/// component — the plan's "render the deepest matched layout's 404 outlet".
fn not_found_constructor_for(state: &RouterState, attempted_path: &str) -> Option<NodeConstructor> {
    match state.not_found_mode {
        NotFoundMode::Root => route_component(NOT_FOUND_ROOT_ID),
        NotFoundMode::Fuzzy => navi_router_core::not_found_probe_ids(attempted_path)
            .into_iter()
            .find_map(|id| route_component(&id)),
    }
}

#[derive(Clone, Copy)]
pub struct OutletDepth(pub usize);

/// Renders the matched route's component at the current nesting depth.
#[derive(Clone, Default)]
pub struct Outlet {
    children: Vec<Node>,
}

impl Outlet {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn child(mut self, child: impl Into<quoin_ui::NodeChild>) -> Self {
        self.children.push(child.into().0);
        self
    }

    /// Builds the outlet's node tree.
    #[must_use]
    pub fn build(self) -> Node {
        let Some(handle) = RouterHandle::try_current() else {
            log::error!("Outlet: RouterState not found");
            return Node::div()
                .styles([
                    quoin_ui::StyleCmd::SizeFull,
                    quoin_ui::StyleCmd::Flex,
                    quoin_ui::StyleCmd::FlexCol,
                ])
                .child("Router not initialized")
                .build();
        };

        let depth = {
            let state = handle.read();
            let window_key = state.window_key;
            navi_core::context::consume::<OutletDepth>(window_key).map_or(0, |d| d.0)
        };

        if depth > 20 {
            log::error!("Outlet depth {depth} exceeded limit - possible cycle in route tree");
            return Node::div()
                .styles([
                    quoin_ui::StyleCmd::SizeFull,
                    quoin_ui::StyleCmd::Flex,
                    quoin_ui::StyleCmd::FlexCol,
                ])
                .child("Error: Outlet depth limit exceeded")
                .build();
        }

        let state = handle.read();
        // A pending unmatched attempt (set by the not-found effect handler)
        // renders the mode-selected dedicated 404 in place of the stale
        // previous route: an unmatched navigation leaves `current_match`
        // untouched by contract, so the attempt is the only signal.
        if let Some(attempted) = state.not_found_attempt.clone() {
            let wrapper = Node::div().id("outlet-not-found-attempt").styles([
                quoin_ui::StyleCmd::SizeFull,
                quoin_ui::StyleCmd::Flex,
                quoin_ui::StyleCmd::FlexCol,
            ]);
            return match not_found_constructor_for(&state, &attempted) {
                Some(constructor) => wrapper.child(constructor()).build(),
                None => wrapper.child("404 Not Found").build(),
            };
        }
        let Some((_params, leaf_node)) = state.current_match.as_ref() else {
            log::warn!("Outlet: no matching route; rendering not-found fallback");
            // The attempted pathname wins over the current location: fuzzy
            // mode renders the scoped 404 for the path the user asked for,
            // even though an unmatched navigation is not committed.
            let attempted = state
                .not_found_attempt
                .clone()
                .unwrap_or_else(|| state.current_location().pathname);
            let wrapper = Node::div().id("outlet-not-found").styles([
                quoin_ui::StyleCmd::SizeFull,
                quoin_ui::StyleCmd::Flex,
                quoin_ui::StyleCmd::FlexCol,
            ]);
            return match not_found_constructor_for(&state, &attempted) {
                Some(constructor) => wrapper.child(constructor()).build(),
                None => wrapper.child("404 Not Found").build(),
            };
        };

        let leaf_node_id = leaf_node.id.clone();
        let ancestors = state.route_tree.ancestors(&leaf_node.id);
        if depth >= ancestors.len() {
            log::warn!("Outlet depth {depth} exceeds ancestors length");
            return Node::div()
                .styles([
                    quoin_ui::StyleCmd::SizeFull,
                    quoin_ui::StyleCmd::Flex,
                    quoin_ui::StyleCmd::FlexCol,
                ])
                .build();
        }
        let node = &ancestors[depth];
        let constructor = route_component(&node.id);

        // A matched node whose component was never registered renders the
        // mode-selected dedicated 404 for the current location.
        let not_found_constructor = if constructor.is_some() {
            None
        } else {
            not_found_constructor_for(&state, &state.current_location().pathname)
        };

        // The wrapper MUST fill the parent and act as a flex column.
        let mut wrapper = Node::div()
            .id(format!("outlet-{leaf_node_id}-{depth}"))
            .styles([
                quoin_ui::StyleCmd::SizeFull,
                quoin_ui::StyleCmd::Flex,
                quoin_ui::StyleCmd::FlexCol,
            ]);

        navi_core::context::provide(state.window_key, OutletDepth(depth + 1));

        if let Some(constructor) = constructor {
            wrapper = wrapper.child(constructor());
        } else if let Some(constructor) = not_found_constructor {
            wrapper = wrapper.child(constructor());
        } else {
            wrapper = wrapper.child("404 - Page not found");
        }

        wrapper = wrapper.children(self.children);
        wrapper.build()
    }
}
