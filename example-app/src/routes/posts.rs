use gpui::prelude::*;
use gpui::{Window, App, div, MouseButton};
use navi_macros::{define_route, use_loader_data, use_search};
use navi_router::{Navigator, ValidateSearch, ValidationResult};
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

// loaderDeps demo (plan Phase 1.4): only the tracked `page` search param
// participates in the loader cache key, so paging re-runs the loader while
// unrelated search changes reuse the cached data.
define_route!(
    PostsRoute,
    path: "/posts",
    search: PostsSearch,
    data: Vec<String>,
    loader_deps: |search: &serde_json::Value| serde_json::json!({"page": search.get("page")}),
    loader: |(): ()| async move {
        log::info!("[Posts] Loader started");
        navi_router::sleep(Duration::from_millis(200)).await;
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(std::sync::Arc::new(vec![
            "Post 1".to_string(),
            "Post 2".to_string(),
            "Post 3".to_string(),
        ]))
    },
    component: PostsPage,
);

#[derive(Clone, IntoElement)]
struct PostsPage;

impl RenderOnce for PostsPage {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let search = use_search!(PostsRoute);
        let data = use_loader_data!(PostsRoute);
        let page = search.page.unwrap_or(1);
        let navigator = Navigator::new();
        let mut content = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(format!("📄 Posts — page {page} (loaderDeps tracks ?page=)"));
        content = match data {
            Some(posts) => content.children(posts.iter().map(|post| div().child(post.clone()))),
            None => content.child("⏳ Loading posts..."),
        };
        content.child(
            div()
                .flex()
                .gap_2()
                .child(div().cursor_pointer().child("◀ Page 1").on_mouse_up(
                    MouseButton::Left,
                    {
                        let nav = navigator.clone();
                        move |_, _, _| nav.push("/posts?page=1")
                    },
                ))
                .child(div().cursor_pointer().child("Page 2 ▶").on_mouse_up(
                    MouseButton::Left,
                    {
                        let nav = navigator.clone();
                        move |_, _, _| nav.push("/posts?page=2")
                    },
                )),
        )
    }
}
