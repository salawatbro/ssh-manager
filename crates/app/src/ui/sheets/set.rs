//! New Set / Edit Set.

use gpui::prelude::*;
use gpui::{AnyElement, App, Context, ElementId, Entity, Subscription, Window, div, px};
use gpui_component::checkbox::Checkbox;
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::radio::Radio;
use gpui_component::{Sizable as _, WindowExt as _};
use zish_core::model::{SetId, TunnelId, TunnelSet};

use super::form::{error_line, field, footer, sheet, show, title};
use crate::state::{AppState, Target};
use crate::ui::components::{
    button, card, card_row, danger_button, section_title, sub, submit_button, tile, toggle,
    two_lines,
};
use crate::ui::palette::{Palette, hex, palette};
use crate::ui::recorder::{HOW, Recorded, button_label, record};

pub struct SetForm {
    state: Entity<AppState>,
    /// The set as saved, when it is edited.
    editing: Option<TunnelSet>,
    name: Entity<InputState>,
    shortcut: String,
    /// Listens for the new shortcut while the user is asked for it.
    recording: Option<Subscription>,
    in_menu_bar: bool,
    turns_others_off: bool,
    tunnels: Vec<TunnelId>,
    error: Option<String>,
    _subscription: Subscription,
}

pub fn open(
    state: Entity<AppState>,
    editing: Option<TunnelSet>,
    window: &mut Window,
    cx: &mut App,
) {
    let form = cx.new(|cx| SetForm::new(state, editing, window, cx));
    show(form, 460., |_| {}, window, cx);
}

