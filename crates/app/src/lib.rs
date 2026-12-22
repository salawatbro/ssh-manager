//! Zish, the macOS app: GPUI views over the `zish-core` backend.
//!
//! Layers, each using only the ones below it:
//!
//! - [`ui`]: views and widgets. They render from [`state::AppState`] and
//!   call its actions; they do no I/O and keep only view state (selection,
//!   form drafts).
//! - [`state`]: [`state::AppState`], the one GPUI entity that owns the
//!   tunnel manager and is the single source of truth: saved data, live
//!   statuses, traffic. Its parts that need no GPUI (`data`, `status`,
//!   `traffic`) are plain Rust with unit tests.
//! - `zish_core`: the backend (database, Keychain, SSH, tunnels).

pub mod assets;
pub mod state;
pub mod ui;

use anyhow::Result;
use gpui::{App, AppContext as _, QuitMode, WindowBounds, WindowOptions, px, size};
use gpui_component::{Root, TitleBar};

/// Starts the app; returns once it quits.
pub fn run() -> Result<()> {
    gpui_platform::application()
        .with_assets(assets::Assets)
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(|cx: &mut App| {
            gpui_component::init(cx);
            let state = match state::AppState::open(cx) {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("zish: {e:#}");
                    cx.quit();
                    return;
                }
            };
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::centered(None, size(px(1180.), px(780.)), cx)),
                window_min_size: Some(size(px(760.), px(480.))),
                ..TitleBar::window_options()
            };
            let opening = cx.open_window(options, move |window, cx| {
                let view = cx.new(|cx| ui::MainWindow::new(state, window, cx));
                cx.new(|cx| Root::new(view, window, cx))
            });
            cx.spawn(async move |cx| {
                if let Err(e) = opening.await {
                    eprintln!("zish: cannot open the window: {e:#}");
                    cx.update(|cx| cx.quit());
                }
            })
            .detach();
            cx.activate(true);
        });
    Ok(())
}
