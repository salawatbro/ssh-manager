//! A route's tunnels, in sections by group, each row with its state and
//! switch.

use gpui::prelude::*;
use gpui::{AnyElement, Context, ElementId, Window, div, px};
use gpui_component::{h_flex, v_flex};
use zish_core::model::{Tunnel, TunnelId};

use crate::actions::AllowLocation;
use crate::state::{AppState, Rate};
use crate::ui::MainWindow;
use crate::ui::components::{
    button, card, card_row, glyph, primary_button, row_fill, screen_header, section_title, sub,
    tile, toggle, two_lines,
};
use crate::ui::describe::{Remedy, health, tunnel_subtitle};
use crate::ui::format;
use crate::ui::icons::Glyph;
use crate::ui::palette::{Palette, hex, palette};
use crate::ui::route::Route;
use crate::ui::sheets;

impl MainWindow {
    pub(in crate::ui) fn render_tunnels(
        &mut self,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = palette(cx);
        let query = self.query(cx);
        let route = self.route;
        let state = self.state.read(cx);
        let keep = |t: &Tunnel| {
            let in_route = match route {
                Route::AllTunnels | Route::Servers => true,
                Route::NeedsAttention => state.needs_attention(t.id),
                Route::Group(g) => t.group_id == Some(g),
            };
            in_route && matches(t, state.data.server_name(t.server_id), &query)
        };
        let sections = state.data.sections(keep);
        let shown: Vec<TunnelId> = sections
            .iter()
            .flat_map(|(_, ts)| ts.iter().map(|t| t.id))
            .collect();
        let on = shown.iter().filter(|id| state.statuses.is_on(**id)).count();
        let rate: Rate = shown.iter().map(|id| state.traffic.rate(*id)).sum();
        let mut subtitle = format!("{on} of {} on", shown.len());
        if let Some(r) = format::flow(rate) {
            subtitle.push_str(&format!(" · {r}"));
        }
        let title = match route {
            Route::AllTunnels | Route::Servers => "All Tunnels".to_string(),
            Route::NeedsAttention => "Needs Attention".into(),
            Route::Group(g) => state
                .data
                .group(g)
                .map_or("Group".into(), |g| g.name.clone()),
        };

        let mut body: Vec<AnyElement> = Vec::new();
        for (heading, tunnels) in &sections {
            if let Some(h) = heading {
                body.push(section_title(p, h.to_string()));
            }
            let rows: Vec<AnyElement> = tunnels
                .iter()
                .enumerate()
                .map(|(j, t)| self.tunnel_row(p, state, t, (j == 0, j + 1 == tunnels.len()), cx))
                .collect();
            body.push(card(p).children(rows).into_any_element());
        }
        if body.is_empty() {
            body.push(match route {
                _ if !query.is_empty() => self.nothing_found(p, cx),
                Route::NeedsAttention => centered(p, "Every tunnel is fine."),
                _ => centered(p, "No tunnels here yet."),
            });
        } else if sections[0].0.is_none() {
            // Titles space the cards from the bar above; without one:
            body.insert(0, div().h(px(12.)).into_any_element());
        }

        div()
            .size_full()
            .flex()
            .flex_col()
            .child(screen_header(
                p,
                title,
                subtitle,
                None,
                "Add Tunnel",
                cx.listener(|this, _, window, cx| {
                    let group = match this.route {
                        Route::Group(g) => Some(g),
                        _ => None,
                    };
                    sheets::tunnel_form(this.state.clone(), None, None, group, window, cx);
                }),
            ))
            .child(
                div()
                    .id("tunnel-list")
                    .flex_1()
                    .overflow_y_scroll()
                    .px(px(16.))
                    .pt(px(4.))
                    .pb(px(16.))
                    .flex()
                    .flex_col()
                    .children(body),
            )
    }

