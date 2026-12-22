use gpui::prelude::*;
use gpui::{AnyElement, div, px};
use zish_core::model::TunnelEvent;

use super::{card_row, sub};
use crate::ui::describe::{event_color, event_words};
use crate::ui::palette::{Palette, hex};

/// One line of a tunnel's history: a dot, what happened, and when.
pub fn event_row(p: &Palette, first: bool, e: &TunnelEvent, when: String) -> AnyElement {
    card_row(p, first)
        .min_h(px(38.))
        .py(px(6.))
        .child(
            div()
                .flex_none()
                .size(px(8.))
                .rounded(px(4.))
                .bg(hex(event_color(p, e.kind))),
        )
        .child(div().flex_1().min_w_0().child(event_words(e)))
        .child(sub(p, when).flex_none())
        .into_any_element()
}
