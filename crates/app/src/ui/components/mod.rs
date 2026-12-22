//! Small pieces the screens share, drawn to the design: tiles, cards and
//! their rows, section titles, switches, buttons, the bar above a list, and the window-drag strip.

mod button;
mod card;
mod drag;
mod event;
mod header;
mod text;
mod tile;
mod toggle;

pub use button::{button, danger_button, link_button, primary_button, submit_button};
pub use card::{card, card_row, kv_row, row_fill, section_title};
pub use drag::drag_region;
pub use event::event_row;
pub use header::screen_header;
pub use text::{algorithm_name, mono, short_fingerprint, sub, two_lines};
pub use tile::{app_icon, glyph, tile};
pub use toggle::toggle;
