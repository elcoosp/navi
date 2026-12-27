use gpui::prelude::*;
use gpui::{App, Window, div, MouseButton};
use navi_macros::{define_route, use_loader_data, use_search};
use navi_router::{Navigator, ValidateSearch, ValidationResult};
use serde::Deserialize;
use std::collections::HashMap;
use std::time::Duration;

#[derive(Clone, Debug, Default, Deserialize)]
pub struct PostsIndexSearch {
    pub page: Option<u32>,
}

impl ValidateSearch for PostsIndexSearch {
    fn validate(raw: &HashMap<String, String>) -> ValidationResult<Self> {
        let page = raw.get("page").and_then(|p| p.parse::<u32>().ok());
        Ok(PostsIndexSearch { page })
    }

    fn to_query(&self) -> HashMap<String, String> {
        let mut map = HashMap::new();
        if let Some(page) = self.page {
            map.insert("page".to_string(), page.to_string());
        }
        map
    }
}

define_route!(
    PostsIndexRoute,
    path: "/posts",
    is_index: true,
    search: PostsIndexSearch,
    data: Vec<String>,
    loader_deps: |search: &serde_json::Value| serde_json::json!({"page": search.get("page")}),
    loader: |(): ()| async move {
        log::info!("[Posts Index] Loader started (parallel with layout)");
        navi_router::sleep(Duration::from_millis(200)).await;
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(std::sync::Arc::new(vec![
            "Post 1".to_string(),
            "Post 2".to_string(),
            "Post 3".to_string(),
        ]))
    },
    component: PostsIndexPage,
);

#[derive(Clone, IntoElement)]
struct PostsIndexPage;

impl RenderOnce for PostsIndexPage {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let search = use_search!(PostsIndexRoute);
        let data = use_loader_data!(PostsIndexRoute);
        let page = search.page.unwrap_or(1);
        let navigator = Navigator::new();
        let mut content = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(format!("— page {page} (index loader tracks ?page=)"));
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
