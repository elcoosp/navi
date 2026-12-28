# Navi Router Architecture

## Core (`navi-router-core`)

Pure routing logic with zero UI framework dependencies:
- `RouterCore` — state machine returning `NavigationEffect` enum
- `RouteTree` — O(log n) radix trie for path matching
- `History` — browser-style history stack
- `Blocker` — navigation guard
- `Location`, `Redirect`, `NotFound`, validation traits

## Runtime (`navi-router`)

Framework-agnostic runtime built on `navi-router-core`. No GUI framework is
named anywhere in the crate:
- `RouterState` / `RouterHandle` — navigation state, loader wiring
  (`rs-query`), blockers, scroll restoration; mutations flow through a
  shared handle installed per window.
- `RouterHost` — the seam between the router and the embedding runtime:
  `spawn` (UI-thread future execution) and `refresh` (repaint request).
- Components (`Link`, `Outlet`, `Awaited`, `SuspenseBoundary`,
  `ScrollRestoration`) render as `quoin_ui::Node` trees — plain data any
  quoin backend understands.

## Backends

Rendering seams are delegated to [quoin](https://github.com/elcoosp/quoin):
the same route table and components run unmodified on every backend quoin
ships (GPUI, Dioxus, Leptos, Xilem, Floem), selected by a quoin feature
flag. The `examples/` directory holds one thin host per framework around the
shared `examples/demo-core` shell.

## Writing an App

1. Install a `RouterProvider` with a `RouterHost` bound to your framework
   (see `examples/demo-core/src/host.rs`).
2. Poll the router's spawned futures if your runtime has no built-in
   foreground executor (the demo `LocalDriver` parks and polls them per
   render).
3. For `SpawnLoader` effects, run the loader on your async seam and call
   `RouterHandle::refresh` on completion.
4. Render the component `Node` trees through your quoin backend.
