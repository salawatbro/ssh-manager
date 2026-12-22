//! The tunnel screens: the list of a route (`list`) and the selected
//! tunnel's panel (`detail`).

mod detail;
mod list;

pub(super) use detail::{panel, panel_head};
