use gpui::prelude::*;
use gpui::{App, Window, div, MouseButton};
use navi_macros::{define_route, use_search};
use navi_router::Navigator;
use serde::Deserialize;
use serde_json::Value;

// docs/feature-parity.md, gap-analysis row "Search params (typed)":
// `default_search` fills the params missing from the URL at navigate time,
// and `search_middleware` transforms the committed value before the route
// ever renders. Navigate to `/search-defaults` bare: the committed search
// is `{page: 1, sort: "asc"}`. Navigate with `?debug=1&sort=DESC`: the
// middleware strips the internal param and lower-cases `sort` before
// commit (visible in the devtools timeline's committed search).

#[derive(Clone, Debug, Default, Deserialize)]
pub struct SearchDefaultsSearch {
    pub page: i64,
    pub sort: String,
}

define_route!(
    SearchDefaultsRoute,
    path: "/search-defaults",
    search: SearchDefaultsSearch,
    // Defaults fill missing params; the caller's params always win.
    default_search: serde_json::json!({ "page": 1, "sort": "asc" }),
    // Middleware runs on the committed value: coerce `sort` to lowercase
    // and strip the internal `debug` param.
    search_middleware: |search: &mut Value| {
        if let Some(obj) = search.as_object_mut() {
            if let Some(sort) = obj.get("sort").and_then(Value::as_str) {
                let lowered = sort.to_lowercase();
                obj.insert("sort".into(), Value::String(lowered));
            }
            obj.remove("debug");
        }
    },
    component: SearchDefaultsPage,
);

#[derive(Clone, IntoElement)]
struct SearchDefaultsPage;

impl RenderOnce for SearchDefaultsPage {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let search = use_search!(SearchDefaultsRoute);
        let navigator = Navigator::new();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(format!(
                "Resolved search: page={} sort={}",
                search.page, search.sort
            ))
            .child(
                div()
                    .cursor_pointer()
                    .child("Try /search-defaults?debug=1&sort=DESC")
                    .on_mouse_up(MouseButton::Left, {
                        let nav = navigator.clone();
                        move |_, _, _| nav.push("/search-defaults?debug=1&sort=DESC")
                    }),
            )
    }
}
