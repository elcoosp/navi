//! `navi-router-core` is the framework-agnostic heart of the Navi router:
//! route patterns, the matching trie, history, navigation effects, blockers,
//! redirects and search-param validation. It deliberately has no GPUI
//! dependency so it can be tested and reused headlessly.

pub mod blocker;
pub mod core;
pub mod history;
pub mod location;
pub mod redirect;
pub mod route_tree;
pub mod state_types;
pub mod validation;

pub use blocker::{Blocker, BlockerDecision, BlockerId};
pub use core::{NavOp, NavigationEffect, RouterCore};
pub use history::History;
pub use location::{Location, NavigateOptions, ScrollIntoViewOptions, ViewTransitionOptions};
pub use redirect::{NotFound, Redirect, not_found, redirect};
pub use route_tree::{
    BeforeLoadContext, BeforeLoadResult, LoaderMode, MatchResult, PlannedLoaderStart,
    RouteContextArgs, RouteNode, RoutePattern, RouteTree, RouteTreeError, Segment,
};
pub use state_types::AnyData;
pub use validation::{ValidateSearch, ValidationError, ValidationResult};

/// Registry id under which the global dedicated not-found component is
/// registered (a root `$.rs` route). The outlet renders it for
/// `NotFoundMode::Root` and as the fuzzy fallback.
pub const NOT_FOUND_ROOT_ID: &str = "__not_found_root__";

/// Registry id for the dedicated not-found component scoped to a splat
/// pattern: `/$` (or `/*`) yields [`NOT_FOUND_ROOT_ID`], `/users/$` yields
/// `__not_found_users`. Shared by the codegen generator (registration) and
/// the outlet (probe) so both sides agree on the id scheme.
#[must_use]
pub fn not_found_registry_id(splat_pattern: &str) -> String {
    let trimmed = splat_pattern.trim_matches('/');
    let prefix = trimmed
        .strip_suffix('$')
        .or_else(|| trimmed.strip_suffix('*'))
        .unwrap_or(trimmed)
        .trim_end_matches('/');
    if prefix.is_empty() {
        NOT_FOUND_ROOT_ID.to_string()
    } else {
        format!("__not_found_{prefix}")
    }
}

/// Scope-probe ids for an attempted path, longest path prefix first, ending
/// with the root fallback. The outlet tries each in order until a registered
/// dedicated not-found component is found.
#[must_use]
pub fn not_found_probe_ids(path: &str) -> Vec<String> {
    let trimmed = path.trim_matches('/');
    let mut ids = Vec::new();
    if !trimmed.is_empty() {
        let segments: Vec<&str> = trimmed.split('/').filter(|s| !s.is_empty()).collect();
        for take in (1..=segments.len()).rev() {
            ids.push(format!("__not_found_{}", segments[..take].join("/")));
        }
    }
    ids.push(NOT_FOUND_ROOT_ID.to_string());
    ids
}

#[cfg(test)]
mod not_found_id_tests {
    use super::{NOT_FOUND_ROOT_ID, not_found_probe_ids, not_found_registry_id};

    #[test]
    fn test_not_found_registry_id_mapping() {
        assert_eq!(not_found_registry_id("/*"), NOT_FOUND_ROOT_ID);
        assert_eq!(not_found_registry_id("/$"), NOT_FOUND_ROOT_ID);
        assert_eq!(not_found_registry_id("/users/$"), "__not_found_users");
        assert_eq!(not_found_registry_id("/users/*"), "__not_found_users");
        assert_eq!(
            not_found_registry_id("/docs/deep/$"),
            "__not_found_docs/deep"
        );
    }

    #[test]
    fn test_not_found_probe_ids_longest_prefix_first() {
        // The full-length prefix is probed too: a component-less layout
        // matched at exactly `/users/xyz` registers under that scope.
        assert_eq!(
            not_found_probe_ids("/users/xyz"),
            vec![
                "__not_found_users/xyz".to_string(),
                "__not_found_users".to_string(),
                NOT_FOUND_ROOT_ID.to_string()
            ]
        );
        assert_eq!(
            not_found_probe_ids("/docs/deep/xyz"),
            vec![
                "__not_found_docs/deep/xyz".to_string(),
                "__not_found_docs/deep".to_string(),
                "__not_found_docs".to_string(),
                NOT_FOUND_ROOT_ID.to_string()
            ]
        );
        // The root path probes only the root fallback.
        assert_eq!(
            not_found_probe_ids("/"),
            vec![NOT_FOUND_ROOT_ID.to_string()]
        );
    }
}
