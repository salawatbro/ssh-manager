use gpui::prelude::*;
use gpui::{AnyElement, Div, SharedString, div, px};
use gpui_component::h_flex;

use crate::ui::palette::{Palette, hex};

/// A grouped list's white card; give it rows made with [`card_row`].
pub fn card(p: &Palette) -> Div {
    div()
        // In a scrolling column a card keeps its height instead of being
        // squeezed into what is left of the window.
        .flex_none()
        .flex()
        .flex_col()
        .overflow_hidden()
        .rounded(px(10.))
        .border_1()
        .border_color(hex(p.card_border))
        .bg(hex(p.card))
}

/// One row of a card: a line above it unless it comes first.
pub fn card_row(p: &Palette, first: bool) -> Div {
    h_flex()
        .w_full()
        .gap(px(12.))
        .px(px(12.))
        .when(!first, |d| d.border_t_1().border_color(hex(p.row_line)))
}

/// Fills a card's row with a colour. A card does not clip its rows to its
/// round corners, so the first and the last one round their own.
pub fn row_fill<E: Styled>(row: E, color: u32, first: bool, last: bool) -> E {
    let r = px(9.);
    let row = row.bg(hex(color));
    let row = if first { row.rounded_t(r) } else { row };
    if last { row.rounded_b(r) } else { row }
}

/// A label and a value on one line of a card ("Server · db-01.prod").
pub fn kv_row(
    p: &Palette,
    first: bool,
    label: impl Into<SharedString>,
    value: impl IntoElement,
) -> Div {
    card_row(p, first)
        .min_h(px(38.))
        .text_size(px(13.))
        .child(div().text_color(hex(p.muted)).child(label.into()))
        .child(div().flex_1())
        .child(value)
}

/// The small grey title above a card.
pub fn section_title(p: &Palette, text: impl Into<SharedString>) -> AnyElement {
    div()
        .pl(px(12.))
        .pt(px(12.))
        .pb(px(5.))
        .text_size(px(12.))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(hex(p.muted))
        .child(text.into())
        .into_any_element()
}
