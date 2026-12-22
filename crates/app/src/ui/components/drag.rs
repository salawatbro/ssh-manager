use gpui::prelude::*;
use gpui::{Div, MouseButton, div};

/// Empty space that moves the window when dragged and zooms it on a double
/// click, as a title bar does. The window draws its own title bar (see
/// `TitleBar::window_options`), so these strips stand in for it; put them
/// where nothing else takes clicks.
pub fn drag_region() -> Div {
    div().on_mouse_down(MouseButton::Left, |ev, window, _| {
        if ev.click_count >= 2 {
            window.titlebar_double_click();
        } else {
            window.start_window_move();
        }
    })
}
