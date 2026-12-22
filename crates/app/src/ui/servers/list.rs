//! The saved servers.

use gpui::prelude::*;
use gpui::{AnyElement, Context, ElementId, Window, div, px};

use super::server_subtitle;
use crate::ui::MainWindow;
use crate::ui::components::{
    button, card, card_row, row_fill, screen_header, sub, tile, two_lines,
};
use crate::ui::palette::{hex, palette};
use crate::ui::sheets;

impl MainWindow {
    pub(in crate::ui) fn render_servers(
        &mut self,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = palette(cx);
        let query = self.query(cx);
        let state = self.state.read(cx);
        let data = &state.data;
        let servers: Vec<_> = data
            .servers
            .iter()
            .filter(|s| {
                query.is_empty()
                    || s.name.to_lowercase().contains(&query)
                    || s.host.to_lowercase().contains(&query)
            })
            .collect();
        let count = |n: usize, what: &str| format!("{n} {what}{}", if n == 1 { "" } else { "s" });
        let subtitle = format!(
            "{} · {}",
            count(data.servers.len(), "server"),
            count(data.tunnels.len(), "tunnel")
        );

        let rows: Vec<AnyElement> = servers
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let id = s.id;
                let jump = s.jump_id.map(|j| data.server_name(j));
                let tunnels = data.tunnels_of(id).count();
                let jumps = data.jump_users(id);
                let right = match (tunnels, jumps) {
                    (0, 0) => "No tunnels".to_string(),
                    (0, 1) => "1 server goes through it".into(),
                    (0, j) => format!("{j} servers go through it"),
                    (n, _) => count(n, "tunnel"),
                };
                card_row(p, i == 0)
                    .id(ElementId::named_usize("server", id.0 as usize))
                    .min_h(px(58.))
                    .py(px(8.))
                    .cursor_pointer()
                    .when(self.server == Some(id), |d| {
                        row_fill(d, p.selected_row, i == 0, i + 1 == servers.len())
                    })
                    .on_click(cx.listener(move |this, _, _, cx| this.select_server(id, cx)))
                    .child(tile(s.icon, s.color, 30.))
                    .child(two_lines(
                        div()
                            .text_size(px(14.))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .truncate()
                            .child(s.display_name().to_string()),
                        sub(p, server_subtitle(s, jump)).truncate(),
                    ))
                    .child(sub(p, right).flex_none())
                    .into_any_element()
            })
            .collect();

        let list: AnyElement = if rows.is_empty() {
            div()
                .pt(px(80.))
                .w_full()
                .flex()
                .justify_center()
                .text_color(hex(p.muted))
                .child(if query.is_empty() {
                    "No servers yet."
                } else {
                    "No server matches the search."
                })
                .into_any_element()
        } else {
            card(p).children(rows).into_any_element()
        };

        div()
            .size_full()
            .flex()
            .flex_col()
            .child(screen_header(
                p,
                "Servers",
                subtitle,
                Some(
                    button(
                        p,
                        "import",
                        "Import…",
                        cx.listener(|this, _, window, cx| {
                            sheets::import_sheet(this.state.clone(), window, cx);
                        }),
                    )
                    .into_any_element(),
                ),
                "Add Server",
                cx.listener(|this, _, window, cx| {
                    sheets::server_form(this.state.clone(), None, window, cx);
                }),
            ))
            .child(
                div()
                    .id("server-list")
                    .flex_1()
                    .overflow_y_scroll()
                    .p(px(16.))
                    .child(list)
                    .child(
                        sub(
                            p,
                            "Import copies servers from ~/.ssh/config. Zish never changes that file.",
                        )
                        .px(px(12.))
                        .pt(px(10.)),
                    ),
            )
    }
}
