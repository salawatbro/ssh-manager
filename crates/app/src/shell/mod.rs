//! The app around its views: the menu-bar item, the main window's coming
//! and going, the panel under the item, the menus and quitting.
//!
//! The tunnels belong to [`AppState`], which lives here, not in a window:
//! closing the main window leaves them on, and so does ⌘Q, which only closes
//! the windows; ⌥⌘Q and the panel quit for real. While no window is open Zish is
//! only in the menu bar, without a Dock icon unless the user wants one.

mod hotkey;
mod location;
mod notifications;
mod status_item;

use std::time::{Duration, Instant};

use futures::StreamExt as _;
use futures::channel::mpsc;
use gpui::{
    ActivationPolicy, AnyView, App, AppContext as _, Bounds, DisplayId, Entity, Global, KeyBinding,
    Menu, MenuItem, OsAction, Pixels, Size, Styled as _, Window, WindowBackgroundAppearance,
    WindowBounds, WindowHandle, WindowId, WindowKind, WindowOptions, point, px, size,
};
use gpui_component::input::{Copy, Cut, Paste, Redo, SelectAll, Undo};
use gpui_component::{Root, TitleBar};

pub use status_item::{Anchor, Badge, StatusItem};

use hotkey::Shortcuts;
use location::Location;
use notifications::{About, Notifications};
use zish_core::login_item;

use crate::actions::{
    AllowLocation, CheckNotifications, CloseWindow, HideZish, KeepInMenuBar, LockZish,
    OpenSettings, OpenZish, Quit,
};
use crate::state::{AppState, Permission, Target};
use crate::ui::{LockScreen, MainWindow, Panel, SettingsWindow};

/// The gap between the menu bar and the panel, and to the screen's edges.
const GAP: f64 = 6.;
const EDGE: f64 = 8.;
/// Where the user allows an app to know the location.
const LOCATION_SETTINGS: &str =
    "x-apple.systempreferences:com.apple.preference.security?Privacy_LocationServices";
/// A click on the item takes the focus from an open panel, which closes it,
/// before the item hears of the click: a click this soon after means "close",
/// not "open again".
const REOPEN_PAUSE: Duration = Duration::from_millis(250);

struct Shell {
    state: Entity<AppState>,
    /// `None` where there is no menu bar (tests).
    item: Option<StatusItem>,
    shortcuts: Shortcuts,
    /// `None` without an app bundle.
    notifications: Option<Notifications>,
    /// The same.
    location: Option<Location>,
    /// The user was asked to allow them, in this run.
    asked: bool,
    main: Option<WindowHandle<Root>>,
    settings: Option<WindowHandle<Root>>,
    panel: Option<WindowHandle<Root>>,
    panel_closed: Option<Instant>,
    /// Whether the windows show the lock, as the state had it last.
    locked: bool,
}

impl Global for Shell {}

/// What arrives from the system, on any thread or inside AppKit's event
/// handling, for the app to act on in its own time.
enum Message {
    /// The menu-bar item was clicked, or a shortcut pressed.
    Press(Target),
    /// A notification was clicked.
    Reveal(About),
    Notifications(Permission),
    Location(Permission),
}

