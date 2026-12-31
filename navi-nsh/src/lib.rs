//! Native Shell (NSH) glue for `navi-router`.
//!
//! The router engine (`navi-router-core`), its state seam (`navi-router`) and
//! the quoin `Node` components (`RouterProvider`, `Outlet`, `Link`,
//! `ScrollRestoration`, `SuspenseBoundary`, `ErrorBoundary`) stay
//! framework-agnostic and are reused unchanged. This crate only holds what
//! is genuinely NSH-specific and not rendering:
//!
//! * the [`RouterHost`](navi_router::RouterHost) binding — tasks on the NSH
//!   engine thread under the surface's `Owner`, refresh through a quoin
//!   `NshSignal` ([`nsh_host`]);
//! * one explicit [`NshRouter`] handle per surface (host, navigation
//!   helpers, current location);
//! * interception of the OS back request ([`intercept_os_back`]);
//! * address publication through `set_app_url_with`;
//! * deep-link intake with the `nexum` feature ([`deep_link`]).
//!
//! Rendering a `navi_router` `Node` tree into `nsh_core` elements is the job
//! of the quoin adapter (`quoin-ui-nsh`), not of this crate: it contains no
//! `nsh_core` elements. Build the tree with [`NshRouter::provider_node`] and
//! hand it to your quoin renderer.
//!
//! ```
//! use navi_router::{Location, RouteTree, RouterOptions};
//! use navi_nsh::NshRouter;
//!
//! fn surface(tree: RouteTree) {
//!     let router = NshRouter::new(tree, Location::new("/"), RouterOptions::default());
//!     router.intercept_os_back();
//!     // `router.provider_node(|| navi_router::components::Outlet::new().build())`
//!     // is a `quoin_ui::Node` tree the quoin NSH renderer materializes.
//!     let _node = router.provider_node(|| navi_router::components::Outlet::new().build());
//! }
//! ```

pub mod host;

#[cfg(feature = "nexum")]
pub mod deep_link;

pub use host::{NshRouter, address_of, intercept_os_back, nsh_host};