    fn tunnel_row(
        &self,
        p: &'static Palette,
        state: &AppState,
        t: &Tunnel,
        (first, last): (bool, bool),
        cx: &Context<Self>,
    ) -> AnyElement {
        let id = t.id;
        let health = health(state, t);
        let selected = self.tunnel == Some(id);
        let tone = hex(p.tone(health.tone));
        let second = match health.trouble {
            Some(trouble) => sub(p, trouble).text_color(tone),
            None => sub(p, tunnel_subtitle(t, state.data.server_name(t.server_id))),
        };

        card_row(p, first)
            .id(ElementId::named_usize("tunnel", id.0 as usize))
            .min_h(px(58.))
            .py(px(8.))
            .cursor_pointer()
            .when(selected, |d| row_fill(d, p.selected_row, first, last))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.tunnel = Some(id);
                cx.notify();
            }))
            .child(tile(t.icon, t.color, 30.))
            .child(two_lines(
                div()
                    .text_size(px(14.))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .truncate()
                    .child(t.name.clone()),
                second.truncate(),
            ))
            .when(!health.label.is_empty(), |d| {
                d.child(sub(p, health.label).flex_none().text_color(tone))
            })
            .children(health.remedy.map(|r| remedy_button(p, id, r, cx)))
            .child(toggle(
                p,
                ElementId::named_usize("switch", id.0 as usize),
                state.statuses.is_on(id),
                cx.listener(move |this, _, window, cx| {
                    this.act(window, cx, |s, _| s.toggle(id));
                }),
            ))
            .into_any_element()
    }
    /// The search came up empty: what it looked at, and two ways on.
    fn nothing_found(&self, p: &'static Palette, cx: &Context<Self>) -> AnyElement {
        let typed = self.search.read(cx).value().trim().to_string();
        v_flex()
            .pt(px(80.))
            .items_center()
            .gap(px(10.))
            .child(glyph(Glyph::Search, 28., hex(p.muted)))
            .child(
                div()
                    .text_size(px(15.))
                    .font_weight(gpui::FontWeight::BOLD)
                    .child(format!("Nothing matches “{typed}”")),
            )
            .child(sub(p, "Search looks at tunnel names, servers and ports."))
            .child(
                h_flex()
                    .pt(px(6.))
                    .gap(px(8.))
                    .child(button(
                        p,
                        "clear-search",
                        "Clear Search",
                        cx.listener(|this, _, window, cx| {
                            this.search.update(cx, |s, cx| s.set_value("", window, cx));
                        }),
                    ))
                    .child(primary_button(
                        p,
                        "add-instead",
                        "Add Tunnel",
                        cx.listener(|this, _, window, cx| {
                            sheets::tunnel_form(this.state.clone(), None, None, None, window, cx);
                        }),
                    )),
            )
            .into_any_element()
    }
}

/// Whether the search text is part of a tunnel's name, server or ports.
fn matches(t: &Tunnel, server: &str, query: &str) -> bool {
    query.is_empty()
        || t.name.to_lowercase().contains(query)
        || server.to_lowercase().contains(query)
        || t.bind_port.to_string().contains(query)
        || (t.dest_port != 0 && t.dest_port.to_string().contains(query))
}

/// The button that gets a tunnel out of its trouble.
fn remedy_button(
    p: &'static Palette,
    id: TunnelId,
    remedy: Remedy,
    cx: &Context<MainWindow>,
) -> AnyElement {
    let key = ElementId::named_usize("remedy", id.0 as usize);
    let start = cx.listener(move |this: &mut MainWindow, _, window, cx| {
        this.act(window, cx, |s, _| s.start(id));
    });
    match remedy {
        Remedy::TryNow => button(p, key, "Try Now", start),
        Remedy::TryAgain => button(p, key, "Try Again", start),
        Remedy::Fix => button(
            p,
            key,
            "Fix…",
            cx.listener(move |this, _, window, cx| {
                this.act(window, cx, |s, _| s.ask_again(id));
            }),
        ),
        Remedy::SetUp => primary_button(
            p,
            key,
            "Set Up…",
            cx.listener(move |this, _, _, cx| {
                this.state
                    .update(cx, |s, cx| s.set_up_address(id, true, cx));
            }),
        ),
        Remedy::AllowLocation => button(p, key, "Allow…", |_, window, cx| {
            window.dispatch_action(Box::new(AllowLocation), cx);
        }),
        Remedy::UsePort(port) => primary_button(
            p,
            key,
            format!("Use {port}"),
            cx.listener(move |this, _, window, cx| {
                this.act(window, cx, |s, cx| s.use_port(id, port, cx));
            }),
        ),
    }
    .into_any_element()
}

fn centered(p: &Palette, text: &'static str) -> AnyElement {
    h_flex()
        .pt(px(80.))
        .w_full()
        .justify_center()
        .text_color(hex(p.muted))
        .child(text)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use zish_core::model::{Color, Icon, ServerId, TunnelKind, TurnOn};

    use super::*;

    #[test]
    fn search_looks_at_names_servers_and_ports() {
        let t = Tunnel {
            id: TunnelId(1),
            server_id: ServerId(1),
            name: "Postgres".into(),
            kind: TunnelKind::Local,
            bind_addr: "127.0.0.1".into(),
            bind_port: 15432,
            dest_host: "localhost".into(),
            dest_port: 5432,
            turn_on: TurnOn::Manually,
            reconnect: false,
            group_id: None,
            icon: Icon::Database,
            color: Color::Blue,
        };
        for q in ["", "post", "db-01", "154", "5432"] {
            assert!(matches(&t, "DB-01.prod", q), "{q:?}");
        }
        assert!(!matches(&t, "DB-01.prod", "grafana"));
    }
}
