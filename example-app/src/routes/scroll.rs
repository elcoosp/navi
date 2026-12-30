use gpui::prelude::*;
use gpui::{Window, App, div};
use gpui_kit::component::v_flex;
use navi_macros::define_route;

define_route!(
    ScrollRoute,
    path: "/scroll",
    component: ScrollPage,
);

#[derive(Clone, IntoElement)]
struct ScrollPage;

impl RenderOnce for ScrollPage {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        // Plan Phase 6 row `routes/scroll.rs` ("real ScrollRestoration with
        // ScrollHandle"): this route is the scroll-restoration showcase. The
        // restoration itself is mounted once in the root layout
        // (`ScrollRestoration::node("navi-root-scroll")` bound to the main
        // scroll handle, docs/feature-parity.md §3.4 save/leave + enter/
        // restore); this page supplies tall content so the main container
        // overflows and the demo can scroll down, navigate away, come back
        // and watch the offset return. Page-local scroll containers cannot
        // bound their height here — the outlet contract (`SizeFull`) gives
        // every page exactly its slot's height — so the app's main scroll
        // handle lives in the root layout and this route exercises it.
        v_flex()
            .gap_2()
            .child("Scroll Restoration Demo")
            .child("Scroll down, navigate away, come back — the offset returns.")
            .child(
                div()
                    .border_2()
                    .border_color(gpui::red()) // Visual indicator
                    .child(
                        v_flex()
                            .children((0..100).map(|i| div().h_8().child(format!("Item {i}")))),
                    ),
            )
    }
}