impl SetForm {
    fn new(
        state: Entity<AppState>,
        editing: Option<TunnelSet>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let s = editing.clone().unwrap_or(TunnelSet {
            id: SetId::NEW,
            name: String::new(),
            shortcut: String::new(),
            in_menu_bar: true,
            turns_others_off: false,
            tunnels: Vec::new(),
        });
        let name = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("For example Prod debug")
                .default_value(s.name)
        });
        if editing.is_none() {
            name.update(cx, |n, cx| n.focus(window, cx));
        }
        let subscription = cx.subscribe_in(
            &name,
            window,
            |this, _, ev: &InputEvent, window, cx| match ev {
                InputEvent::Change => cx.notify(),
                // Typing a name is no shortcut.
                InputEvent::Focus => {
                    this.recording = None;
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => this.save(window, cx),
                _ => {}
            },
        );
        Self {
            state,
            editing,
            name,
            shortcut: s.shortcut,
            recording: None,
            in_menu_bar: s.in_menu_bar,
            turns_others_off: s.turns_others_off,
            tunnels: s.tunnels,
            error: None,
            _subscription: subscription,
        }
    }

    fn id(&self) -> SetId {
        self.editing.as_ref().map_or(SetId::NEW, |s| s.id)
    }

    /// Asks for the shortcut; asked again, stops asking.
    fn record(&mut self, cx: &mut Context<Self>) {
        self.recording = match self.recording.take() {
            Some(_) => None,
            None => Some(record(cx, |this, answer, _, cx| {
                this.recording = None;
                if let Recorded::Keys(keys) = answer {
                    this.shortcut = keys;
                }
                cx.notify();
            })),
        };
        cx.notify();
    }

    /// Why the chosen shortcut will not work, if so.
    fn shortcut_trouble(&self, cx: &App) -> Option<String> {
        let state = self.state.read(cx);
        let me = Target::Set(self.id());
        if let Some(user) = state.shortcut_user(&self.shortcut, me) {
            return Some(format!("{user} uses these keys"));
        }
        // Known only of the saved one.
        let saved = self.editing.as_ref().map(|s| &s.shortcut) == Some(&self.shortcut);
        (saved && state.shortcut_taken(me)).then(|| "Another app uses these keys".into())
    }

    fn ready(&self, cx: &App) -> bool {
        let state = self.state.read(cx);
        !self.name.read(cx).value().trim().is_empty()
            && !self.tunnels.is_empty()
            && state
                .shortcut_user(&self.shortcut, Target::Set(self.id()))
                .is_none()
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ready(cx) {
            return;
        }
        let set = TunnelSet {
            id: self.id(),
            name: self.name.read(cx).value().trim().to_string(),
            shortcut: self.shortcut.clone(),
            in_menu_bar: self.in_menu_bar,
            turns_others_off: self.turns_others_off,
            tunnels: self.tunnels.clone(),
        };
        match self.state.update(cx, |s, cx| s.save_set(&set, cx)) {
            Ok(_) => window.close_dialog(cx),
            Err(e) => {
                self.error = Some(e.to_string());
                cx.notify();
            }
        }
    }

    fn render_general(&self, p: &'static Palette, cx: &Context<Self>) -> AnyElement {
        let recording = self.recording.is_some();
        let label = "Keyboard shortcut";
        let shortcut_label = if recording {
            two_lines(label, sub(p, HOW))
        } else {
            match self.shortcut_trouble(cx) {
                Some(why) => two_lines(label, sub(p, why).text_color(hex(p.bad_text))),
                None => div().child(label),
            }
        };
        card(p)
            .child(field(
                p,
                true,
                "Name",
                div().w(px(220.)).child(Input::new(&self.name).small()),
            ))
            .child(field(
                p,
                false,
                shortcut_label,
                button(
                    p,
                    "shortcut",
                    button_label(&self.shortcut, recording, "Record…"),
                    cx.listener(|this, _, _, cx| this.record(cx)),
                ),
            ))
            .child(field(
                p,
                false,
                "Show in the menu bar",
                toggle(
                    p,
                    "in-menu-bar",
                    self.in_menu_bar,
                    cx.listener(|this, _, _, cx| {
                        this.in_menu_bar = !this.in_menu_bar;
                        cx.notify();
                    }),
                ),
            ))
            .into_any_element()
    }

    fn render_tunnels(&self, p: &'static Palette, cx: &Context<Self>) -> AnyElement {
        let data = &self.state.read(cx).data;
        // As the main window orders them.
        let tunnels = data.sections(|_| true).into_iter().flat_map(|(_, ts)| ts);
        let rows = tunnels.enumerate().map(|(i, t)| {
            let id = t.id;
            let group = t.group_id.and_then(|g| data.group(g));
            card_row(p, i == 0)
                .id(ElementId::named_usize("set-tunnel", id.0 as usize))
                .min_h(px(40.))
                .cursor_pointer()
                .child(
                    Checkbox::new(ElementId::named_usize("set-pick", id.0 as usize))
                        .checked(self.tunnels.contains(&id)),
                )
                .child(tile(t.icon, t.color, 24.))
                .child(div().flex_1().min_w_0().truncate().child(t.name.clone()))
                .children(group.map(|g| sub(p, g.name.clone()).flex_none()))
                .on_click(cx.listener(move |this, _, _, cx| {
                    match this.tunnels.iter().position(|t| *t == id) {
                        Some(at) => drop(this.tunnels.remove(at)),
                        None => this.tunnels.push(id),
                    }
                    cx.notify();
                }))
        });
        card(p).children(rows).into_any_element()
    }

    fn render_others(&self, p: &'static Palette, cx: &Context<Self>) -> AnyElement {
        let choice = |first: bool, id: &'static str, label: &'static str, off: bool| {
            card_row(p, first)
                .id(id)
                .min_h(px(42.))
                .cursor_pointer()
                .child(Radio::new((id, 0_usize)).checked(self.turns_others_off == off))
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.turns_others_off = off;
                    cx.notify();
                }))
        };
        card(p)
            .child(choice(
                true,
                "leave",
                "Leave other tunnels as they are",
                false,
            ))
            .child(choice(false, "turn-off", "Turn other tunnels off", true))
            .into_any_element()
    }
}

impl Render for SetForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let new = self.editing.is_none();
        let inside = match self.tunnels.len() {
            0 => "Tunnels in this set".to_string(),
            n => format!("Tunnels in this set · {n} chosen"),
        };
        let mut body = vec![
            section_title(p, "General"),
            self.render_general(p, cx),
            section_title(p, inside),
            self.render_tunnels(p, cx),
            section_title(p, "When the set turns on"),
            self.render_others(p, cx),
        ];
        body.extend(error_line(p, self.error.as_deref()));

        let left = self.editing.as_ref().map(|s| {
            let id = s.id;
            danger_button(
                p,
                "remove",
                "Remove Set…",
                cx.listener(move |this, _, window, cx| {
                    super::confirm_remove_set(this.state.clone(), id, true, window, cx);
                }),
            )
            .into_any_element()
        });
        let foot = footer(left.into_iter().collect())
            .child(button(p, "cancel", "Cancel", |_, window, cx| {
                window.close_dialog(cx);
            }))
            .child(submit_button(
                p,
                "save",
                if new { "Create Set" } else { "Save" },
                self.ready(cx),
                cx.listener(|this, _, window, cx| this.save(window, cx)),
            ));
        let heading = if new { "New Set" } else { "Edit Set" };
        let note = "A set turns several tunnels on or off with one click.";
        sheet(p, title(p, heading, note), body, foot, window)
    }
}
