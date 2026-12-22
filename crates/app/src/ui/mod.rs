//! The interface. [`MainWindow`] is the window; each screen adds its own
//! `impl MainWindow` block in its module (`sidebar`, `tunnels`, `servers`,
//! `first_run`), and the sheets (`sheets`) are views of their own, shown in
//! dialogs. [`SettingsWindow`] and [`Panel`] are windows of their own,
//! and [`LockScreen`] takes the main window's place. Shared widgets are in `components`; words and numbers in
//! `describe` and `format`; colours in `palette`; icons in `icons`.

mod components;
pub mod describe;
mod first_run;
pub mod format;
pub mod icons;
mod lock_screen;
pub mod palette;
mod panel;
mod recorder;
mod route;
mod servers;
mod settings;
mod sheets;
mod sidebar;
mod testing;
mod tunnels;
mod window;

pub use lock_screen::LockScreen;
pub use panel::Panel;
pub use settings::SettingsWindow;
pub use window::MainWindow;
