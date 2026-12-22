//! Everything a look at a server found: its ports, containers and services.

use gpui::prelude::*;
use gpui::{AnyElement, App, Context, Entity, Subscription, Window, div, px};
use gpui_component::WindowExt as _;
use zish_core::model::ServerId;

use super::form::{footer, sheet, show, title};
use crate::state::AppState;
use crate::ui::components::{card, card_row, primary_button, section_title, sub, tile, two_lines};
use crate::ui::palette::{Palette, hex, palette};
use crate::ui::servers::port_row;

pub struct RunningSheet {
    state: Entity<AppState>,
    server: ServerId,
    _subscription: Subscription,
}

pub fn open(state: Entity<AppState>, server: ServerId, window: &mut Window, cx: &mut App) {
    let sheet = cx.new(|cx| RunningSheet {
        _subscription: cx.observe(&state, |_, _, cx| cx.notify()),
        state,
        server,
    });
    show(sheet, 520., |_| {}, window, cx);
}

/// A name with what there is to say about it, and a word at the right.
fn line(p: &Palette, first: bool, name: &str, about: &str, end: Option<(&str, u32)>) -> AnyElement {
    card_row(p, first)
        .min_h(px(46.))
        .py(px(6.))
        .child(two_lines(
            div().truncate().child(name.to_string()),
            sub(p, about.to_string()).truncate(),
        ))
        .children(
            end.map(|(word, color)| sub(p, word.to_string()).flex_none().text_color(hex(color))),
        )
        .into_any_element()
}

impl Render for RunningSheet {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let state = self.state.read(cx);
        let Some(s) = state.data.server(self.server) else {
            return div();
        };
        let now = state.inspected(self.server).and_then(|i| i.latest.as_ref());
        let mut body: Vec<AnyElement> = Vec::new();
        let mut section = |name: &str, rows: Vec<AnyElement>| {
            if !rows.is_empty() {
                body.push(section_title(p, format!("{name} · {}", rows.len())));
                body.push(card(p).children(rows).into_any_element());
            }
        };
        if let Some(now) = now {
            let ports = now.ports.iter().flatten().enumerate();
            section(
                "Open ports",
                ports
                    .map(|(i, port)| {
                        port_row(p, i == 0, &self.state, state, self.server, port)
                            .into_any_element()
                    })
                    .collect(),
            );
            let containers = now.containers.iter().flatten().enumerate();
            section(
                "Containers",
                containers
                    .map(|(i, c)| {
                        let bad = c.is_in_trouble().then_some(("In trouble", p.bad_text));
                        line(p, i == 0, &c.name, &c.status, bad)
                    })
                    .collect(),
            );
            let services = now.services.iter().flatten().enumerate();
            section(
                "Services",
                services
                    .map(|(i, s)| {
                        let bad = s.failed.then_some(("Failed", p.bad_text));
                        line(p, i == 0, &s.name, &s.about, bad)
                    })
                    .collect(),
            );
        } else {
            // The connection ended while the sheet was open.
            body.push(sub(p, "Zish no longer looks at this server.").into_any_element());
        }

        let header = gpui_component::h_flex()
            .gap(px(12.))
            .child(tile(s.icon, s.color, 36.))
            .child(title(
                p,
                format!("Running on {}", s.display_name()),
                "Zish only looks: it changes nothing there.",
            ));
        let done = primary_button(p, "done", "Done", |_, window, cx| window.close_dialog(cx));
        let foot = footer(Vec::new()).child(done);
        sheet(p, header, body, foot, window)
    }
}
