//! Pieces the sheets share: the sheet itself (header, scrolling body,
//! footer), labelled rows, the segmented control, the icon-and-colour
//! picker, and a choice for `Select`.

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Div, ElementId, Entity, FontWeight, SharedString, StyledText, Window, div, px,
};
use gpui_component::dialog::DialogId;
use gpui_component::h_flex;
use gpui_component::select::SelectItem;
use gpui_component::{WindowExt as _, v_flex};
use zish_core::model::{Color, Icon};

use crate::ui::components::{glyph, primary_button, row_fill, sub};
use crate::ui::icons::{Glyph, tile_path};
use crate::ui::palette::{Palette, hex, palette, tile as tile_hex};

/// What a sheet's body cannot use of the window's height: the margins
/// around the dialog, and the sheet's header and footer.
const CHROME: f32 = 260.;

/// Shows a view as a sheet over the window. `on_close` runs when the user
/// closes it with Escape.
pub fn show<V: Render>(
    view: Entity<V>,
    width: f32,
    on_close: impl Fn(&mut App) + Clone + 'static,
    window: &mut Window,
    cx: &mut App,
) -> DialogId {
    window.open_dialog(cx, move |dialog, _, cx| {
        let on_close = on_close.clone();
        dialog
            .w(px(width))
            .p_0()
            .rounded(px(12.))
            .bg(hex(palette(cx).content))
            .close_button(false)
            // A click beside a half-filled form must not throw it away.
            .overlay_closable(false)
            // Nor must Enter in one of its fields: a sheet that takes Enter
            // saves by itself.
            .on_ok(|_, _, _| false)
            .on_close(move |_, _, cx| on_close(cx))
            .child(view.clone())
    })
}

/// A sheet: `header`, a `body` that scrolls when the window is low, and a
/// footer of buttons.
pub fn sheet(
    p: &Palette,
    header: impl IntoElement,
    body: Vec<AnyElement>,
    footer: Div,
    window: &Window,
) -> Div {
    let room = (window.viewport_size().height - px(CHROME)).max(px(160.));
    v_flex()
        .relative()
        .text_size(px(13.))
        .text_color(hex(p.text))
        .child(div().px(px(20.)).pt(px(18.)).pb(px(4.)).child(header))
        .child(
            v_flex()
                .id("sheet-body")
                .max_h(room)
                .overflow_y_scroll()
                .px(px(20.))
                .pt(px(4.))
                .pb(px(20.))
                .children(body),
        )
        .child(
            footer
                .px(px(20.))
                .py(px(12.))
                .border_t_1()
                .border_color(hex(p.card_border)),
        )
}

/// A sheet's footer; `left` holds what is not the way out.
pub fn footer(left: Vec<AnyElement>) -> Div {
    h_flex().gap(px(8.)).children(left).child(div().flex_1())
}

/// A sheet's title and the line under it.
pub fn title(p: &Palette, title: impl Into<SharedString>, note: impl IntoElement) -> Div {
    v_flex()
        .flex_1()
        .min_w_0()
        .gap(px(2.))
        .child(
            div()
                .text_size(px(15.))
                .font_weight(FontWeight::BOLD)
                .child(title.into()),
        )
        .child(
            div()
                .text_size(px(12.))
                .text_color(hex(p.muted))
                .child(note),
        )
}

/// One entry of a `Select`: a title and the value it stands for.
#[derive(Clone)]
pub struct Choice<V: Clone + PartialEq> {
    pub title: SharedString,
    pub value: V,
}

impl<V: Clone + PartialEq + 'static> SelectItem for Choice<V> {
    type Value = V;

    fn title(&self) -> SharedString {
        self.title.clone()
    }

    fn value(&self) -> &V {
        &self.value
    }
}

/// A row of a form card: the label on the left, the control on the right.
pub fn field(
    p: &Palette,
    first: bool,
    label: impl IntoElement,
    control: impl IntoElement,
) -> AnyElement {
    h_flex()
        .w_full()
        .min_h(px(42.))
        .gap(px(10.))
        .px(px(12.))
        .py(px(6.))
        .when(!first, |d| d.border_t_1().border_color(hex(p.row_line)))
        .child(div().flex_1().child(label))
        .child(control)
        .into_any_element()
}

/// A label with a grey line under it.
pub fn label2(p: &Palette, label: &'static str, note: &'static str) -> Div {
    v_flex().gap(px(2.)).child(label).child(sub(p, note))
}

/// The tinted line that says what will happen: the last row of its card.
pub fn hint(p: &Palette, text: impl Into<SharedString>) -> AnyElement {
    row_fill(div(), p.hint_fill, false, true)
        .w_full()
        .min_h(px(38.))
        .flex()
        .items_center()
        .px(px(12.))
        .py(px(6.))
        .border_t_1()
        .border_color(hex(p.row_line))
        .text_size(px(12.5))
        .text_color(hex(p.hint_text))
        .child(div().flex_1().min_w_0().child(text.into()))
        .into_any_element()
}

/// The strip above a form that says what saving will do.
pub fn notice(p: &Palette, text: impl Into<SharedString>) -> AnyElement {
    h_flex()
        .gap(px(10.))
        .mt(px(8.))
        .px(px(12.))
        .py(px(10.))
        .rounded(px(10.))
        .border_1()
        .border_color(hex(p.note_border))
        .bg(hex(p.note_fill))
        .text_size(px(12.5))
        .text_color(hex(p.note_text))
        .child(glyph(Glyph::Info, 16., hex(p.note_text)))
        .child(div().flex_1().min_w_0().child(text.into()))
        .into_any_element()
}

