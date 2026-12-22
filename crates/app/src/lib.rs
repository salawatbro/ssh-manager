//! Zish, the macOS app: GPUI views over the `zish-core` backend.
//!
//! Layers, each using only the ones below it:
//!
//! - [`shell`]: the app around the views: the menu-bar item, opening and
//!   closing windows, the menus, quitting.
//! - [`ui`]: views and widgets. They render from [`state::AppState`] and
//!   call its actions; they do no I/O and keep only view state (selection,
//!   form drafts).
//! - [`state`]: [`state::AppState`], the one GPUI entity that owns the
//!   tunnel manager and is the single source of truth: saved data, live
//!   statuses, traffic. Its parts that need no GPUI (`data`, `status`,
//!   `traffic`) are plain Rust with unit tests.
//! - `zish_core`: the backend (database, Keychain, SSH, tunnels).

pub mod actions;
pub mod assets;
pub mod shell;
pub mod state;
pub mod ui;

use anyhow::Result;
use gpui::{App, QuitMode};

/// Starts the app; returns once it quits.
pub fn run() -> Result<()> {
    let app = gpui_platform::application()
        .with_assets(assets::Assets)
        // Closing the window leaves Zish in the menu bar.
        .with_quit_mode(QuitMode::Explicit);
    app.on_reopen(shell::open_main);
    app.run(|cx: &mut App| {
        gpui_component::init(cx);
        match state::AppState::open(cx) {
            Ok(state) => shell::start(state, cx),
            Err(e) => {
                eprintln!("zish: {e:#}");
                cx.quit();
            }
        }
    });
    Ok(())
}
