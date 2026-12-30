//! Navi router devtools — framework-agnostic panel built on quoin's
//! `Node` UI contract. The host application renders the model through a
//! quoin adapter (the example app uses `quoin-ui-gpui`).

#[cfg(feature = "nexum")]
pub mod deep_link_viewer;
pub mod devtools;
pub mod json_tree;
pub mod timeline;

pub use devtools::{
    DevtoolsModel, DevtoolsTab, EventColors, EventDetail, EventDisplay, RouterEventType,
    SharedModel, ids,
};
