//! The selected tunnel's panel: state, traffic, where it goes, and its
//! switches.

use gpui::prelude::*;
use gpui::{AnyElement, ClipboardItem, Context, div, px};
use gpui_component::h_flex;
use zish_core::clock;
use zish_core::model::{Tunnel, TunnelId, TunnelKind, TurnOn};
use zish_core::tunnel::{State, Status};

use crate::state::AppState;
use crate::ui::MainWindow;
use crate::ui::components::{
    button, card, card_row, event_row, glyph, kv_row, link_button, mono, section_title, sub, tile,
    toggle, two_lines,
};
use crate::ui::describe::{far_end_words, health, on_for, rule_words, short_trouble};
use crate::ui::format;
use crate::ui::icons::Glyph;
use crate::ui::palette::{Palette, hex, palette};
use crate::ui::sheets;

impl MainWindow {
    pub(in crate::ui) fn render_tunnel_detail(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        let p = palette(cx);
        let state = self.state.read(cx);
        let t = state.data.tunnel(self.tunnel?)?.clone();
        let id = t.id;
        let status = state.statuses.get(id);
        let health = health(state, &t);
        let line = health
            .trouble
            .or_else(|| on_for(status))
            .unwrap_or(health.label);

        let mut body: Vec<AnyElement> = vec![panel_head(
            tile(t.icon, t.color, 44.),
            &t.name,
            sub(p, line).text_color(hex(p.tone(health.tone))),
            button(
                p,
                "edit-tunnel",
                "Edit",
                cx.listener(move |this, _, window, cx| {
                    let t = this.state.read(cx).data.tunnel(id).cloned();
                    if t.is_some() {
                        sheets::tunnel_form(this.state.clone(), t, None, None, window, cx);
                    }
                }),
            ),
        )];

        body.push(section_title(p, "Traffic · last 10 min"));
        body.push(traffic_card(p, state, &t).into_any_element());
        body.push(section_title(p, "Connection"));
        let check = link_button(
            p,
            "check-far-end",
            "Check",
            cx.listener(move |this, _, _, cx| {
                this.state.update(cx, |s, _| s.check_far_end(id));
            }),
        );
        body.push(connection_card(p, state, &t, check).into_any_element());
        body.push(section_title(p, "Turn on"));
        let (icon, when) = match &t.turn_on {
            TurnOn::Manually => (None, "Manually".to_string()),
            TurnOn::WithMac => (None, "With the Mac".to_string()),
            TurnOn::ByWifi(rule) => (
                Some(glyph(Glyph::Wifi, 16., hex(p.accent_text))),
                format!("{} Wi-Fi", short_trouble(&rule_words(rule))),
            ),
        };
        body.push(
            card(p)
                .child(
                    card_row(p, true)
                        .min_h(px(42.))
                        .py(px(6.))
                        .children(icon)
                        .child(div().flex_1().min_w_0().child(when)),
                )
                .child(
                    card_row(p, false)
                        .min_h(px(42.))
                        .child(div().flex_1().child("Reconnect by itself"))
                        .child(toggle(
                            p,
                            "reconnect",
                            t.reconnect,
                            cx.listener(move |this, _, window, cx| {
                                this.act(window, cx, |s, cx| {
                                    edit(s, id, cx, |t| t.reconnect = !t.reconnect)
                                });
                            }),
                        )),
                )
                .into_any_element(),
        );
        let events = state.recent_events(id);
        if !events.is_empty() {
            let now = clock::now();
            let rows = events
                .iter()
                .enumerate()
                .map(|(i, e)| event_row(p, i == 0, e, format::when(e.at, now)));
            body.push(section_title(p, "History"));
            body.push(card(p).children(rows).into_any_element());
            let all = link_button(
                p,
                "full-history",
                "Show Full History",
                cx.listener(move |this, _, window, cx| {
                    sheets::history_sheet(this.state.clone(), id, window, cx);
                }),
            );
            let line = h_flex().pt(px(6.)).pl(px(12.)).child(all);
            body.push(line.into_any_element());
        }
        Some(panel(p, body))
    }
}

/// Changes one field of a saved tunnel.
fn edit(
    s: &mut AppState,
    id: TunnelId,
    cx: &mut Context<AppState>,
    f: impl FnOnce(&mut Tunnel),
) -> anyhow::Result<()> {
    let mut t = s
        .data
        .tunnel(id)
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("This tunnel no longer exists."))?;
    f(&mut t);
    s.save_tunnel(&t, cx).map(|_| ())
}

