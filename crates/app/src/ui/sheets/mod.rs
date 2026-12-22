//! The sheets: everything shown over the window. The forms (`server`,
//! `tunnel`), `import` and the questions a connection asks (`question`) are views of
//! their own that act through [`AppState`]; `confirm` and `group` are small
//! questions of the interface itself. `form` has the pieces they share.

mod confirm;
mod form;
mod group;
mod history;
mod import;
mod networks;
mod question;
mod running;
mod server;
mod set;
mod tunnel;

pub use confirm::{
    confirm_clear_history, confirm_remove_group, confirm_remove_server, confirm_remove_set,
    confirm_remove_tunnel,
};
pub use group::open as group_form;
pub use history::open as history_sheet;
pub use import::open as import_sheet;
pub use question::open as question;
pub use running::open as running_sheet;
pub use server::open as server_form;
pub(super) use server::shorten_home;
pub use set::open as set_form;
pub use tunnel::{open as tunnel_form, open_to as tunnel_form_to};
