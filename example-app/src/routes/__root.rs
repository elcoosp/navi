use gpui::{
    App, InteractiveElement, IntoElement, ParentElement, RenderOnce, Styled, Window, div, rgb,
};
use navi_macros::define_route;
use navi_router::Navigator;
use navi_router::components::{Link, Outlet, PreloadType};
use navi_router::RouterHandle;
use quoin_ui_gpui::NodeElement;

#[derive(Clone, IntoElement)]
struct RootLayout;

impl RenderOnce for RootLayout {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let handle = RouterHandle::current();
        let state = handle.read();
        let meta = state.current_meta();
        let title = meta.get("title").and_then(|v| v.as_str()).unwrap_or("Navi App");
        let can_back = state.can_go_back();
        let can_forward = state.can_go_forward();
        drop(state);

        // Update the window title
        window.set_window_title(title);

        let navigator = Navigator::new();

        // Deep-link showcase hint (nexum-plan.md Chunk 1 Task 3 Step 4):
        // only rendered when the `nexum` feature is on. A runtime `cfg!`
        // keeps the route file free of `#[cfg(feature = …)]` attributes,
        // which the codegen scanner would attribute to the route itself.
        let deep_link_hint = if cfg!(feature = "nexum") {
            Some(
                div()
                    .text_sm()
                    .text_color(rgb(0x00a6_adc8))
                    .child("🔗 Try: open naviapp://settings")
                    .into_any_element(),
            )
        } else {
            None
        };

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(0x001e_1e2e))
            .text_color(rgb(0x00cd_d6f4))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .p_4()
                    .bg(rgb(0x0031_3244))
                    .child(format!("🌐 {title}"))
                    .children(deep_link_hint)
                    // Back/forward history controls (plan Phase 6 root
                    // updates), gated by the history stack.
                    .child(if can_back {
                        history_button(&navigator, "◀ Back", true)
                    } else {
                        history_button(&navigator, "◀ Back", false).opacity(0.4)
                    })
                    .child(if can_forward {
                        history_button(&navigator, "Forward ▶", true)
                    } else {
                        history_button(&navigator, "Forward ▶", false).opacity(0.4)
                    })
                    .child(NodeElement(Link::new("/").child("🏠 Home").build()))
                    .child(NodeElement(Link::new("/about").child("ℹ️ About").build()))
                    .child(NodeElement(Link::new("/users").child("👥 Users").build()))
                    .child(NodeElement(Link::new("/users/1").child("User 1").build()))
                    .child(NodeElement(Link::new("/users/2").child("User 2").build()))
                    .child(NodeElement(Link::new("/users/42").child("User 42").build()))
                    .child(NodeElement(Link::new("/settings").child("⚙️ Settings").build()))
                    .child(NodeElement(Link::new("/docs/getting-started").child("📄 Docs").build()))
                    .child(NodeElement(Link::new("/validation-test").child("🧪 Validation").build()))
                    .child(NodeElement(Link::new("/admin").child("🔒 Admin").build()))
                    .child(NodeElement(Link::new("/lifecycle").child("🔄 Lifecycle").build()))
                    .child(NodeElement(Link::new("/blocking").child("🚫 Blocking").build()))
                    .child(NodeElement(Link::new("/scroll").child("📜 Scroll").build()))
                    .child(NodeElement(Link::new("/awaited").child("⏳ Awaited").build()))
                    .child(NodeElement(Link::new("/meta").child("🏷️ Meta").build()))
                    .child(NodeElement(Link::new("/context").child("📦 Context").build()))
                    .child(NodeElement(Link::new("/search-defaults").child("🔍 Search defaults").build()))
                    .child(NodeElement(Link::new("/profile").child("👤 Profile (pathless)").build()))
                    .child(NodeElement(Link::new("/nonexistent").child("❌ 404 Test").build()))
                    .child(NodeElement(Link::new("/dashboard/missing").child("📉 Scoped 404").build()))
                    // Preload-on-hover demo (plan Phase 6 root updates):
                    // `Intent` starts the /posts loaders after the hover
                    // delay, de-duplicated per href.
                    .child(
                        NodeElement(
                            Link::new("/posts")
                                .preload(PreloadType::Intent)
                                .child("📄 Posts (hover preloads)")
                                .build(),
                        ),
                    ),
            )
            .child(div().flex_1().p_4().child(NodeElement(Outlet::new().build())))
    }
}

/// One history control: `◀ Back` / `Forward ▶` navigating through the
/// router's history stack.
fn history_button(navigator: &Navigator, label: &'static str, enabled: bool) -> gpui::Div {
    div()
        .cursor_pointer()
        .child(label)
        .on_mouse_down(gpui::MouseButton::Left, {
            let nav = navigator.clone();
            move |_, _, _| {
                if enabled {
                    if label.starts_with('◀') {
                        nav.back();
                    } else {
                        nav.forward();
                    }
                }
            }
        })
}

define_route!(
    RootRoute,
    path: "/",
    is_layout: true,
    meta: {
        let mut map = std::collections::HashMap::new();
        map.insert("title".to_string(), serde_json::json!("Navi Demo"));
        map
    },
    component: RootLayout,
);
