use gpui::prelude::*;
use gpui::{ Window, App, div};

use navi_macros::define_route;

define_route!(
    MarketingPricingRoute,
    path: "/pricing",
    component: MarketingPricingPage,
);

#[derive(Clone, IntoElement)]
struct MarketingPricingPage;
impl RenderOnce for MarketingPricingPage {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        div().child("Marketing Pricing Page (inside route group)")
    }
}
