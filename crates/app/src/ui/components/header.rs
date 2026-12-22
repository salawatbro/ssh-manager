use gpui::prelude::*;
use gpui::{AnyElement, App, ClickEvent, SharedString, Window, div, px};
use gpui_component::h_flex;

use super::{drag_region, primary_button};
use crate::ui::palette::{Palette, hex};

/// The bar above a list: its title, a summary, maybe one more button, and the
/// one that adds to it. The empty part moves the window.
pub fn screen_header(
    p: &Palette,
    title: impl Into<SharedString>,
    summary: impl Into<SharedString>,
    more: Option<AnyElement>,
    add: &'static str,
    on_add: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    h_flex()
        .flex_none()
        .h(px(56.))
        .px(px(16.))
        .gap(px(10.))
        .bg(hex(p.header))
        .border_b_1()
        .border_color(hex(p.card_border))
        .child(
            div()
                .flex()
                .flex_col()
                .child(
                    div()
                        .text_size(px(15.))
                        .font_weight(gpui::FontWeight::BOLD)
                        .child(title.into()),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(hex(p.muted))
                        .child(summary.into()),
                ),
        )
        .child(drag_region().flex_1().h_full())
        .children(more)
        .child(primary_button(p, "add", format!("+  {add}"), on_add))
}
