use gpui::prelude::*;
use gpui::{App, ClickEvent, ElementId, Window, div, px};

use crate::ui::palette::{Palette, hex};

/// The design's on/off switch (green when on).
pub fn toggle(
    p: &Palette,
    id: impl Into<ElementId>,
    on: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .flex_none()
        .flex()
        .w(px(38.))
        .h(px(22.))
        .p(px(2.))
        .rounded(px(11.))
        .cursor_pointer()
        .bg(hex(if on { p.ok_fill } else { p.switch_off }))
        .map(|d| {
            if on {
                d.justify_end()
            } else {
                d.justify_start()
            }
        })
        .child(
            div()
                .size(px(18.))
                .rounded(px(9.))
                .bg(gpui::white())
                .shadow_sm(),
        )
        .on_click(on_click)
}
