//! The server screens: the list (`list`) and the selected server's panel
//! (`detail`).

mod detail;
mod list;

use zish_core::model::Server;

/// "deploy@10.0.4.12 · through bastion": who logs in, and where.
pub(super) fn server_subtitle(s: &Server, jump: Option<&str>) -> String {
    let who = format!("{}@{}", s.user, s.host);
    match jump {
        Some(j) => format!("{who} · through {j}"),
        None => who,
    }
}
