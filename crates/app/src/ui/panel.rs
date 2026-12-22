//! The panel under the menu-bar item: the sets, every tunnel with its
//! switch, those in trouble first, and the ways into the app and out of it.

use gpui::prelude::*;
use gpui::{
    AnyElement, App, ClickEvent, Context, ElementId, Entity, FocusHandle, FontWeight, Pixels, Size,
    Subscription, Window, div, px, size,
};
use gpui_component::{h_flex, v_flex};
use zish_core::model::{Tunnel, TunnelId, TunnelSet};
use zish_core::owner::Method;

use super::components::{button, glyph, primary_button, sub, tile, toggle, two_lines};
use super::describe::{Remedy, WAITING_FOR_WIFI, health, set_state, short_trouble, tunnel_address};
use super::icons::Glyph;
use super::palette::{Palette, apply_theme, hex, palette};
use crate::actions::{AllowLocation, LockZish, OpenSettings, OpenZish, Quit};
use crate::state::AppState;

const WIDTH: f32 = 330.;
const PADDING: f32 = 12.;
const GAP: f32 = 10.;
const TITLE: f32 = 18.;
const ROW: f32 = 44.;
/// The list's own padding and border, above and below its rows.
const LIST_EDGE: f32 = 10.;
const MENU_ROW: f32 = 28.;
const MENU_LINE: f32 = 11.;
/// A set's button, and how many rows of two are shown before they scroll.
const SET: f32 = 78.;
const SET_GAP: f32 = 8.;
const SET_ROWS: usize = 3;
/// How much of the screen's height the panel may take.
const MOST_OF_SCREEN: f32 = 0.8;