/// Sets the app up around its state and opens the main window, unless macOS
/// opened Zish at login: then it only takes its place in the menu bar.
pub fn start(state: Entity<AppState>, cx: &mut App) {
    let (sender, mut messages) = mpsc::unbounded();
    let send = move |m: Message| {
        let _ = sender.unbounded_send(m);
    };
    let shortcuts = Shortcuts::new({
        let send = send.clone();
        move |target| send(Message::Press(target))
    });
    let notifications = Notifications::new(
        {
            let send = send.clone();
            move |about| send(Message::Reveal(about))
        },
        {
            let send = send.clone();
            move |permission| send(Message::Notifications(permission))
        },
    );
    let location = Location::new({
        let send = send.clone();
        move |permission| send(Message::Location(permission))
    });
    let item = StatusItem::new(move || send(Message::Press(Target::Panel)));
    cx.spawn(async move |cx| {
        while let Some(message) = messages.next().await {
            cx.update(|cx| receive(message, cx));
        }
    })
    .detach();

    cx.observe(&state, |state, cx| {
        let badge = badge(state.read(cx));
        if let Some(item) = &cx.global::<Shell>().item {
            item.show(badge);
        }
        hold_shortcuts(&state, cx);
        follow_lock(&state, cx);
        notify(&state, cx);
    })
    .detach();
    let locked = state.read(cx).is_locked();
    cx.set_global(Shell {
        state: state.clone(),
        item,
        shortcuts,
        notifications,
        location,
        asked: false,
        main: None,
        settings: None,
        panel: None,
        panel_closed: None,
        locked,
    });
    cx.on_window_closed(window_closed).detach();

    cx.on_action(|_: &OpenZish, cx| open_main(cx));
    cx.on_action(|_: &OpenSettings, cx| open_settings(cx));
    cx.on_action(|_: &CheckNotifications, cx| {
        if let Some(n) = &cx.global::<Shell>().notifications {
            n.check();
        }
    });
    cx.on_action(|_: &AllowLocation, cx| {
        let shell = cx.global::<Shell>();
        match (shell.state.read(cx).location(), &shell.location) {
            (Permission::NotAsked, Some(location)) => location.ask(),
            (Permission::Denied, _) => cx.open_url(LOCATION_SETTINGS),
            _ => {}
        }
    });
    cx.on_action(|_: &LockZish, cx| {
        let state = cx.global::<Shell>().state.clone();
        state.update(cx, |s, cx| s.lock(cx));
    });
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.on_action(|_: &KeepInMenuBar, cx| {
        // Without a menu bar item there would be no way back.
        if cx.global::<Shell>().item.is_none() {
            return cx.quit();
        }
        // The window the keys were pressed in is busy until they are handled.
        cx.defer(close_windows);
    });
    cx.on_action(|_: &HideZish, cx| cx.hide());
    cx.on_action(|_: &CloseWindow, cx| {
        if let Some(window) = cx.active_window() {
            let _ = window.update(cx, |_, window, _| window.remove_window());
        }
    });
    cx.bind_keys([
        KeyBinding::new("cmd-,", OpenSettings, None),
        KeyBinding::new("cmd-q", KeepInMenuBar, None),
        KeyBinding::new("alt-cmd-q", Quit, None),
        KeyBinding::new("cmd-w", CloseWindow, None),
        KeyBinding::new("cmd-h", HideZish, None),
    ]);
    cx.set_menus(menus());
    hold_shortcuts(&state, cx);
    let has_item = cx.global::<Shell>().item.is_some();
    if has_item && login_item::opened_at_login() {
        show_in_dock(cx);
    } else {
        open_main(cx);
    }
}

fn receive(message: Message, cx: &mut App) {
    let state = cx.global::<Shell>().state.clone();
    match message {
        Message::Press(Target::Panel) => toggle_panel(cx),
        // Whoever is at the keys may not be the owner.
        Message::Press(Target::Set(_)) if state.read(cx).is_locked() => {}
        Message::Press(Target::Set(id)) => state.update(cx, |s, cx| {
            s.failure = s.toggle_set(id).err().map(|e| e.to_string());
            cx.notify();
        }),
        Message::Reveal(about) => {
            if let About::Tunnel(id) | About::Rule(id) = about {
                state.update(cx, |s, cx| {
                    s.reveal = Some(id);
                    cx.notify();
                });
            }
            open_main(cx);
        }
        Message::Notifications(permission) => state.update(cx, |s, cx| {
            s.notifications = permission;
            cx.notify();
        }),
        Message::Location(permission) => {
            state.update(cx, |s, cx| s.set_location(permission, cx));
        }
    }
}

/// Tells the user what became of the tunnels, unless they are looking at
/// them.
fn notify(state: &Entity<AppState>, cx: &mut App) {
    let alerts = state.update(cx, |s, _| std::mem::take(&mut s.alerts));
    let shell = cx.global::<Shell>();
    let Some(notifications) = &shell.notifications else {
        return;
    };
    let front = cx.active_window().map(|w| w.window_id());
    let mut open = [shell.main, shell.panel].into_iter().flatten();
    let looking = open.any(|w| Some(w.window_id()) == front);
    let s = state.read(cx);
    notifications.tell(s, alerts, looking);

    // macOS asks the user once there is something it could be about.
    let settings = s.settings();
    let wanted = settings.notify_stopped || settings.notify_back || settings.notify_wifi;
    let mut tunnels = s.data.tunnels.iter();
    if wanted
        && !shell.asked
        && s.notifications == Permission::NotAsked
        && tunnels.any(|t| s.statuses.is_on(t.id))
    {
        notifications.ask();
        cx.global_mut::<Shell>().asked = true;
    }
}

/// Keeps the system-wide shortcuts what the settings and the sets say.
fn hold_shortcuts(state: &Entity<AppState>, cx: &mut App) {
    let wanted = state.read(cx).shortcuts();
    if let Some(taken) = cx.global_mut::<Shell>().shortcuts.hold(wanted) {
        state.update(cx, |s, cx| s.set_shortcuts_taken(taken, cx));
    }
}