/// The top of a side panel: the tile, the name with a line under it, and
/// "Edit".
pub(in crate::ui) fn panel_head(
    tile: impl IntoElement,
    name: &str,
    line: impl IntoElement,
    edit: impl IntoElement,
) -> AnyElement {
    h_flex()
        .gap(px(12.))
        .px(px(4.))
        .child(tile)
        .child(two_lines(
            div()
                .text_size(px(17.))
                .font_weight(gpui::FontWeight::BOLD)
                .truncate()
                .child(name.to_string()),
            line,
        ))
        .child(edit)
        .into_any_element()
}

/// The side panel's frame, shared with the server panel.
pub(in crate::ui) fn panel(p: &Palette, body: Vec<AnyElement>) -> impl IntoElement {
    div()
        .id("detail")
        .flex_none()
        .w(px(340.))
        .h_full()
        .overflow_y_scroll()
        .p(px(16.))
        .pt(px(20.))
        .flex()
        .flex_col()
        .bg(hex(p.content))
        .border_l_1()
        .border_color(hex(p.card_border))
        .children(body)
}

fn traffic_card(p: &Palette, state: &AppState, t: &Tunnel) -> impl IntoElement {
    let history = state.traffic.history(t.id);
    let peak = history.iter().copied().fold(0.0_f64, f64::max);
    let bars = history.iter().map(|v| {
        let h = if peak > 0.0 {
            (v / peak * 52.0).max(2.0)
        } else {
            2.0
        };
        div()
            .flex_1()
            .h(px(h as f32))
            .rounded(px(2.))
            .bg(hex(p.accent).opacity(if *v > 0.0 { 1.0 } else { 0.25 }))
    });
    let status = state.statuses.get(t.id);
    let now = if status.is_some_and(|s| s.state == State::Running) {
        format::flow(state.traffic.rate(t.id)).unwrap_or_else(|| "idle".into())
    } else {
        "off".into()
    };
    let total = format::bytes(state.carried_today(t.id));
    let open = status.map_or(0, |s| s.connections);
    let stat = |label: &'static str, value: String| {
        div()
            .flex_1()
            .flex()
            .flex_col()
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(hex(p.muted))
                    .child(label),
            )
            .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child(value))
    };
    card(p)
        .p(px(12.))
        .child(h_flex().items_end().gap(px(4.)).h(px(56.)).children(bars))
        .child(
            h_flex()
                .pt(px(10.))
                .gap(px(8.))
                .child(stat("Now", now))
                .child(stat("Today", total))
                .child(stat("Connections", format!("{open} open"))),
        )
}

/// `check` asks the far end again; it shows while there is one to ask.
fn connection_card(
    p: &'static Palette,
    state: &AppState,
    t: &Tunnel,
    check: impl IntoElement,
) -> impl IntoElement {
    let server = state.data.server_name(t.server_id).to_string();
    let group = t
        .group_id
        .and_then(|g| state.data.group(g))
        .map_or("None".to_string(), |g| g.name.clone());
    let mut rows: Vec<AnyElement> = Vec::new();
    match t.kind {
        TunnelKind::Local | TunnelKind::Socks => {
            let address = format::local_address(&t.bind_addr, t.bind_port);
            let copy = address.clone();
            rows.push(
                kv_row(p, true, "On this Mac", mono(address))
                    .child(link_button(p, "copy-address", "Copy", move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
                    }))
                    .into_any_element(),
            );
            let goes = if t.kind == TunnelKind::Socks {
                "any site".to_string()
            } else {
                format!("{}:{}", t.dest_host, t.dest_port)
            };
            rows.push(kv_row(p, false, "Goes to", mono(goes)).into_any_element());
        }
        TunnelKind::Remote => {
            rows.push(
                kv_row(
                    p,
                    true,
                    "On the server",
                    mono(format!("{}:{}", t.bind_addr, t.bind_port)),
                )
                .into_any_element(),
            );
            rows.push(
                kv_row(
                    p,
                    false,
                    "Reaches on this Mac",
                    mono(format!("{}:{}", t.dest_host, t.dest_port)),
                )
                .into_any_element(),
            );
        }
    }
    let running = |s: &&Status| s.state == State::Running;
    if let Some(status) = state.statuses.get(t.id).filter(running)
        && t.kind != TunnelKind::Socks
    {
        let (tone, words) = far_end_words(status.far_end);
        rows.push(
            kv_row(
                p,
                false,
                "Other end",
                div().text_color(hex(p.tone(tone))).child(words),
            )
            .child(check)
            .into_any_element(),
        );
    }
    rows.push(kv_row(p, false, "Server", div().child(server)).into_any_element());
    rows.push(kv_row(p, false, "Group", div().child(group)).into_any_element());
    card(p).children(rows)
}
