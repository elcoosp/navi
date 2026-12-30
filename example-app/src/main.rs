use gpui::{
    App, AppContext, Bounds, Context, IntoElement, ParentElement, Render, Styled, TaskExt, Window,
    WindowBounds, WindowOptions, div, px, size,
};
use gpui_kit::assets::Assets;
use navi_core::WindowKey;
use navi_devtools::{DevtoolsModel, SharedModel};
use navi_router::{
    Location, NotFoundMode, RouterHost, RouterOptions, RouterProvider, components::Outlet,
};
use quoin_ui_gpui::{NodeElement, NodeRenderer};
use send_wrapper::SendWrapper;
use std::cell::RefCell;
use std::rc::Rc;

mod route_tree {
    include!("route_tree.gen.rs");
}
pub mod tour;

use route_tree::build_route_tree;

/// The application root: the framework-agnostic router tree plus the
/// devtools panel, both rendered through quoin's GPUI adapter.
struct AppView {
    provider: RouterProvider,
    devtools: SharedModel,
    renderer: NodeRenderer,
}

impl Render for AppView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Deep-link consumer tick (nexum-plan.md Chunk 1): called once per
        // render next to the host's driver polling; drains the hub and
        // every bridged handle into the router and the attempt log the
        // devtools viewer reads.
        #[cfg(feature = "nexum")]
        navi_router::deep_link::poll();

        // Bind the devtools keybindings once per app.
        self.renderer
            .ensure_keybindings(cx, &self.devtools.borrow().keybindings());

        // Router tree (framework-agnostic Node) around the outlet. The
        // outlet tree is built lazily by the provider (after it resets the
        // outlet depth), mirroring the classic provider render order.
        let router_node = self
            .provider
            .clone()
            .child(|| Outlet::new().build())
            .build();

        // Devtools panel (framework-agnostic Node) through the renderer.
        let viewport_size = window.viewport_size();
        let viewport = (viewport_size.width.as_f32(), viewport_size.height.as_f32());
        let focus = self.devtools.borrow_mut().take_focus_request();
        let inputs = self.renderer.input_values(cx);
        let devtools_node = DevtoolsModel::render(&self.devtools, &inputs, viewport);
        let devtools_element = self
            .renderer
            .render(&devtools_node, focus.as_deref(), window, cx);

        // Dialog, sheet and notification layers are mounted by the kit's
        // Root itself in the post-restructure stack; the app view renders
        // only its own content.
        div()
            .size_full()
            .relative()
            .child(NodeElement(router_node))
            .child(devtools_element)
    }
}

