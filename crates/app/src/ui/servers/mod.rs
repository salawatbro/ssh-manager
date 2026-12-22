//! The server screens: the list (`list`), the selected server's panel
//! (`detail`) and what a look at the server shows in it (`now`).

mod detail;
mod list;
mod now;

pub(super) use now::port_row;

use zish_core::model::Server;

/// "deploy@10.0.4.12 · through bastion": who logs in, and where.
pub(super) fn server_subtitle(s: &Server, jump: Option<&str>) -> String {
    let who = format!("{}@{}", s.user, s.host);
    match jump {
        Some(j) => format!("{who} · through {j}"),
        None => who,
    }
}
