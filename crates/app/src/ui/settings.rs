//! The Settings window: a tab for each subject, every change saved at once.

use std::time::Duration;

use anyhow::Result;
use gpui::prelude::*;
use gpui::{
    Anchor, AnyElement, App, Background, Context, Entity, FontWeight, Pixels, Size, Subscription,
    Window, div, linear_color_stop, linear_gradient, px, size,
};
use gpui_component::button::Button;
use gpui_component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_component::notification::Notification;
use gpui_component::{Sizable as _, WindowExt as _, h_flex, v_flex};
use zish_core::login_item::LoginItem;
use zish_core::model::{Appearance, Settings};

use super::components::{
    button, card, card_row, drag_region, glyph, mono, section_title, sub, toggle, two_lines,
};
use super::icons::Glyph;
use super::palette::{Palette, apply_theme, hex, palette};
use super::recorder::{HOW, Recorded, button_label, record};
use crate::actions::CheckNotifications;
use crate::state::{AppState, Permission, Target};

const WIDTH: f32 = 640.;
const ROW: f32 = 52.;
/// Zish's page in System Settings.
const MACOS_NOTIFICATIONS: &str =
    "x-apple.systempreferences:com.apple.Notifications-Settings.extension?id=uz.salawat.zish";

/// The choices for the longest pause between two tries.
const WAITS: [(u64, &str); 4] = [
    (30, "30 seconds"),
    (60, "1 minute"),
    (300, "5 minutes"),
    (900, "15 minutes"),
];

/// The choices for how long history is kept, in days.
const KEEP: [(u64, &str); 5] = [
    (7, "7 days"),
    (30, "30 days"),
    (90, "90 days"),
    (365, "1 year"),
    (0, "Forever"),
];