fn main() {
    env_logger::init();

    gpui_kit::application()
        .with_assets(Assets)
        .run(|cx: &mut App| {
            cx.init_colors();
            gpui_kit::init(cx);

            // `build_route_tree` structurally validates the tree it
            // returns (unknown parents, parent cycles, same-kind duplicate
            // patterns) and fails fast with an actionable message, so the
            // old ad-hoc ancestor-depth warning loop is unnecessary here.
            let tree = build_route_tree();

            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                        None,
                        size(px(900.0), px(700.0)),
                        cx,
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| {
                    let window_key = WindowKey(window.window_handle().window_id().as_u64());

                    // Router host seam: UI-thread spawn + repaint through a
                    // clonable AsyncApp handle. Both hooks run on the main
                    // thread (GPUI's threading model), so the handle is
                    // wrapped for the `Rc`-based seam via `SendWrapper`.
                    let async_cx = SendWrapper::new(cx.to_async());
                    let async_cx_spawn = async_cx.clone();
                    let host = RouterHost {
                        refresh: Rc::new(move || {
                            let cx = async_cx.clone();
                            cx.spawn(async move |cx| {
                                cx.update(gpui::App::refresh_windows);
                            })
                            .detach();
                        }),
                        spawn: Rc::new(move |future| {
                            let cx = async_cx_spawn.clone();
                            cx.spawn(async move |_| {
                                future.await;
                            })
                            .detach();
                        }),
                    };

                    let initial = Location::new("/");
                    let provider = RouterProvider::install_with_options(
                        initial,
                        window_key,
                        tree,
                        RouterOptions {
                            default_pending_ms: 500,
                            default_pending_min_ms: 200,
                            not_found_mode: NotFoundMode::Fuzzy,
                        },
                        host.clone(),
                    );

                    route_tree::register_routes();

                    // Deep-link showcase (nexum-plan.md Chunk 1 Task 3):
                    // install the integration for the demo `naviapp`
                    // scheme (matches `package.metadata.bundle`
                    // `osx_url_schemes`), hand over cold-start URLs found
                    // on the command line (`cargo run -p example-app
                    // --features nexum -- naviapp://settings`), then let
                    // the per-render `poll()` drain the hub.
                    #[cfg(feature = "nexum")]
                    {
                        let config = navi_router::deep_link::Config::new(["naviapp"]);
                        match navi_router::deep_link::install(config) {
                            Ok(_deep_links) => {
                                navi_router::deep_link::push_launch_urls(std::env::args());
                            }
                            Err(error) => {
                                eprintln!("deep-link install failed: {error}");
                            }
                        }
                    }

                    let handle = provider.handle();
                    let query_client = handle.read().query_client.clone();

                    let devtools: SharedModel = Rc::new(RefCell::new(DevtoolsModel::new(
                        query_client,
                        Rc::new(move || (host.refresh)()),
                    )));

                    let root_view = cx.new(|_cx| AppView {
                        provider: RouterProvider::from_handle(&handle),
                        devtools: devtools.clone(),
                        renderer: NodeRenderer::new(),
                    });

                    handle.update(|state| {
                        state.set_root_view(root_view.entity_id().as_u64());
                    });

                    // Screenshot tour (see `tour.rs`): active only when the
                    // environment asks for it, so normal runs are unaffected.
                    if let Ok(dir) = std::env::var("NAVI_TOUR_DIR") {
                        cx.set_global(tour::TourGlobal {
                            devtools: devtools.clone(),
                        });
                        let dir = dir.clone();
                        cx.spawn(move |cx: &mut gpui::AsyncApp| {
                            let dir = dir.clone();
                            let cx = cx.clone();
                            async move { tour::run_tour(cx, dir.into()).await }
                        })
                        .detach();
                    }

                    root_view
                },
            )
            // gpui-kit opens windows asynchronously: the returned task
            // resolves once the window is open; log failures instead of
            // dropping the result silently.
            .detach_and_log_err(cx);

            cx.activate(true);
        });
}

// ----------------------------------------------------------------------------
// End-to-end scroll restoration (plan Phase 6)
// ----------------------------------------------------------------------------
// Acceptance criteria pinned from docs/feature-parity.md:
// * Phase 6 route table: `routes/scroll.rs | /scroll | real ScrollRestoration
//   with ScrollHandle` — the demo must actually save and restore.
// * Phase 6 root-layout update: "Include ScrollRestoration with the main
//   scroll handle" — the mount lives in `routes/__root.rs`, bound to the
//   adapter's shared handle for `navi-root-scroll`.
// * §3.4: "On route leave: read scroll_handle.offset() and save … On route
//   enter: if a saved position exists, call scroll_handle.set_offset(y)".
//
// The test drives the REAL seam: a real gpui test window renders the real
// provider/Outlet tree, the quoin adapter materializes `Link`/`Outlet`/
// `ScrollRestoration` nodes, a real wheel event scrolls the demo container
// through the adapter's shared scroll handle, and the router's scroll store
// carries the offset across a leave/enter navigation.
#[cfg(test)]
mod scroll_restoration_e2e {
    use super::route_tree;
    use gpui::{
        Context, IntoElement, ParentElement, Render, ScrollDelta, ScrollEvent, Styled,
        TestAppContext, VisualTestContext, Window, div, point, px, size,
    };
    use navi_core::WindowKey;
    use navi_router::{
        Location, Navigator, NotFoundMode, RouterHandle, RouterHost, RouterOptions, RouterProvider,
        components::Outlet, state::ScrollPositions,
    };
    use quoin_ui_gpui::{NodeElement, shared_scroll_handle};
    use std::rc::Rc;

    /// The app view under test: the real provider + `Outlet` render path
    /// (the `AppView` root minus the devtools panel, which these scenarios
    /// do not exercise).
    struct RouterOnlyView {
        provider: RouterProvider,
    }