pub struct Panel {
    state: Entity<AppState>,
    screen_height: Pixels,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl Panel {
    /// How big the panel is for these tunnels: the window has to be given a
    /// size before anything is laid out. The list scrolls when it would not
    /// fit the screen.
    pub fn size(state: &AppState, screen_height: Pixels) -> Size<Pixels> {
        if state.is_locked() {
            let height = 2. * PADDING + ROW + GAP + 2. * MENU_ROW + MENU_LINE + 2.;
            return size(px(WIDTH), px(height));
        }
        let rows = state.data.tunnels.len().max(1) as f32;
        let sets = match Self::sets_height(state) {
            Some(height) => height + GAP,
            None => 0.,
        };
        // "Lock Zish" is there with the lock.
        let menu = if state.settings().lock { 5. } else { 4. } * MENU_ROW;
        let around = sets + 2. * PADDING + TITLE + GAP + LIST_EDGE + GAP + menu + MENU_LINE + 2.;
        let most = screen_height.as_f32() * MOST_OF_SCREEN;
        size(px(WIDTH), px((around + rows * ROW).min(most)))
    }

    /// The sets shown here.
    fn sets(state: &AppState) -> impl Iterator<Item = &TunnelSet> {
        state.data.sets.iter().filter(|s| s.in_menu_bar)
    }

    fn sets_height(state: &AppState) -> Option<f32> {
        let rows = Self::sets(state).count().div_ceil(2).min(SET_ROWS) as f32;
        (rows > 0.).then_some(rows * SET + (rows - 1.) * SET_GAP)
    }

    pub fn new(
        state: Entity<AppState>,
        screen_height: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        apply_theme(state.read(cx).settings().appearance, window, cx);
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let subscriptions = vec![
            cx.observe_in(&state, window, |this, state, window, cx| {
                let size = Self::size(state.read(cx), this.screen_height);
                if window.viewport_size() != size {
                    window.resize(size);
                }
                cx.notify();
            }),
            // It goes away with a click anywhere else.
            cx.observe_window_activation(window, |_, window, _| {
                if !window.is_window_active() {
                    window.remove_window();
                }
            }),
        ];
        Self {
            state,
            screen_height,
            focus,
            _subscriptions: subscriptions,
        }
    }

    /// Runs an action on a tunnel. What goes wrong shows on its row.
    fn act(
        cx: &Context<Self>,
        f: impl Fn(&mut AppState, &mut Context<AppState>) -> anyhow::Result<()> + 'static,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        cx.listener(move |this, _, _, cx| {
            let _ = this.state.update(cx, &f);
        })
    }

    /// A set as a button: blue while any of its tunnels is on.
    fn set_button(&self, p: &'static Palette, s: &TunnelSet, cx: &Context<Self>) -> AnyElement {
        let state = self.state.read(cx);
        let id = s.id;
        let on = state.on_in_set(s) > 0;
        let (fill, edge, ink, note) = if on {
            (hex(p.accent), hex(p.accent), gpui::white(), gpui::white())
        } else {
            (hex(p.card), hex(p.card_border), hex(p.text), hex(p.muted))
        };
        let icon = if on { Glyph::Stop } else { Glyph::Play };
        v_flex()
            .id(ElementId::named_usize("panel-set", id.0 as usize))
            .flex_none()
            .w(px((WIDTH - 2. * PADDING - 2. - SET_GAP) / 2.))
            .h(px(SET))
            .p(px(10.))
            .justify_between()
            .rounded(px(10.))
            .border_1()
            .border_color(edge)
            .bg(fill)
            .text_color(ink)
            .cursor_pointer()
            .hover(|s| s.opacity(0.9))
            .child(glyph(icon, 16., ink))
            .child(
                v_flex()
                    .child(
                        div()
                            .text_size(px(13.))
                            .line_height(px(17.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate()
                            .child(s.name.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .line_height(px(15.))
                            .text_color(note)
                            .child(set_state(state, s)),
                    ),
            )
            .on_click(Self::act(cx, move |s, _| s.toggle_set(id)))
            .into_any_element()
    }

    fn row(&self, p: &'static Palette, t: &Tunnel, cx: &Context<Self>) -> AnyElement {
        let state = self.state.read(cx);
        let id = t.id;
        let health = health(state, t);
        let stuck = state.needs_attention(id);
        // An address says more than "On"; anything else is worth its words.
        let line = match (&health.trouble, health.label.as_str()) {
            (Some(why), _) => short_trouble(why),
            (None, now @ ("Connecting…" | WAITING_FOR_WIFI)) => now.to_string(),
            _ => tunnel_address(t, state.data.server_name(t.server_id)),
        };
        let remedy = health.remedy.filter(|_| stuck);
        h_flex()
            .flex_none()
            .h(px(ROW))
            .px(px(8.))
            .gap(px(10.))
            .rounded(px(7.))
            .when(stuck, |d| d.bg(hex(p.bad_row)))
            .child(tile(t.icon, t.color, 26.))
            .child(two_lines(
                div().text_size(px(13.)).truncate().child(t.name.clone()),
                sub(p, line)
                    .text_size(px(11.5))
                    .text_color(hex(if health.trouble.is_some() {
                        p.tone(health.tone)
                    } else {
                        p.muted
                    }))
                    .truncate(),
            ))
            .child(match remedy {
                Some(remedy) => remedy_button(p, id, remedy, cx),
                None => toggle(
                    p,
                    ElementId::named_usize("panel-switch", id.0 as usize),
                    state.statuses.is_on(id),
                    Self::act(cx, move |s, _| s.toggle(id)),
                )
                .into_any_element(),
            })
            .into_any_element()
    }
}

fn remedy_button(
    p: &'static Palette,
    id: TunnelId,
    remedy: Remedy,
    cx: &Context<Panel>,
) -> AnyElement {
    let key = ElementId::named_usize("panel-remedy", id.0 as usize);
    match remedy {
        Remedy::SetUp => primary_button(
            p,
            key,
            "Set Up…",
            Panel::act(cx, move |s, cx| {
                s.set_up_address(id, true, cx);
                Ok(())
            }),
        ),
        Remedy::AllowLocation => button(p, key, "Allow…", |_, window, cx| {
            window.dispatch_action(Box::new(AllowLocation), cx);
        }),
        Remedy::UsePort(port) => primary_button(
            p,
            key,
            format!("Use {port}"),
            Panel::act(cx, move |s, cx| s.use_port(id, port, cx)),
        ),
        Remedy::TryNow | Remedy::TryAgain => {
            button(p, key, "Try Again", Panel::act(cx, move |s, _| s.start(id)))
        }
        // The question is asked in the main window.
        Remedy::Fix => button(
            p,
            key,
            "Fix…",
            cx.listener(move |this, _, window, cx| {
                let _ = this.state.update(cx, |s, _| s.ask_again(id));
                window.dispatch_action(Box::new(OpenZish), cx);
            }),
        ),
    }
    .into_any_element()
}

fn menu_row(
    p: &Palette,
    id: &'static str,
    label: &'static str,
    keys: &'static str,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    h_flex()
        .id(id)
        .flex_none()
        .h(px(MENU_ROW))
        .px(px(10.))
        .rounded(px(5.))
        .text_size(px(13.))
        .child(div().flex_1().child(label))
        .child(sub(p, keys))
        .map(|d| {
            if enabled {
                d.cursor_pointer()
                    .hover(|s| s.bg(hex(p.accent)).text_color(gpui::white()))
                    .on_click(on_click)
            } else {
                d.text_color(hex(p.muted)).opacity(0.6)
            }
        })
}

impl Panel {
    /// What is left of the panel while Zish is locked.
    fn render_locked(&self, p: &'static Palette, cx: &Context<Self>) -> Vec<AnyElement> {
        let unlock = primary_button(
            p,
            "panel-unlock",
            "Unlock…",
            Self::act(cx, |s, cx| {
                s.unlock(Method::TouchIdOrPassword, cx);
                Ok(())
            }),
        );
        vec![
            h_flex()
                .flex_none()
                .h(px(ROW))
                .px(px(4.))
                .gap(px(10.))
                .child(glyph(Glyph::Lock, 18., hex(p.muted)))
                .child(
                    div()
                        .flex_1()
                        .text_size(px(13.))
                        .font_weight(FontWeight::BOLD)
                        .child("Zish is locked"),
                )
                .child(unlock)
                .into_any_element(),
            v_flex()
                .flex_none()
                .child(open_row(p))
                .child(menu_line(p))
                .child(quit_row(p))
                .into_any_element(),
        ]
    }

    fn render_open(&self, p: &'static Palette, cx: &Context<Self>) -> Vec<AnyElement> {
        let state = self.state.read(cx);
        let tunnels = &state.data.tunnels;
        let on = tunnels
            .iter()
            .filter(|t| state.statuses.is_on(t.id))
            .count();
        // As in the window, but what needs the user comes first.
        let mut order: Vec<&Tunnel> = state
            .data
            .sections(|_| true)
            .into_iter()
            .flat_map(|(_, ts)| ts)
            .collect();
        order.sort_by_key(|t| !state.needs_attention(t.id));
        let mut rows: Vec<AnyElement> = order.into_iter().map(|t| self.row(p, t, cx)).collect();
        if rows.is_empty() {
            rows.push(
                h_flex()
                    .h(px(ROW))
                    .px(px(8.))
                    .text_size(px(13.))
                    .text_color(hex(p.muted))
                    .child("No tunnels yet")
                    .into_any_element(),
            );
        }

        let sets = Self::sets_height(state).map(|height| {
            h_flex()
                .id("panel-sets")
                .flex_none()
                .h(px(height))
                .overflow_y_scroll()
                .flex_wrap()
                .items_start()
                .gap(px(SET_GAP))
                .children(Self::sets(state).map(|s| self.set_button(p, s, cx)))
        });

        let title = h_flex()
            .flex_none()
            .h(px(TITLE))
            .px(px(4.))
            .child(
                div()
                    .flex_1()
                    .text_size(px(13.))
                    .font_weight(FontWeight::BOLD)
                    .child("Tunnels"),
            )
            .child(sub(p, format!("{on} of {} on", tunnels.len())));
        let list = v_flex()
            .id("panel-tunnels")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p(px(4.))
            .rounded(px(10.))
            .border_1()
            .border_color(hex(p.card_border))
            .bg(hex(p.card))
            .children(rows);
        let lock = state.settings().lock.then(|| {
            menu_row(p, "lock", "Lock Zish", "", true, |_, window, cx| {
                window.dispatch_action(Box::new(LockZish), cx);
            })
        });
        let menu = v_flex()
            .flex_none()
            .child(open_row(p))
            .child(menu_row(
                p,
                "all-off",
                "Turn All Off",
                "",
                on > 0,
                Self::act(cx, |s, _| {
                    s.stop_all();
                    Ok(())
                }),
            ))
            .child(menu_line(p))
            .child(menu_row(
                p,
                "settings",
                "Settings…",
                "⌘,",
                true,
                |_, window, cx| window.dispatch_action(Box::new(OpenSettings), cx),
            ))
            .children(lock)
            .child(quit_row(p));
        std::iter::once(title.into_any_element())
            .chain(sets.map(IntoElement::into_any_element))
            .chain([list.into_any_element(), menu.into_any_element()])
            .collect()
    }
}

fn open_row(p: &'static Palette) -> impl IntoElement {
    menu_row(p, "open", "Open Zish…", "", true, |_, window, cx| {
        window.dispatch_action(Box::new(OpenZish), cx);
    })
}

fn quit_row(p: &'static Palette) -> impl IntoElement {
    menu_row(
        p,
        "quit",
        "Quit Completely",
        "⌥⌘Q",
        true,
        |_, window, cx| {
            window.dispatch_action(Box::new(Quit), cx);
        },
    )
}

fn menu_line(p: &Palette) -> impl IntoElement + use<> {
    div()
        .flex_none()
        .h(px(1.))
        .mx(px(10.))
        .my(px(5.))
        .bg(hex(p.panel_border))
}

impl Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let parts = if self.state.read(cx).is_locked() {
            self.render_locked(p, cx)
        } else {
            self.render_open(p, cx)
        };

        v_flex()
            .size_full()
            .track_focus(&self.focus)
            .on_key_down(|ev, window, _| {
                if ev.keystroke.key == "escape" {
                    window.remove_window();
                }
            })
            .p(px(PADDING))
            .gap(px(GAP))
            .rounded(px(14.))
            .border_1()
            .border_color(hex(p.panel_border))
            .bg(hex(p.panel))
            .text_color(hex(p.text))
            .children(parts)
    }
}