/// The choices for how long the Mac may be left alone, in minutes.
const LOCK_AFTER: [(u64, &str); 6] = [
    (1, "1 minute idle"),
    (5, "5 minutes idle"),
    (15, "15 minutes idle"),
    (30, "30 minutes idle"),
    (60, "1 hour idle"),
    (0, "Never"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tab {
    General,
    Tunnels,
    Notifications,
    Security,
}

impl Tab {
    const ALL: [Tab; 4] = [
        Tab::General,
        Tab::Tunnels,
        Tab::Notifications,
        Tab::Security,
    ];

    fn label(self) -> &'static str {
        match self {
            Tab::General => "General",
            Tab::Tunnels => "Tunnels",
            Tab::Notifications => "Notifications",
            Tab::Security => "Security",
        }
    }

    fn icon(self) -> Glyph {
        match self {
            Tab::General => Glyph::Gear,
            Tab::Tunnels => Glyph::Tunnel,
            Tab::Notifications => Glyph::Bell,
            Tab::Security => Glyph::Shield,
        }
    }

    /// The window is as high as the tab needs; change it with the rows.
    const fn height(self) -> f32 {
        match self {
            Tab::General => 480.,
            Tab::Tunnels => 457.,
            Tab::Notifications => 473.,
            // With every row of the lock: the window does not jump when it is
            // turned on.
            Tab::Security => 524.,
        }
    }
}

pub struct SettingsWindow {
    state: Entity<AppState>,
    tab: Tab,
    /// Listens for the new shortcut while the user is asked for it.
    recording: Option<Subscription>,
    _subscriptions: Vec<Subscription>,
}

impl SettingsWindow {
    /// The size it opens with.
    pub const SIZE: Size<Pixels> = size(px(WIDTH), px(Tab::General.height()));

    pub fn new(state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        apply_theme(state.read(cx).settings().appearance, window, cx);
        state.update(cx, AppState::refresh_login_item);
        let subscriptions = vec![
            cx.observe_window_appearance(window, |this, window, cx| {
                apply_theme(this.state.read(cx).settings().appearance, window, cx);
            }),
            cx.observe_in(&state, window, |this, _, window, cx| {
                // One that came after its click; the window in front shows it.
                if window.is_window_active()
                    && let Some(e) = this.state.update(cx, |s, _| s.failure.take())
                {
                    window.push_notification(Notification::error(e), cx);
                }
                cx.notify();
            }),
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    // Back from System Settings, maybe.
                    this.state.update(cx, AppState::refresh_login_item);
                    window.dispatch_action(Box::new(CheckNotifications), cx);
                } else {
                    this.recording = None;
                    cx.notify();
                }
            }),
        ];
        Self {
            state,
            tab: Tab::General,
            recording: None,
            _subscriptions: subscriptions,
        }
    }

    fn pick_tab(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        self.tab = tab;
        self.recording = None;
        window.resize(size(px(WIDTH), px(tab.height())));
        cx.notify();
    }

    fn act(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut AppState, &mut Context<AppState>) -> Result<()>,
    ) {
        if let Err(e) = self.state.update(cx, f) {
            window.push_notification(Notification::error(e.to_string()), cx);
        }
    }

    fn change(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Settings),
    ) {
        self.act(window, cx, |s, cx| s.change_settings(f, cx));
    }

    fn pick_look(&mut self, look: Appearance, window: &mut Window, cx: &mut Context<Self>) {
        self.change(window, cx, |s| s.appearance = look);
        // The theme is the whole app's.
        apply_theme(look, window, cx);
        cx.refresh_windows();
    }

    /// Asks for the panel's shortcut; asked again, stops asking.
    fn record(&mut self, cx: &mut Context<Self>) {
        self.recording = match self.recording.take() {
            Some(_) => None,
            None => Some(record(cx, Self::recorded)),
        };
        cx.notify();
    }

    fn recorded(&mut self, answer: Recorded, window: &mut Window, cx: &mut Context<Self>) {
        self.recording = None;
        cx.notify();
        let Recorded::Keys(keys) = answer else {
            return;
        };
        if let Some(user) = self.state.read(cx).shortcut_user(&keys, Target::Panel) {
            let text = format!("{user} uses these keys.");
            window.push_notification(Notification::error(text), cx);
            return;
        }
        self.change(window, cx, |s| s.panel_shortcut = keys);
    }

    fn render_header(&self, p: &'static Palette, cx: &Context<Self>) -> impl IntoElement {
        let tabs = Tab::ALL.map(|tab| {
            let on = tab == self.tab;
            let color = hex(if on { p.accent_text } else { p.body_text });
            v_flex()
                .id(tab.label())
                .w(px(88.))
                .h(px(54.))
                .items_center()
                .justify_center()
                .gap(px(3.))
                .rounded(px(7.))
                .text_size(px(11.5))
                .text_color(color)
                .cursor_pointer()
                .when(on, |d| d.bg(hex(p.search)).font_weight(FontWeight::MEDIUM))
                .child(glyph(tab.icon(), 22., color))
                .child(tab.label())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.pick_tab(tab, window, cx);
                }))
        });
        v_flex()
            .flex_none()
            .items_center()
            .pb(px(8.))
            .bg(hex(p.sidebar))
            .border_b_1()
            .border_color(hex(p.sidebar_border))
            .child(
                drag_region()
                    .w_full()
                    .h(px(36.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.tab.label()),
            )
            .child(h_flex().gap(px(4.)).children(tabs))
    }

    fn render_general(&self, p: &'static Palette, cx: &Context<Self>) -> Vec<AnyElement> {
        let state = self.state.read(cx);
        let settings = state.settings();
        let looks = Appearance::ALL.iter().map(|&look| {
            let on = settings.appearance == look;
            v_flex()
                .id(look.as_str())
                .items_center()
                .gap(px(6.))
                .cursor_pointer()
                .child(
                    div()
                        .p(px(2.))
                        .rounded(px(9.))
                        .border_2()
                        .border_color(if on {
                            hex(p.accent)
                        } else {
                            gpui::transparent_black()
                        })
                        .child(
                            div()
                                .w(px(76.))
                                .h(px(50.))
                                .rounded(px(6.))
                                .border_1()
                                .border_color(hex(p.field_border))
                                .bg(thumbnail(look)),
                        ),
                )
                .child(div().text_size(px(12.)).child(look.label()))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.pick_look(look, window, cx);
                }))
        });

        let login = state.login_item();
        let note = match login {
            LoginItem::On | LoginItem::Off => "Tunnels set to “With the Mac” turn on then",
            LoginItem::NeedsApproval => "Allow Zish in System Settings to finish",
            LoginItem::Unavailable => "Works once Zish is in the Applications folder",
        };
        let opens = matches!(login, LoginItem::On | LoginItem::NeedsApproval);
        let login_switch = toggle(
            p,
            "open-at-login",
            opens,
            cx.listener(move |this, _, window, cx| {
                if login != LoginItem::Unavailable {
                    this.act(window, cx, |s, cx| s.set_open_at_login(!opens, cx));
                }
            }),
        );

        let recording = self.recording.is_some();
        let keys = button_label(&settings.panel_shortcut, recording, "None");
        let label = "Shortcut to open the menu-bar panel";
        let shortcut_label = if recording {
            noted(p, label, HOW)
        } else if state.shortcut_taken(Target::Panel) {
            two_lines(
                label,
                sub(p, "Another app uses these keys").text_color(hex(p.bad_text)),
            )
        } else {
            plain(label)
        };

        vec![
            section_title(p, "Appearance"),
            card(p)
                .child(
                    h_flex()
                        .justify_center()
                        .gap(px(22.))
                        .py(px(14.))
                        .children(looks),
                )
                .into_any_element(),
            section_title(p, "Startup"),
            card(p)
                .child(
                    row(p, true, noted(p, "Open at login", note))
                        .when(login == LoginItem::NeedsApproval, |d| {
                            d.child(button(
                                p,
                                "allow-login",
                                "Open…",
                                cx.listener(|this, _, _, cx| {
                                    this.state.read(cx).open_login_settings();
                                }),
                            ))
                        })
                        .child(
                            div()
                                .when(login == LoginItem::Unavailable, |d| d.opacity(0.5))
                                .child(login_switch),
                        ),
                )
                .child(
                    row(
                        p,
                        false,
                        noted(
                            p,
                            "Show in the Dock",
                            "Also while no window is open. The menu-bar icon is always there",
                        ),
                    )
                    .child(toggle(
                        p,
                        "show-in-dock",
                        settings.show_in_dock,
                        cx.listener(|this, _, window, cx| {
                            this.change(window, cx, |s| s.show_in_dock = !s.show_in_dock);
                        }),
                    )),
                )
                .child(row(p, false, shortcut_label).child(button(
                    p,
                    "shortcut",
                    keys,
                    cx.listener(|this, _, _, cx| this.record(cx)),
                )))
                .into_any_element(),
        ]
    }

    /// A button that opens a menu of values for a setting.
    fn choice(
        &self,
        id: &'static str,
        choices: &'static [(u64, &'static str)],
        now: u64,
        set: fn(&mut Settings, u64),
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let chosen = choices.iter().find(|(value, _)| *value == now);
        let view = cx.entity();
        Button::new(id)
            .small()
            .outline()
            .label(chosen.map_or_else(|| now.to_string(), |(_, label)| label.to_string()))
            .dropdown_caret(true)
            // Upwards: below there is no room left in the window.
            .dropdown_menu_with_anchor(Anchor::BottomRight, move |menu, _, _| {
                choices.iter().fold(menu, |menu, &(value, label)| {
                    let view = view.clone();
                    menu.item(PopupMenuItem::new(label).checked(value == now).on_click(
                        move |_, window, cx| {
                            view.update(cx, |this, cx| {
                                this.change(window, cx, |s| set(s, value));
                            });
                        },
                    ))
                })
            })
    }

    fn render_tunnels(&self, p: &'static Palette, cx: &Context<Self>) -> Vec<AnyElement> {
        let settings = self.state.read(cx).settings();
        let waits = self.choice(
            "longest-wait",
            &WAITS,
            settings.longest_wait.as_secs(),
            |s, secs| s.longest_wait = Duration::from_secs(secs),
            cx,
        );
        let keep = self.choice(
            "keep-history",
            &KEEP,
            u64::from(settings.keep_history),
            |s, days| s.keep_history = u32::try_from(days).unwrap_or(0),
            cx,
        );
        vec![
            section_title(p, "For new tunnels"),
            card(p)
                .child(
                    row(
                        p,
                        true,
                        noted(p, "Reconnect by itself", "After sleep or a lost connection"),
                    )
                    .child(toggle(
                        p,
                        "new-reconnect",
                        settings.new_tunnels_reconnect,
                        cx.listener(|this, _, window, cx| {
                            this.change(window, cx, |s| {
                                s.new_tunnels_reconnect = !s.new_tunnels_reconnect;
                            });
                        }),
                    )),
                )
                .into_any_element(),
            section_title(p, "When something goes wrong"),
            card(p)
                .child(
                    row(p, true, plain("Suggest a free port when one is busy")).child(toggle(
                        p,
                        "suggest-port",
                        settings.suggest_port,
                        cx.listener(|this, _, window, cx| {
                            this.change(window, cx, |s| s.suggest_port = !s.suggest_port);
                        }),
                    )),
                )
                .child(row(p, false, plain("Longest wait between tries")).child(waits))
                .into_any_element(),
            section_title(p, "Data"),
            card(p)
                .child(row(p, true, plain("Keep history for")).child(keep))
                .into_any_element(),
        ]
    }

    fn render_notifications(&self, p: &'static Palette, cx: &Context<Self>) -> Vec<AnyElement> {
        let state = self.state.read(cx);
        let settings = state.settings();
        let switch = |id: &'static str, on: bool, set: fn(&mut Settings, bool)| {
            toggle(
                p,
                id,
                on,
                cx.listener(move |this, _, window, cx| {
                    this.change(window, cx, |s| set(s, !on));
                }),
            )
        };
        let (note, color) = match state.notifications {
            Permission::Allowed => ("Banners, Focus and lock screen", p.muted),
            Permission::NotAsked => ("macOS asks you when the first tunnel is on", p.muted),
            Permission::Denied => ("Turned off there: nothing is shown", p.bad_text),
            Permission::Unavailable => ("They work in the Zish app only", p.muted),
        };
        vec![
            section_title(p, "Tell me when"),
            card(p)
                .child(
                    row(
                        p,
                        true,
                        noted(
                            p,
                            "A tunnel stops working",
                            "Not for an interruption of a few seconds",
                        ),
                    )
                    .child(switch(
                        "notify-stopped",
                        settings.notify_stopped,
                        |s, on| {
                            s.notify_stopped = on;
                        },
                    )),
                )
                .child(row(p, false, plain("It comes back")).child(switch(
                    "notify-back",
                    settings.notify_back,
                    |s, on| s.notify_back = on,
                )))
                .child(
                    row(p, false, plain("A Wi-Fi rule turns a tunnel on or off")).child(switch(
                        "notify-wifi",
                        settings.notify_wifi,
                        |s, on| s.notify_wifi = on,
                    )),
                )
                .into_any_element(),
            section_title(p, "Style"),
            card(p)
                .child(row(p, true, plain("Play a sound")).child(switch(
                    "notify-sound",
                    settings.notify_sound,
                    |s, on| s.notify_sound = on,
                )))
                .child(
                    row(
                        p,
                        false,
                        two_lines(
                            "macOS notification settings",
                            sub(p, note).text_color(hex(color)),
                        ),
                    )
                    .child(button(
                        p,
                        "macos-notifications",
                        "Open…",
                        |_, _, cx| {
                            cx.open_url(MACOS_NOTIFICATIONS);
                        },
                    )),
                )
                .into_any_element(),
        ]
    }
}

