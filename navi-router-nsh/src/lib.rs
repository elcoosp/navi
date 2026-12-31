//! Native Shell (NSH) adapter for `navi-router`.
//!
//! The router engine (`navi-router-core`) and its state seam (`navi-router`)
//! stay untouched: this crate binds `RouterHost` to NSH's engine thread and
//! reactive `Signal`, keeps one explicit [`NshRouter`] handle per surface
//! (no thread-local router), and renders native NSH components — the route
//! content is native NSH, never `quoin_ui::Node`.
//!
//! ```
//! use navi_router::{Location, RouteTree, RouterOptions};
//! use navi_router_nsh::{NshRouter, outlet, router_provider};
//! use nsh_core::prelude::*;
//!
//! fn app() -> AnyElement {
//!     let router = NshRouter::new(RouteTree::new(), Location::new("/"), RouterOptions::default());
//!     router.register("home", |ctx| text(ctx.pathname).into_element());
//!     router_provider(router, |router| outlet(router))
//! }
//! ```

pub mod components;
pub mod host;

#[cfg(feature = "nexum")]
pub mod deep_link;

pub use components::{error_boundary, link, outlet, router_provider, scroll_restoration};
pub use host::{NshRouter, RouteCtx, RouteView, RouteViews, nsh_host};
