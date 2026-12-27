//! Demonstrates the pluggable history backends (docs/BRAINSTORM.md §6.13).
//!
//! Run it on any native host — it needs no display server, which is exactly
//! the point of the default no-op backend:
//!
//! ```sh
//! cargo run -p history-navigation --example backends
//! ```
//!
//! Backend selection rules:
//!
//! - `History::new` picks the no-op [`InMemory`] backend on native targets
//!   and the real `window.history` [`Browser`] backend on wasm32 builds with
//!   the `wasm` feature — the same call site, the right storage per host.
//! - `History::with_backend` installs any [`HistoryBackend`] explicitly.

use history_navigation::{History, InMemory};

fn drive(history: &mut History<String>) -> Vec<String> {
    let mut visited = Vec::new();
    history.push("/users".to_string());
    history.push("/users/42".to_string());
    history.replace("/users/42?tab=details".to_string());
    visited.push(history.current().clone());
    let _moved_back = history.back();
    visited.push(history.current().clone());
    history.go(5); // clamps on the native backend
    visited.push(history.current().clone());
    visited
}

fn main() {
    // 1. The default: `History::new` selects the no-op `InMemory` backend on
    //    native hosts — headless-safe, zero side effects, fusable.
    let mut default_history = History::new("/".to_string());
    let default_visited = drive(&mut default_history);

    // 2. The explicit seam: the same ops through an installed backend.
    let mut explicit_history = History::with_backend(Box::new(InMemory::new("/".to_string())));
    let explicit_visited = drive(&mut explicit_history);

    println!("default (InMemory)  visited: {default_visited:?}");
    println!("explicit backend    visited: {explicit_visited:?}");
    assert_eq!(default_visited, explicit_visited, "seam parity");
    println!("seam parity: OK — the default and the explicitly installed");
    println!("backend serve identical semantics on native hosts.");
    println!();
    println!("On wasm32 with the `wasm` feature, `History::new` instead");
    println!("installs the `Browser` backend: every push/replace/go mirrors");
    println!("into window.history and popstate re-syncs the mirror.");
}