    impl Render for RouterOnlyView {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let router_node = self
                .provider
                .clone()
                .child(|| Outlet::new().build())
                .build();
            div().size_full().child(NodeElement(router_node))
        }
    }

    /// Test host seam: `/scroll` runs no loaders, so spawned futures are
    /// parked (a queued host with no drain) and refreshes are explicit
    /// `window.draw` calls below.
    fn parked_host() -> RouterHost {
        RouterHost {
            refresh: Rc::new(|| {}),
            spawn: Rc::new(|_future| {}),
        }
    }

    /// Installs the real router (thread-current) with the real generated
    /// route tree and the real route-component registrations.
    fn install(initial: &str) -> RouterHandle {
        let provider = RouterProvider::install_with_options(
            Location::new(initial),
            WindowKey(1),
            route_tree::build_route_tree(),
            RouterOptions {
                default_pending_ms: 500,
                default_pending_min_ms: 200,
                not_found_mode: NotFoundMode::Fuzzy,
            },
            parked_host(),
        );
        route_tree::register_routes();
        provider.handle()
    }

    fn draw(cx: &mut VisualTestContext) {
        cx.update(|window, cx| {
            _ = window.draw(cx);
        });
    }

    #[gpui::test]
    fn scroll_route_saves_and_restores_through_the_shared_handle(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let handle = install("/scroll");
        let (_view, cx) = cx.add_window_view(|_window, _cx| {
            let provider = RouterProvider::from_handle(&RouterHandle::current());
            RouterOnlyView { provider }
        });

        // First frame on /scroll, then shrink the window so the tall demo
        // content overflows the root layout's main scroll container.
        draw(cx);
        cx.run_until_parked();
        cx.update(|window, _| window.resize(size(px(800.0), px(600.0))));
        draw(cx);
        cx.run_until_parked();

        // A real wheel event over the demo content scrolls the MAIN
        // container (the root layout owns the restoration for it).
        cx.simulate_event(ScrollEvent {
            position: point(px(60.0), px(550.0)),
            delta: ScrollDelta::Pixels(point(px(0.0), px(-120.0))),
            ..Default::default()
        });
        draw(cx);
        cx.run_until_parked();
        draw(cx);

        // The container tracks the adapter's shared handle, so the wheel
        // moved THAT handle (and only a moved handle is ever saved).
        let shared = shared_scroll_handle("navi-root-scroll");
        let scrolled = shared.offset().y.as_f32();
        assert!(
            scrolled < 0.0,
            "the main scroll container must track the adapter's shared \
             handle; shared offset after the wheel event: {scrolled}"
        );

        // The save path stored the offset under the /scroll location key.
        let (key, saved) = {
            let state = handle.read();
            let location = state.current_location();
            let key = ScrollPositions::key(&location.pathname, &location.search);
            let saved = state
                .scroll_positions
                .get(&key)
                .unwrap_or_else(|| panic!("no scroll entry recorded for key {key}"));
            (key, saved)
        };
        assert_eq!(
            scrolled, saved,
            "saved offset must match the scrolled offset"
        );

        // Leave and come back. While away the container is reset to a
        // fresh-mount state, so only the router's scroll store can bring
        // the offset back.
        let navigator = Navigator::new();
        navigator.push("/");
        draw(cx);
        cx.run_until_parked();
        shared.set_offset(point(px(0.0), px(0.0)));
        draw(cx);
        navigator.push("/scroll");
        draw(cx);
        cx.run_until_parked();
        // The restore queues itself via `window.on_next_frame`; tests have
        // no platform frame loop, so deliver it explicitly.
        cx.update(|window, cx| {
            window.simulate_next_frame(cx);
        });
        draw(cx);

        assert_eq!(
            shared.offset().y.as_f32(),
            saved,
            "returning to /scroll must restore the saved offset"
        );
        let still_saved = handle
            .read()
            .scroll_positions
            .get(&key)
            .expect("entry survives the round trip");
        assert_eq!(still_saved, saved);
    }

    /// The real generated module structurally validates the tree it builds:
    /// the fallible builder returns the tree for this project's routes, and
    /// the fail-fast `build_route_tree` used by `main` therefore boots. A
    /// broken tree (unknown parent, cycle, same-kind duplicate) would panic
    /// here at first boot instead of silently mis-parenting routes.
    #[test]
    fn generated_tree_passes_structural_validation() {
        let tree = route_tree::try_build_route_tree()
            .expect("the generated route tree is structurally valid");
        assert!(
            tree.validate().is_ok(),
            "the returned tree passes RouteTree::validate"
        );
        // The fallible and fail-fast builders return the same route set.
        let fast = route_tree::build_route_tree();
        assert_eq!(
            tree.all_nodes().count(),
            fast.all_nodes().count(),
            "both builders assemble every discovered route"
        );
    }
}