/// A setting's row; its control goes in after the label.
fn row(p: &Palette, first: bool, label: impl IntoElement) -> gpui::Div {
    card_row(p, first).h(px(ROW)).child(label)
}

fn plain(label: &'static str) -> gpui::Div {
    div().flex_1().child(label)
}

fn noted(p: &Palette, label: &'static str, note: &'static str) -> gpui::Div {
    two_lines(label, sub(p, note))
}

/// What an appearance looks like, in one small rectangle.
fn thumbnail(look: Appearance) -> Background {
    let (light, dark) = (hex(0xf5f5f7), hex(0x1c1c1e));
    match look {
        Appearance::Light => light.into(),
        Appearance::Dark => dark.into(),
        Appearance::Auto => linear_gradient(
            135.,
            linear_color_stop(light, 0.5),
            linear_color_stop(dark, 0.501),
        ),
    }
}

impl SettingsWindow {
    fn render_security(&self, p: &'static Palette, cx: &Context<Self>) -> Vec<AnyElement> {
        let state = self.state.read(cx);
        let settings = state.settings();
        let on = settings.lock;
        let mut lock =
            card(p).child(
                row(
                    p,
                    true,
                    noted(
                        p,
                        "Lock Zish",
                        "macOS asks for Touch ID or your password to open it",
                    ),
                )
                .child(div().when(state.is_unlocking(), |d| d.opacity(0.5)).child(
                    toggle(
                        p,
                        "lock",
                        on,
                        cx.listener(move |this, _, _, cx| {
                            this.state.update(cx, |s, cx| s.use_lock(!on, cx));
                        }),
                    ),
                )),
            );
        if on {
            let after = self.choice(
                "lock-after",
                &LOCK_AFTER,
                u64::from(settings.lock_after),
                |s, minutes| s.lock_after = u32::try_from(minutes).unwrap_or(0),
                cx,
            );
            lock = lock
                .child(row(p, false, plain("Lock after")).child(after))
                .child(
                    row(p, false, plain("Lock when the Mac sleeps")).child(toggle(
                        p,
                        "lock-on-sleep",
                        settings.lock_on_sleep,
                        cx.listener(|this, _, window, cx| {
                            this.change(window, cx, |s| s.lock_on_sleep = !s.lock_on_sleep);
                        }),
                    )),
                )
                .child(
                    row(
                        p,
                        false,
                        noted(
                            p,
                            "Keep tunnels on while locked",
                            "When off, locking Zish turns every tunnel off",
                        ),
                    )
                    .child(toggle(
                        p,
                        "lock-keeps-tunnels",
                        settings.lock_keeps_tunnels,
                        cx.listener(|this, _, window, cx| {
                            this.change(window, cx, |s| {
                                s.lock_keeps_tunnels = !s.lock_keeps_tunnels;
                            });
                        }),
                    )),
                );
        }
        vec![
            section_title(p, "Lock"),
            lock.into_any_element(),
            section_title(p, "Passwords and keys"),
            card(p)
                .child(
                    row(
                        p,
                        true,
                        noted(
                            p,
                            "Passwords are stored in",
                            "Never in files, exports or logs",
                        ),
                    )
                    .child(sub(p, "Your Mac’s Keychain")),
                )
                .child(
                    row(p, false, plain("Host keys are checked with"))
                        .child(mono("~/.ssh/known_hosts").text_color(hex(p.muted))),
                )
                .into_any_element(),
        ]
    }
}

impl Render for SettingsWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx as &App);
        let body = match self.tab {
            Tab::General => self.render_general(p, cx),
            Tab::Tunnels => self.render_tunnels(p, cx),
            Tab::Notifications => self.render_notifications(p, cx),
            Tab::Security => self.render_security(p, cx),
        };
        v_flex()
            .size_full()
            .bg(hex(p.content))
            .text_color(hex(p.text))
            .text_size(px(13.))
            .child(self.render_header(p, cx))
            .child(
                v_flex()
                    .id("settings-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(24.))
                    .pt(px(4.))
                    .pb(px(24.))
                    .children(body),
            )
    }
}
