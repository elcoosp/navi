// Re-export all core types for backward compatibility
pub use navi_router_core::{
    Blocker, BlockerDecision, BlockerId, History, LoaderMode, Location, MatchResult, NavOp,
    NavigateOptions, NavigationEffect, NotFound, PlannedLoaderStart, Redirect, RouteNode,
    RoutePattern, RouteTree, RouteTreeError, RouterCore, ScrollIntoViewOptions, Segment,
    ValidateSearch, ValidationError, ValidationResult, ViewTransitionOptions, not_found, redirect,
};

// Nested search-param helpers, gated on the `nested-search` feature.
#[cfg(feature = "nested-search")]
pub use navi_router_core::location::{parse_query_nested, query_to_string};

// Re-export route_tree items that are used via path in macros / route files
pub mod route_tree {
    pub use navi_router_core::route_tree::BeforeLoadFn;
    pub use navi_router_core::route_tree::{
        BeforeLoadContext, BeforeLoadResult, LoaderMode, RouteContextArgs, RouteNode, RoutePattern,
        RouteTree, Segment,
    };
}

// Re-export commonly used items at crate root too
pub use navi_router_core::route_tree::{BeforeLoadContext, BeforeLoadResult, RouteContextArgs};

// Dedicated not-found component registry scheme (see `NotFoundMode`):
// the codegen generator registers `$.rs` components under these ids and the
// outlet probes them when a not-found state must render.
pub use navi_router_core::{NOT_FOUND_ROOT_ID, not_found_probe_ids, not_found_registry_id};

// quoin re-exports: the framework-agnostic runtime seam navi builds on.
pub use quoin_core::sleep;

// Adapter-specific modules and types
// The quoin `Node` components read the thread-current router
// (`RouterHandle::try_current`); native adapters with an explicit handle per surface can turn
// `thread-local` off; the NSH glue lives in `navi-nsh`.
#[cfg(feature = "thread-local")]
pub mod components;
pub mod event_bus;
pub mod navigator;
pub mod state;

// Deep-link integration (nexum), gated on the `nexum` feature.
#[cfg(feature = "nexum")]
pub mod deep_link;

#[cfg(feature = "thread-local")]
pub use components::{
    Awaited, ErrorBoundary, Link, Outlet, PreloadType, RouterProvider, ScrollRestoration,
    SuspenseBoundary, register_route_component,
};
pub use navigator::Navigator;
pub use state::{
    AnyData, IntoLoaderOutcome, LoaderError, LoaderOutcome, LoaderState, NOT_FOUND_PATH,
    NotFoundMode, RouteDef, RouterEvent, RouterHandle, RouterHost, RouterOptions, RouterState,
};
