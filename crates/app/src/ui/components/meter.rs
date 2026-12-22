use gpui::prelude::*;
use gpui::{Div, div, px, relative};

use crate::ui::palette::{Palette, hex};

/// A bar filled up to `share` (0 to 1).
pub fn meter(p: &Palette, share: f64, color: u32) -> Div {
    div()
        .w_full()
        .h(px(6.))
        .rounded(px(3.))
        .bg(hex(p.track))
        .child(
            div()
                .h_full()
                .w(relative(share.clamp(0.0, 1.0) as f32))
                .rounded(px(3.))
                .bg(hex(color)),
        )
}
