use gpui::prelude::*;
use gpui::{Hsla, Img, Svg, div, img, px, svg};
use zish_core::model::{Color, Icon};

use crate::ui::icons::{APP_ICON_PATH, Glyph, tile_path};
use crate::ui::palette::{hex, tile as tile_hex};

/// A rounded square in a tile colour with a white icon: a tunnel's or a
/// server's face. `size` is the square's side in px.
pub fn tile(icon: Icon, color: Color, size: f32) -> impl IntoElement {
    let radius = (size * 0.23).round();
    div()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .size(px(size))
        .rounded(px(radius))
        .bg(hex(tile_hex(color)))
        .child(
            svg()
                .path(tile_path(icon))
                .size(px((size * 0.53).round()))
                .text_color(gpui::white()),
        )
}

/// An interface icon in a colour.
pub fn glyph(g: Glyph, size: f32, color: Hsla) -> Svg {
    svg()
        .path(g.path())
        .size(px(size))
        .flex_none()
        .text_color(color)
}

/// Zish's own icon.
pub fn app_icon(size: f32) -> Img {
    img(APP_ICON_PATH).size(px(size)).flex_none()
}
