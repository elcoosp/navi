//! Native NSH navigation components: `RouterProvider`, `Outlet`, `Link`,
//! `ScrollRestoration` and the loader `ErrorBoundary`.
//!
//! Route content is native NSH (Rust) and is rendered directly: the router
//! never goes through `quoin_ui::Node`. Every component takes the surface's
//! explicit [`NshRouter`].

use std::cell::RefCell;
use std::rc::Rc;

use navi_router::LoaderError;
use navi_router::state::ScrollPositions;
use nsh_core::AccessibilityCurrent;
use nsh_core::prelude::*;

use crate::host::{NshRouter, RouteCtx};

/// The provider: installs the surface's router, intercepts the OS back
/// request, and wraps the app content.
///
/// The navi history is the source of truth: a back request (Android back,
/// Escape on desktop, an iOS back swipe) pops navi's history while it can
/// go back, and only falls through to NSH's native screen pop when it
/// cannot — so the back never doubles the pop.
pub fn router_provider(
    router: NshRouter,
    children: impl FnOnce(&NshRouter) -> AnyElement,
) -> AnyElement {
    let back = router.clone();
    on_back_press(move || {
        let can = back.can_go_back();
        if can {
            back.back();
        }
        can
    });
    let content = children(&router);
    view().flex_1().child(content).into_element()
}

/// Renders the native view registered for the current match, re-running
/// whenever the router refreshes.
pub fn outlet(router: &NshRouter) -> AnyElement {
    let router = router.clone();
    dynamic(move || {
        let _ = router.revision().get();
        let routes = router.routes();
        if let Some(ctx) = router.route_ctx() {
            if let Some(view_fn) = routes.get(&ctx.route_id) {
                return view_fn(ctx);
            }
            if let Some(view_fn) = routes.get(navi_router::NOT_FOUND_ROOT_ID) {
                return view_fn(ctx);
            }
            return text(format!("No view registered for route `{}`", ctx.route_id)).into_element();
        }
        if let Some(view_fn) = routes.get(navi_router::NOT_FOUND_ROOT_ID) {
            let ctx = RouteCtx {
                route_id: navi_router::NOT_FOUND_ROOT_ID.to_string(),
                pathname: router.location().pathname,
                params: Default::default(),
                router: router.clone(),
            };
            return view_fn(ctx);
        }
        text("Not Found").into_element()
    })
}

fn path_is_active(current: &str, href: &str) -> bool {
    if href == "/" {
        return current.starts_with('/');
    }
    current == href
        || (current.len() > href.len()
            && current.starts_with(href)
            && current.as_bytes()[href.len()] == b'/')
}

fn is_external_href(href: &str) -> bool {
    href.starts_with("http://")
        || href.starts_with("https://")
        || href.starts_with("mailto:")
        || href.starts_with("tel:")
}

/// A native link: pressable (pointer and keyboard: Return/Space on a
/// focused link), focusable, announced as a link, with `aria-current` on
/// the active route. External URLs go to the OS opener; everything else
/// navigates the surface's router.
pub fn link(
    router: &NshRouter,
    to: impl Into<String>,
    children: impl IntoElement,
) -> impl IntoElement {
    let href = to.into();
    let active_router = router.clone();
    let active_href = href.clone();
    let press_router = router.clone();
    view()
        .focusable(true)
        .role(AccessibilityRole::Link)
        .accessibility_state(move || {
            let _ = active_router.revision().get();
            let active = {
                let handle = active_router.handle();
                let pathname = handle.read().current_location().pathname;
                path_is_active(pathname.as_str(), &active_href)
            };
            AccessibilityState {
                current: active.then_some(AccessibilityCurrent::Page),
                ..AccessibilityState::default()
            }
        })
        .on_press(move |_: &()| {
            if is_external_href(&href) {
                if nsh_core::open_url::check_url(&href).is_ok() {
                    drop(open_url(href.clone()));
                }
                return;
            }
            press_router.navigator().push(href.clone());
        })
        .child(children)
}

/// A scroll container that remembers and restores the offset per location
/// (`ScrollPositions` key) using its own `ElementRef` (`listen_scroll` to
/// capture, `scroll_to_offset` to restore). `skip_once` resets the offset
/// to the top on a navigation that asked for it.
pub fn scroll_restoration(router: &NshRouter, children: impl IntoElement) -> impl IntoElement {
    let handle = router.handle();
    let er = element_ref();
    let last: Rc<RefCell<(Option<String>, f32)>> = Rc::new(RefCell::new((None, 0.0)));

    {
        let handle = handle.clone();
        let last = last.clone();
        er.listen_scroll(move |event| {
            let offset = event.offset.y.0;
            let state = handle.read();
            if !state.scroll_restoration {
                return;
            }
            let loc = state.current_location();
            let key = ScrollPositions::key(&loc.pathname, &loc.search);
            state.scroll_positions.insert(key.clone(), offset);
            let mut last = last.borrow_mut();
            last.0 = Some(key);
            last.1 = offset;
        });
    }

    let revision = router.revision();
    let effect_handle = handle.clone();
    let effect_last = last.clone();
    effect(move || {
        let _ = revision.get();
        let (key, saved) = {
            let state = effect_handle.read();
            if !state.scroll_restoration {
                return;
            }
            let loc = state.current_location();
            let key = ScrollPositions::key(&loc.pathname, &loc.search);
            (key.clone(), state.scroll_positions.get(&key))
        };
        let mut last = effect_last.borrow_mut();
        if last.0.as_deref() == Some(key.as_str()) {
            return;
        }
        if let Some(previous) = last.0.take() {
            effect_handle
                .read()
                .scroll_positions
                .insert(previous, last.1);
        }
        let reset = effect_handle.write().take_scroll_reset();
        let offset = if reset { 0.0 } else { saved.unwrap_or(0.0) };
        last.0 = Some(key);
        last.1 = offset;
        er.scroll_to_offset(px(offset), false);
    });

    scroll().flex_1().element_ref(&er).child(children)
}

/// Renders `error` while any loader of the matched chain is failed, and
/// `child` otherwise; subscribes to router refreshes.
pub fn error_boundary(
    router: &NshRouter,
    child: impl Fn() -> AnyElement + 'static,
    error: impl Fn(&LoaderError<'_>) -> AnyElement + 'static,
) -> AnyElement {
    let router = router.clone();
    dynamic(move || {
        let _ = router.revision().get();
        let handle = router.handle();
        let state = handle.read();
        if let Some(err) = state.current_loader_error() {
            return error(&err);
        }
        drop(state);
        child()
    })
}
