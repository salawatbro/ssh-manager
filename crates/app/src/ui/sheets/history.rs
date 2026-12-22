//! A tunnel's history, day by day.

use gpui::prelude::*;
use gpui::{AnyElement, App, Context, Entity, Subscription, Window, div, px};
use gpui_component::button::Button;
use gpui_component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_component::{Sizable as _, WindowExt as _, h_flex};
use zish_core::clock;
use zish_core::model::{TunnelEvent, TunnelId};

use super::form::{error_line, footer, sheet, show, title};
use crate::state::AppState;
use crate::ui::components::{
    card, danger_button, event_row, primary_button, section_title, sub, tile,
};
use crate::ui::describe::is_trouble;
use crate::ui::format;
use crate::ui::palette::palette;

pub struct HistorySheet {
    state: Entity<AppState>,
    tunnel: TunnelId,
    events: Vec<TunnelEvent>,
    only_problems: bool,
    error: Option<String>,
    _subscription: Subscription,
}

pub fn open(state: Entity<AppState>, tunnel: TunnelId, window: &mut Window, cx: &mut App) {
    let sheet = cx.new(|cx| {
        // The state changes every second; its last line only with the history.
        let subscription = cx.observe(&state, |this: &mut HistorySheet, state, cx| {
            let newest = state.read(cx).recent_events(this.tunnel).first();
            if newest != this.events.first() {
                this.read(cx);
            }
        });
        let mut sheet = HistorySheet {
            state,
            tunnel,
            events: Vec::new(),
            only_problems: false,
            error: None,
            _subscription: subscription,
        };
        sheet.read(cx);
        sheet
    });
    show(sheet, 520., |_| {}, window, cx);
}

impl HistorySheet {
    fn read(&mut self, cx: &mut Context<Self>) {
        match self.state.read(cx).history(self.tunnel) {
            Ok(events) => (self.events, self.error) = (events, None),
            Err(e) => self.error = Some(e.to_string()),
        }
        cx.notify();
    }

    /// The choice between everything and what went wrong.
    fn filter(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        const CHOICES: [(&str, bool); 2] = [("All events", false), ("Problems", true)];
        let only_problems = self.only_problems;
        let view = cx.entity();
        let label = CHOICES[usize::from(only_problems)].0;
        Button::new("which-events")
            .small()
            .outline()
            .label(label)
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                CHOICES.iter().fold(menu, |menu, &(label, only)| {
                    let view = view.clone();
                    menu.item(
                        PopupMenuItem::new(label)
                            .checked(only == only_problems)
                            .on_click(move |_, _, cx| {
                                view.update(cx, |this, cx| {
                                    this.only_problems = only;
                                    cx.notify();
                                });
                            }),
                    )
                })
            })
    }
}

impl Render for HistorySheet {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let state = self.state.read(cx);
        let Some(t) = state.data.tunnel(self.tunnel) else {
            return div();
        };
        let shown: Vec<&TunnelEvent> = self
            .events
            .iter()
            .filter(|e| !self.only_problems || is_trouble(e.kind))
            .collect();

        let now = clock::now();
        let mut body: Vec<AnyElement> = Vec::new();
        for day in shown.chunk_by(|a, b| clock::local(a.at).date() == clock::local(b.at).date()) {
            body.push(section_title(p, format::day(day[0].at, now)));
            let rows = day
                .iter()
                .enumerate()
                .map(|(i, e)| event_row(p, i == 0, e, format::time(e.at)));
            body.push(card(p).children(rows).into_any_element());
        }
        if body.is_empty() {
            let text = if self.events.is_empty() {
                "Nothing has happened yet."
            } else {
                "No problems."
            };
            body.push(
                h_flex()
                    .justify_center()
                    .py(px(40.))
                    .child(sub(p, text))
                    .into_any_element(),
            );
        }
        body.extend(error_line(p, self.error.as_deref()));

        let note = match state.settings().keep_history {
            0 => "Everything so far. Change this in Settings.".to_string(),
            1 => "Last day. Change this in Settings.".into(),
            days => format!("Last {days} days. Change this in Settings."),
        };
        let header = h_flex()
            .gap(px(12.))
            .child(tile(t.icon, t.color, 36.))
            .child(title(p, format!("{} history", t.name), note))
            .child(self.filter(cx));
        let clear = (!self.events.is_empty()).then(|| {
            let id = self.tunnel;
            danger_button(
                p,
                "clear-history",
                "Clear History…",
                cx.listener(move |this, _, window, cx| {
                    super::confirm_clear_history(this.state.clone(), id, window, cx);
                }),
            )
            .into_any_element()
        });
        let foot = footer(clear.into_iter().collect()).child(primary_button(
            p,
            "done",
            "Done",
            |_, window, cx| window.close_dialog(cx),
        ));
        sheet(p, header, body, foot, window)
    }
}
