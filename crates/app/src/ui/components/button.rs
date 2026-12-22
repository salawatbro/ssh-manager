use gpui::prelude::*;
use gpui::{App, ClickEvent, Div, ElementId, SharedString, Stateful, Window, div, px};
use gpui_component::h_flex;

use crate::ui::palette::{Palette, hex};

fn base(id: ElementId, label: SharedString) -> Stateful<Div> {
    h_flex()
        .id(id)
        .flex_none()
        .justify_center()
        .gap(px(6.))
        .h(px(28.))
        .px(px(12.))
        .rounded(px(6.))
        .border_1()
        .text_size(px(13.))
        .whitespace_nowrap()
        .child(label)
}

/// The bordered button.
pub fn button(
    p: &Palette,
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    base(id.into(), label.into())
        .border_color(hex(p.field_border))
        .bg(hex(p.button))
        .text_color(hex(p.text))
        .cursor_pointer()
        .hover(|s| s.opacity(0.85))
        .on_click(on_click)
}

/// The blue button: the one main action of a screen, row or dialog.
pub fn primary_button(
    p: &Palette,
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    button(p, id, label, on_click)
        .border_color(hex(p.accent))
        .bg(hex(p.accent))
        .text_color(gpui::white())
        .font_weight(gpui::FontWeight::MEDIUM)
}

/// A bordered button in red, for removing something.
pub fn danger_button(
    p: &Palette,
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    button(p, id, label, on_click).text_color(hex(p.bad_text))
}

/// The main action of a form: blue once the form can be sent, grey and
/// without effect until then.
pub fn submit_button(
    p: &Palette,
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    ready: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    if ready {
        return primary_button(p, id, label, on_click);
    }
    base(id.into(), label.into())
        .border_color(hex(p.disabled))
        .bg(hex(p.disabled))
        .text_color(hex(p.disabled_text))
}

/// Blue text that acts ("Copy", "New Server…").
pub fn link_button(
    p: &Palette,
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    div()
        .id(id.into())
        .flex_none()
        .text_size(px(13.))
        .text_color(hex(p.accent_text))
        .whitespace_nowrap()
        .cursor_pointer()
        .child(label.into())
        .on_click(on_click)
}
