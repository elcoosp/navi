use gpui::prelude::*;
use gpui::{App, Window, div};
use navi_macros::define_route;
use navi_router::components::Outlet;
use navi_router::{ValidateSearch, ValidationResult};
use quoin_ui_gpui::NodeElement;
use serde::Deserialize;
use std::collections::HashMap;
use std::time::Duration;

#[derive(Clone, Debug, Default, Deserialize)]
pub struct PostsSearch {
    pub page: Option<u32>,
}

impl ValidateSearch for PostsSearch {
    fn validate(raw: &HashMap<String, String>) -> ValidationResult<Self> {
        let page = raw.get("page").and_then(|p| p.parse::<u32>().ok());
        Ok(PostsSearch { page })
    }

    fn to_query(&self) -> HashMap<String, String> {
        let mut map = HashMap::new();
        if let Some(page) = self.page {
            map.insert("page".to_string(), page.to_string());
        }
        map
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PostsLayoutData {
    pub section: String,
}

// loaderDeps demo (plan Phase 1.4 / Phase 6): only the tracked `page`
// search param participates in the layout loader's cache key, so paging
// re-runs it while unrelated search changes reuse the cached data. The
// layout loader runs in parallel with the child (index / `$id`) loader —
// the core emits one `SpawnLoader` per matched node with a loader.
define_route!(
    PostsRoute,
    path: "/posts",
    is_layout: true,
    search: PostsSearch,
    data: PostsLayoutData,
    loader_deps: |search: &serde_json::Value| serde_json::json!({"page": search.get("page")}),
    loader: |(): ()| async move {
        log::info!("[Posts Layout] Loader started");
        navi_router::sleep(Duration::from_millis(150)).await;
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(std::sync::Arc::new(
            PostsLayoutData {
                section: "posts".to_string(),
            },
        ))
    },
    component: PostsLayout,
);

#[derive(Clone, IntoElement)]
struct PostsLayout;

impl RenderOnce for PostsLayout {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        div()
            .p_4()
            .child("📄 Posts (layout loader + loaderDeps on ?page=)")
            .child(div().mt_2().child(NodeElement(Outlet::new().build())))
    }
}