/// With a window Zish is an app like others: in the Dock and in ⌘Tab.
/// Without one, only if the user wants it there.
fn show_in_dock(cx: &mut App) {
    let shell = cx.global::<Shell>();
    let shown = shell.main.is_some()
        || shell.settings.is_some()
        || shell.state.read(cx).settings().show_in_dock;
    cx.set_activation_policy(if shown {
        ActivationPolicy::Regular
    } else {
        ActivationPolicy::Accessory
    });
}

/// Shows the main window: the open one, or a new one.
pub fn open_main(cx: &mut App) {
    let shell = cx.global::<Shell>();
    let (state, main) = (shell.state.clone(), shell.main);
    if bring_forward(main, cx) {
        return;
    }
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::centered(None, size(px(1180.), px(780.)), cx)),
        window_min_size: Some(size(px(760.), px(480.))),
        ..TitleBar::window_options()
    };
    open(
        cx,
        options,
        "the window",
        |shell| &mut shell.main,
        move |window, cx| main_view(state, window, cx),
    );
}

/// What the main window shows: the lock while it is closed.
fn main_view(state: Entity<AppState>, window: &mut Window, cx: &mut App) -> AnyView {
    if state.read(cx).is_locked() {
        cx.new(|cx| LockScreen::new(state, window, cx)).into()
    } else {
        cx.new(|cx| MainWindow::new(state, window, cx)).into()
    }
}

/// Puts the lock in the place of everything the windows show, or takes it
/// away. The old content is dropped with its forms and dialogs: nothing of it
/// stays under the lock.
fn follow_lock(state: &Entity<AppState>, cx: &mut App) {
    let locked = state.read(cx).is_locked();
    let shell = cx.global_mut::<Shell>();
    if std::mem::replace(&mut shell.locked, locked) == locked {
        return;
    }
    let (main, others) = (shell.main, [shell.settings, shell.panel]);
    if locked {
        for w in others.into_iter().flatten() {
            let _ = w.update(cx, |_, window, _| window.remove_window());
        }
    }
    if let Some(w) = main {
        let state = state.clone();
        let _ = w.update(cx, |_, window, cx| {
            window.replace_root(cx, |window, cx| {
                let view = main_view(state, window, cx);
                Root::new(view, window, cx)
            });
        });
    }
}

/// Shows the Settings window: the open one, or a new one.
pub fn open_settings(cx: &mut App) {
    let shell = cx.global::<Shell>();
    let (state, settings) = (shell.state.clone(), shell.settings);
    if state.read(cx).is_locked() {
        return open_main(cx);
    }
    if bring_forward(settings, cx) {
        return;
    }
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::centered(None, SettingsWindow::SIZE, cx)),
        is_resizable: false,
        is_minimizable: false,
        ..TitleBar::window_options()
    };
    open(
        cx,
        options,
        "the settings",
        |shell| &mut shell.settings,
        move |window, cx| cx.new(|cx| SettingsWindow::new(state, window, cx)).into(),
    );
}

/// Makes Zish the app in front, with this window if it is open; `false` when
/// it has to be opened.
fn bring_forward(window: Option<WindowHandle<Root>>, cx: &mut App) -> bool {
    cx.set_activation_policy(ActivationPolicy::Regular);
    let shown = window.is_some_and(|w| {
        w.update(cx, |_, window, _| window.activate_window())
            .is_ok()
    });
    cx.activate(true);
    shown
}

fn toggle_panel(cx: &mut App) {
    let shell = cx.global_mut::<Shell>();
    if let Some(panel) = shell.panel.take() {
        let _ = panel.update(cx, |_, window, _| window.remove_window());
        return;
    }
    let just_closed = shell
        .panel_closed
        .take()
        .is_some_and(|at| at.elapsed() < REOPEN_PAUSE);
    let Some(anchor) = shell.item.as_ref().and_then(StatusItem::anchor) else {
        return;
    };
    if just_closed {
        return;
    }
    let state = shell.state.clone();
    let size = Panel::size(state.read(cx), px(anchor.screen_height as f32));
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(place(&anchor, size))),
        display_id: Some(DisplayId::new(u64::from(anchor.display))),
        titlebar: None,
        kind: WindowKind::PopUp,
        window_background: WindowBackgroundAppearance::Transparent,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        ..Default::default()
    };
    let height = px(anchor.screen_height as f32);
    open(
        cx,
        options,
        "the panel",
        |shell| &mut shell.panel,
        move |window, cx| cx.new(|cx| Panel::new(state, height, window, cx)).into(),
    );
}