/// A red line for what stopped the form from saving.
pub fn error_line(p: &Palette, error: Option<&str>) -> Option<AnyElement> {
    error.map(|e| {
        div()
            .pt(px(12.))
            .px(px(12.))
            .text_size(px(12.))
            .text_color(hex(p.bad_text))
            .child(e.to_string())
            .into_any_element()
    })
}

/// Text with some parts in bold.
pub fn rich(parts: &[(&str, bool)]) -> StyledText {
    let mut text = String::new();
    let mut bold = Vec::new();
    for (part, is_bold) in parts {
        let start = text.len();
        text.push_str(part);
        if *is_bold {
            bold.push((start..text.len(), FontWeight::BOLD.into()));
        }
    }
    StyledText::new(text).with_highlights(bold)
}

/// macOS's segmented control: one of a few options.
pub fn segmented(
    p: &Palette,
    id: &'static str,
    options: &[&'static str],
    selected: usize,
    on_pick: impl Fn(usize, &mut Window, &mut App) + Clone + 'static,
) -> Div {
    let segs = options.iter().enumerate().map(|(i, label)| {
        let on = i == selected;
        let pick = on_pick.clone();
        div()
            .id(ElementId::named_usize(id, i))
            .flex_1()
            .flex()
            .justify_center()
            .items_center()
            .h(px(24.))
            .px(px(10.))
            .rounded(px(5.))
            .text_size(px(12.5))
            .whitespace_nowrap()
            .cursor_pointer()
            .when(on, |d| {
                d.bg(hex(p.segment))
                    .shadow_sm()
                    .font_weight(FontWeight::MEDIUM)
            })
            .child(*label)
            .on_click(move |_, window, cx| pick(i, window, cx))
    });
    h_flex()
        .p(px(2.))
        .rounded(px(7.))
        .bg(hex(p.track))
        .children(segs)
}

/// The tile at the top of a form; it opens the picker.
pub fn tile_button(
    icon: Icon,
    color: Color,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id("look")
        .relative()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .size(px(48.))
        .rounded(px(11.))
        .cursor_pointer()
        .bg(hex(tile_hex(color)))
        .child(
            gpui::svg()
                .path(tile_path(icon))
                .size(px(24.))
                .text_color(gpui::white()),
        )
        .child(
            div()
                .absolute()
                .right(px(-4.))
                .bottom(px(-4.))
                .size(px(18.))
                .rounded(px(9.))
                .bg(gpui::white())
                .shadow_sm()
                .flex()
                .items_center()
                .justify_center()
                .child(glyph(Glyph::Pencil, 10., hex(0x1d1d1f))),
        )
        .on_click(on_click)
}

/// The colours and icons to pick from, floating under the tile.
pub fn look_picker(
    p: &Palette,
    icons: &[Icon],
    (icon, color): (Icon, Color),
    on_icon: impl Fn(Icon, &mut Window, &mut App) + Clone + 'static,
    on_color: impl Fn(Color, &mut Window, &mut App) + Clone + 'static,
    on_done: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let colors = Color::ALL.iter().map(|&c| {
        let pick = on_color.clone();
        // A ring in the colour around the chosen one.
        let ring = if c == color {
            hex(tile_hex(c))
        } else {
            gpui::transparent_black()
        };
        div()
            .id(ElementId::named_usize("color", c as usize))
            .p(px(1.))
            .rounded(px(13.))
            .border_2()
            .border_color(ring)
            .cursor_pointer()
            .child(div().size(px(20.)).rounded(px(10.)).bg(hex(tile_hex(c))))
            .on_click(move |_, window, cx| pick(c, window, cx))
    });
    let icons = icons.iter().map(|&i| {
        let pick = on_icon.clone();
        let (fill, ink) = if i == icon {
            (hex(tile_hex(color)), gpui::white())
        } else {
            (hex(p.icon_button), hex(p.body_text))
        };
        div()
            .id(ElementId::named_usize("icon", i as usize))
            .flex()
            .items_center()
            .justify_center()
            .h(px(40.))
            .w(px(48.))
            .rounded(px(8.))
            .cursor_pointer()
            .bg(fill)
            .child(gpui::svg().path(tile_path(i)).size(px(18.)).text_color(ink))
            .on_click(move |_, window, cx| pick(i, window, cx))
    });
    v_flex()
        .absolute()
        .left(px(20.))
        .top(px(76.))
        .w(px(336.))
        .occlude()
        .gap(px(10.))
        .p(px(12.))
        .rounded(px(12.))
        .border_1()
        .border_color(hex(p.field_border))
        .bg(hex(p.card))
        .shadow_lg()
        .child(h_flex().justify_between().children(colors))
        .child(h_flex().flex_wrap().gap(px(4.)).children(icons))
        .child(
            h_flex()
                .justify_end()
                .child(primary_button(p, "look-done", "Done", on_done)),
        )
}

/// A port typed in a field: 1–65535.
pub fn parse_port(text: &str) -> Option<u16> {
    text.trim().parse::<u16>().ok().filter(|p| *p > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ports() {
        assert_eq!(parse_port(" 5432 "), Some(5432));
        for bad in ["0", "70000", "pg", ""] {
            assert_eq!(parse_port(bad), None, "{bad:?}");
        }
    }
}
