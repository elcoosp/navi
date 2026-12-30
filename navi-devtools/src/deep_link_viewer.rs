//! Deep-link viewer section for the devtools State tab (nexum-plan.md
//! Chunk 2, `DevTools Deep Link Viewer`; feature `nexum`).
//!
//! Data source: the bounded attempt log (`navi_router::deep_link`) that
//! the router's deep-link integration records "for the devtools viewer
//! (slice 2 of the row's slice map)". The section follows the panel's
//! pull model — the thread-current installation is read every render, so
//! records land as soon as a `deep_link::poll()` tick processed them —
//! and reuses the State-tab conventions (section cards, status pills,
//! ghost icon buttons).

use std::rc::Rc;

use navi_router::deep_link::{self, DeepLinkRecord, DeepLinkStatus, Source};
use quoin_ui::node::{NodeEventCtx, StyleCmd};
use quoin_ui::{Node, NodeFontWeight, TextColor, ThemeToken, button};

use crate::devtools::ids;

/// Maps a processed attempt to its pill `(label, color)`; the parse-error
/// reason renders beside the pill like the loader error pill does.
#[must_use]
pub fn status_pill(status: &DeepLinkStatus) -> (&'static str, ThemeToken) {
    match status {
        DeepLinkStatus::Success => ("success", ThemeToken::Success),
        DeepLinkStatus::Blocked => ("blocked", ThemeToken::Warning),
        DeepLinkStatus::ParseError(_) => ("parse error", ThemeToken::Danger),
    }
}

/// Labels the delivery source of an attempt (`os` hand-off vs. the
/// command line a host passed at cold start).
#[must_use]
pub fn source_label(source: &Source) -> &'static str {
    match source {
        Source::System => "os",
        Source::CommandLine => "cli",
    }
}

fn card_styles() -> Vec<StyleCmd> {
    vec![
        StyleCmd::Flex,
        StyleCmd::FlexCol,
        StyleCmd::Gap(4.0),
        StyleCmd::Padding(12.0),
        StyleCmd::Background(TextColor::Token(ThemeToken::Secondary)),
        StyleCmd::Rounded(6.0),
        StyleCmd::BorderAll,
        StyleCmd::BorderColor(TextColor::Token(ThemeToken::Border)),
    ]
}

fn title_row() -> Node {
    Node::div()
        .styles([
            StyleCmd::TextColor(TextColor::Token(ThemeToken::Foreground)),
            StyleCmd::FontWeight(NodeFontWeight::Medium),
            StyleCmd::TextSize(12.0),
        ])
        .child("Deep Links")
        .build()
}

fn caption(text: String) -> Node {
    Node::div()
        .styles([
            StyleCmd::TextColor(TextColor::Token(ThemeToken::MutedForeground)),
            StyleCmd::TextSize(11.0),
        ])
        .child(text)
        .build()
}

fn pill(label: &str, token: ThemeToken) -> Node {
    Node::div()
        .styles([
            StyleCmd::PaddingX(4.0),
            StyleCmd::Rounded(2.0),
            StyleCmd::Background(TextColor::TokenWithOpacity(token, 0.15)),
            StyleCmd::TextColor(TextColor::Token(token)),
            StyleCmd::TextSize(9.0),
        ])
        .child(label)
        .build()
}

/// One viewer row: timestamp, status pill (+ parse-error reason), URL and
/// delivery-source tag — newest first in the section, like the classic
/// viewer listed `events.iter().rev()`.
#[must_use]
pub fn record_row(record: &DeepLinkRecord) -> Node {
    let (label, token) = status_pill(&record.status);
    let mut row = Node::div()
        .styles([StyleCmd::Flex, StyleCmd::ItemsCenter, StyleCmd::Gap(6.0)])
        .child(caption(record.timestamp.format("%H:%M:%S%.3f").to_string()))
        .child(pill(label, token))
        .child(
            Node::div()
                .styles([
                    StyleCmd::TextColor(TextColor::Token(ThemeToken::Foreground)),
                    StyleCmd::TextSize(11.0),
                ])
                .child(record.url.clone())
                .build(),
        )
        .child(pill(
            source_label(&record.source),
            ThemeToken::MutedForeground,
        ));

    if let DeepLinkStatus::ParseError(reason) = &record.status {
        row = row.child(
            Node::div()
                .styles([
                    StyleCmd::TextSize(10.0),
                    StyleCmd::TextColor(TextColor::Token(ThemeToken::Danger)),
                ])
                .child(reason.clone())
                .build(),
        );
    }

    row.build()
}

/// Renders the Deep Links section of the State tab. `on_clear` is the
/// model callback behind the header's Clear button (`ids::DEEP_LINK_CLEAR`).
#[must_use]
pub fn render_section(on_clear: &Rc<dyn Fn()>) -> Node {
    let Some(deep_links) = deep_link::try_current() else {
        // The feature is compiled in but the host did not install the
        // integration on this thread: state where the viewer would be.
        return Node::div()
            .id(ids::DEEP_LINKS)
            .styles(card_styles())
            .child(title_row())
            .child(caption("not installed".to_string()))
            .build();
    };

    // Snapshot the log under the lock, then build nodes lock-free.
    let (records, capacity) = {
        let locked = deep_links.lock();
        (locked.log().get(), locked.log().capacity())
    };
    let count = records.len();

    let clear_handler = {
        let on_clear = Rc::clone(on_clear);
        move |_ctx: &mut NodeEventCtx| on_clear()
    };

    let mut card = Node::div().id(ids::DEEP_LINKS).styles(card_styles()).child(
        Node::div()
            .styles([StyleCmd::Flex, StyleCmd::ItemsCenter, StyleCmd::Gap(8.0)])
            .child(title_row())
            .child(caption(format!("{count} / {capacity}")))
            .child(
                button(ids::DEEP_LINK_CLEAR)
                    .icon("delete")
                    .ghost()
                    .xsmall()
                    .tooltip("Clear recorded deep links")
                    .on_click(clear_handler)
                    .build(),
            )
            .build(),
    );

    // Newest first (the classic viewer listed `events.iter().rev()`).
    for record in records.iter().rev() {
        card = card.child(record_row(record));
    }

    card.build()
}