/// Opens a window and remembers it in its place of the shell.
fn open(
    cx: &mut App,
    options: WindowOptions,
    what: &'static str,
    slot: fn(&mut Shell) -> &mut Option<WindowHandle<Root>>,
    view: impl FnOnce(&mut Window, &mut App) -> AnyView + 'static,
) {
    let see_through = options.window_background != WindowBackgroundAppearance::Opaque;
    let opening = cx.open_window(options, move |window, cx| {
        let view = view(window, cx);
        cx.new(|cx| {
            let root = Root::new(view, window, cx);
            // The panel draws its own rounded shape.
            if see_through {
                root.bg(gpui::transparent_black())
            } else {
                root
            }
        })
    });
    cx.spawn(async move |cx| match opening.await {
        Ok(handle) => cx.update(|cx| *slot(cx.global_mut::<Shell>()) = Some(handle)),
        Err(e) => eprintln!("zish: cannot open {what}: {e:#}"),
    })
    .detach();
}

/// Closes everything Zish shows; the tunnels are not a window's, and stay on.
pub fn close_windows(cx: &mut App) {
    let shell = cx.global::<Shell>();
    let open = [shell.main, shell.settings, shell.panel];
    for w in open.into_iter().flatten() {
        let _ = w.update(cx, |_, window, _| window.remove_window());
    }
}

fn window_closed(cx: &mut App, id: WindowId) {
    let shell = cx.global_mut::<Shell>();
    if shell.panel.is_some_and(|w| w.window_id() == id) {
        shell.panel = None;
        shell.panel_closed = Some(Instant::now());
    }
    let shown = |w: &mut WindowHandle<Root>| w.window_id() == id;
    let main = shell.main.take_if(shown).is_some();
    if main || shell.settings.take_if(shown).is_some() {
        // Without a menu bar item there would be no way back.
        if main && shell.item.is_none() {
            cx.quit();
        } else {
            show_in_dock(cx);
        }
    }
}

fn badge(state: &AppState) -> Badge {
    let tunnels = || state.data.tunnels.iter();
    Badge {
        on: tunnels().filter(|t| state.statuses.is_on(t.id)).count(),
        attention: tunnels().any(|t| state.needs_attention(t.id)),
    }
}

/// The panel's place: centred under the item, inside its screen.
fn place(a: &Anchor, panel: Size<Pixels>) -> Bounds<Pixels> {
    let width = f64::from(panel.width.as_f32());
    let rightmost = (a.screen_width - width - EDGE).max(EDGE);
    let x = (a.center_x - width / 2.).clamp(EDGE, rightmost);
    Bounds {
        origin: point(px(x as f32), px((a.bottom + GAP) as f32)),
        size: panel,
    }
}

fn menus() -> Vec<Menu> {
    let menu = |name: &'static str, items| Menu {
        name: name.into(),
        items,
        disabled: false,
    };
    vec![
        menu(
            "Zish",
            vec![
                MenuItem::action("Settings…", OpenSettings),
                MenuItem::separator(),
                MenuItem::action("Hide Zish", HideZish),
                MenuItem::separator(),
                MenuItem::action("Quit and Keep Tunnels On", KeepInMenuBar),
                MenuItem::action("Quit Completely", Quit),
            ],
        ),
        menu(
            "Edit",
            vec![
                MenuItem::os_action("Undo", Undo, OsAction::Undo),
                MenuItem::os_action("Redo", Redo, OsAction::Redo),
                MenuItem::separator(),
                MenuItem::os_action("Cut", Cut, OsAction::Cut),
                MenuItem::os_action("Copy", Copy, OsAction::Copy),
                MenuItem::os_action("Paste", Paste, OsAction::Paste),
                MenuItem::os_action("Select All", SelectAll, OsAction::SelectAll),
            ],
        ),
        menu(
            "Window",
            vec![
                MenuItem::action("Close", CloseWindow),
                MenuItem::action("Main Window", OpenZish),
            ],
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_panel_stays_on_its_screen() {
        let anchor = |center_x| Anchor {
            display: 1,
            screen_width: 1512.,
            screen_height: 982.,
            center_x,
            bottom: 33.,
        };
        let x = |center| place(&anchor(center), size(px(330.), px(400.))).origin.x;
        assert_eq!(x(800.), px(635.));
        assert_eq!(x(1500.), px(1174.), "against the right edge");
        assert_eq!(x(20.), px(8.));
        let y = place(&anchor(800.), size(px(330.), px(400.))).origin.y;
        assert_eq!(y, px(39.));
    }
}
