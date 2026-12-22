//! What a look at the selected server shows: how busy it is, its open ports
//! and a summary of what runs there. The full lists are in a sheet
//! ([`sheets::running_sheet`]).

use gpui::prelude::*;
use gpui::{AnyElement, App, Context, Div, ElementId, Entity, div, px};
use gpui_component::h_flex;
use zish_core::inspect::{InspectError, Port, Snapshot, Usage};
use zish_core::model::{Color, Server, ServerId};

use crate::state::AppState;
use crate::ui::MainWindow;
use crate::ui::components::{
    button, card, card_row, kv_row, link_button, meter, mono, section_title, sub, two_lines,
};
use crate::ui::describe::{port_name, port_reach};
use crate::ui::format;
use crate::ui::palette::{Palette, hex, tile as tile_hex};
use crate::ui::sheets;
use crate::ui::testing::Failure;

/// The ports the panel has room for.
const PORTS: usize = 5;

impl MainWindow {
    pub(super) fn render_now(
        &self,
        p: &'static Palette,
        state: &AppState,
        s: &Server,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let id = s.id;
        let look = |key: &'static str, label: &'static str| {
            button(
                p,
                key,
                label,
                cx.listener(move |this, _, _, cx| {
                    this.state.update(cx, |s, cx| s.inspect(id, cx));
                }),
            )
        };
        let stop = cx.listener(|this, _, _, cx| {
            this.state.update(cx, |s, cx| s.stop_inspecting(cx));
        });
        let strong = |text: String, color: u32| {
            div()
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(hex(color))
                .child(text)
        };
        let mut body = vec![section_title(p, "Right now")];
        let (first, second, action) = match state.inspected(id) {
            Some(i) if i.latest.is_some() => {
                let now = i.latest.as_ref().expect("just checked");
                let stop = link_button(p, "stop-looking", "Stop", stop);
                body.push(load_card(p, now, stop));
                body.extend(self.ports_cards(p, state, s, now));
                return body;
            }
            Some(i) => match &i.error {
                None => (
                    strong("Connecting…".into(), p.text),
                    "Zish installs nothing on the server.".to_string(),
                    button(p, "stop-looking", "Stop", stop),
                ),
                Some(e) => {
                    let (title, why) = failure_words(e);
                    (
                        strong(title, p.bad_text),
                        why,
                        look("look-again", "Try Again"),
                    )
                }
            },
            None => (
                strong("Load, disks and open ports".into(), p.text),
                "Read over SSH while this panel is open.".to_string(),
                look("look", "Check"),
            ),
        };
        let row = card_row(p, true)
            .min_h(px(56.))
            .py(px(8.))
            .child(two_lines(first, sub(p, second)))
            .child(action);
        body.push(card(p).child(row).into_any_element());
        body
    }

    fn ports_cards(
        &self,
        p: &'static Palette,
        state: &AppState,
        s: &Server,
        now: &Snapshot,
    ) -> Vec<AnyElement> {
        let mut body = Vec::new();
        if let Some(ports) = &now.ports {
            let mut shown: Vec<&Port> = ports.iter().collect();
            // Every server has these: no news.
            shown.sort_by_key(|port| port.number == s.port || [22, 53].contains(&port.number));
            let rows = shown
                .into_iter()
                .take(PORTS)
                .enumerate()
                .map(|(i, port)| port_row(p, i == 0, &self.state, state, s.id, port));
            body.push(section_title(p, "Open ports"));
            body.push(card(p).children(rows).into_any_element());
        }

        let count = |all: usize, bad: usize, word: &str| {
            if bad > 0 {
                (format!("{bad} {word}"), p.bad_text)
            } else {
                (format!("{all} running"), p.text)
            }
        };
        let services = now.services.as_ref().map(|all| {
            let failed = all.iter().filter(|s| s.failed).count();
            ("Services", count(all.len() - failed, failed, "failed"))
        });
        let containers = now.containers.as_ref().map(|all| {
            let bad = all.iter().filter(|c| c.is_in_trouble()).count();
            ("Containers", count(all.len(), bad, "in trouble"))
        });
        let more = now.ports.as_ref().map_or(0, Vec::len) > PORTS;
        if !more && services.is_none() && containers.is_none() {
            return body;
        }
        let known: Vec<_> = services.into_iter().chain(containers).collect();
        let bare = known.is_empty();
        let rows = known
            .into_iter()
            .enumerate()
            .map(|(i, (label, (text, color)))| {
                kv_row(p, i == 0, label, div().text_color(hex(color)).child(text))
            });
        let (view, id) = (self.state.clone(), s.id);
        let all = link_button(
            p,
            "show-running",
            "Show Everything",
            move |_, window, cx| {
                sheets::running_sheet(view.clone(), id, window, cx);
            },
        );
        body.push(section_title(p, "Running there"));
        body.push(
            card(p)
                .children(rows)
                .child(card_row(p, bare).min_h(px(38.)).child(all))
                .into_any_element(),
        );
        body
    }
}

