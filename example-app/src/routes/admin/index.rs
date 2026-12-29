use gpui::prelude::*;
use gpui::{App, IntoElement, RenderOnce, Window, div};
use navi_macros::define_route;
use navi_router::route_tree::RouteContextArgs;

// `/admin` index (docs/feature-parity.md, Phase 6 route table): the
// protected landing page inside the `before_load`-guarded admin layout,
// reading its own route context through `use_route_context!`.
define_route!(
    AdminIndexRoute,
    path: "/admin",
    is_index: true,
    data: String,
    loader: |()| async move {
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(std::sync::Arc::new(
            "Admin index data".to_string(),
        ))
    },
    context: |args: RouteContextArgs| {
        let mut map = serde_json::Map::new();
        map.insert("area".to_string(), serde_json::json!("admin"));
        if let Some(data) = args.loader_data
            && let Some(s) = data.0.downcast_ref::<std::sync::Arc<String>>()
        {
            map.insert("loader_data".to_string(), serde_json::json!(**s));
        }
        serde_json::Value::Object(map)
    },
    component: AdminIndexPage,
);

#[derive(Clone, IntoElement)]
struct AdminIndexPage;

impl RenderOnce for AdminIndexPage {
    fn render(self, _: &mut Window, _cx: &mut App) -> impl IntoElement {
        let context = navi_macros::use_route_context!(AdminIndexRoute);
        div()
            .p_4()
            .child("Admin Area (protected by beforeLoad) — index")
            .child(format!("Route context: {context:?}"))
    }
}
