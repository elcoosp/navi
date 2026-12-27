use gpui::{IntoElement, RenderOnce, Window, App, ParentElement, Styled, div};
use navi_macros::define_route;

// Scoped not-found demo: a `$` file inside `dashboard/` registers this
// component under `__not_found_dashboard`, so with `NotFoundMode::Fuzzy`
// any unmatched path under `/dashboard` (e.g. `/dashboard/missing`) renders
// it instead of the global 404.
define_route!(
    DashboardNotFoundRoute,
    path: "/dashboard/*",
    component: DashboardNotFoundPage,
);

#[derive(Clone, IntoElement)]
struct DashboardNotFoundPage;

impl RenderOnce for DashboardNotFoundPage {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child("Dashboard section not found (scoped to /dashboard)")
    }
}
