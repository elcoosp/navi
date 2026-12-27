use gpui::prelude::*;
use gpui::{App, Window, div};
use navi_macros::{define_route, use_loader_data};
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PostParams {
    pub id: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PostData {
    pub id: String,
    pub title: String,
}

define_route!(
    PostsParamIdRoute,
    path: "/posts/$id",
    params: PostParams,
    data: PostData,
    loader: |params: PostParams| async move {
        // Starts in parallel with the /posts layout loader (plan Phase 6):
        // the core emits one `SpawnLoader` per matched node with a loader.
        log::info!("[Posts $id] Loader started (parallel with layout)");
        navi_router::sleep(Duration::from_millis(250)).await;
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(std::sync::Arc::new(PostData {
            id: params.id.clone(),
            title: format!("Post {}", params.id),
        }))
    },
    component: PostDetailPage,
);

#[derive(Clone, IntoElement)]
struct PostDetailPage;

impl RenderOnce for PostDetailPage {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let data = use_loader_data!(PostsParamIdRoute);
        match data {
            Some(post) => div()
                .flex()
                .flex_col()
                .gap_2()
                .child(format!("📝 {} (detail loader ran parallel to the layout's)", post.title))
                .child(format!("id: {}", post.id)),
            None => div().child("⏳ Loading post..."),
        }
    }
}