fn failure_words(e: &InspectError) -> (String, String) {
    match e {
        InspectError::Connect(e) => {
            let f = Failure::of(e);
            (f.title, f.detail)
        }
        InspectError::NoShell => (
            "Can’t look at this server".into(),
            "Its login may open tunnels, but not run commands.".into(),
        ),
    }
}

/// The colour of something filling up.
fn fill(p: &Palette, share: f64) -> u32 {
    match share {
        s if s >= 0.9 => p.bad_fill,
        s if s >= 0.8 => tile_hex(Color::Orange),
        _ => p.accent,
    }
}

fn load_card(p: &'static Palette, now: &Snapshot, stop: impl IntoElement) -> AnyElement {
    let bar = |label: String, value: String, share: f64, color: u32| {
        div()
            .flex()
            .flex_col()
            .gap(px(5.))
            .child(
                h_flex()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(hex(p.muted))
                            .child(label),
                    )
                    .child(value),
            )
            .child(meter(p, share, color))
    };
    let usage = |u: Usage| {
        let (used, total) = (format::bytes(u.used), format::bytes(u.total));
        format!("{used} of {total}")
    };
    let mut bars: Vec<Div> = Vec::new();
    if let Some(cores) = now.cores.filter(|_| now.load.is_some()) {
        let busy = match now.cpu {
            Some(cpu) => format!("{:.0}%", cpu * 100.),
            None => "…".into(),
        };
        let of = if cores == 1 {
            "1 core"
        } else {
            &format!("{cores} cores")
        };
        bars.push(bar(
            "Processor".into(),
            format!("{busy} of {of}"),
            now.cpu.unwrap_or(0.),
            p.accent,
        ));
    }
    if let Some(u) = now.memory {
        bars.push(bar(
            "Memory".into(),
            usage(u),
            u.share(),
            fill(p, u.share()),
        ));
    }
    for disk in &now.disks {
        let share = disk.usage.share();
        let label = format!("Disk {}", disk.mount);
        bars.push(bar(label, usage(disk.usage), share, fill(p, share)));
    }

    let mut words = Vec::new();
    words.extend(
        now.uptime
            .map(|up| format!("On for {}", format::uptime(up))),
    );
    words.extend(now.load.map(|load| format!("load {load:.2}")));
    if now.system != "Linux" {
        words.push(format!("{}: only Linux tells more", now.system));
    }
    card(p)
        .child(
            div()
                .p(px(12.))
                .flex()
                .flex_col()
                .gap(px(12.))
                .children(bars),
        )
        .child(
            card_row(p, false)
                .min_h(px(38.))
                .child(sub(p, words.join(" · ")).flex_1().min_w_0().truncate())
                .child(stop),
        )
        .into_any_element()
}

/// An open port: who holds it, and a tunnel to it.
pub(in crate::ui) fn port_row(
    p: &'static Palette,
    first: bool,
    view: &Entity<AppState>,
    state: &AppState,
    server: ServerId,
    port: &Port,
) -> Div {
    let (number, host) = (port.number, port.host().to_string());
    let action = match state.data.tunnel_to(server, &host, number) {
        Some(t) => sub(p, format!("Tunnel “{}”", t.name))
            .max_w(px(120.))
            .truncate()
            .into_any_element(),
        None => {
            let (view, holder) = (view.clone(), port.holder.clone());
            link_button(
                p,
                ElementId::named_usize("tunnel-to", number.into()),
                "Add Tunnel",
                move |_, window, cx: &mut App| {
                    let name = holder.as_deref();
                    sheets::tunnel_form_to(view.clone(), server, &host, number, name, window, cx);
                },
            )
            .into_any_element()
        }
    };
    card_row(p, first)
        .min_h(px(48.))
        .child(mono(number.to_string()).w(px(42.)).flex_none())
        .child(two_lines(
            div().truncate().child(port_name(port)),
            sub(p, port_reach(port)).truncate(),
        ))
        .child(action)
}
