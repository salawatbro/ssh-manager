//! The empty state: what a tunnel is, and the two steps to the first one.

use gpui::prelude::*;
use gpui::{AnyElement, Context, div, px};
use gpui_component::h_flex;

use super::MainWindow;
use super::components::{app_icon, button, drag_region, primary_button, submit_button};
use super::palette::{Palette, hex, palette};
use super::sheets;

impl MainWindow {
    pub(super) fn render_first_run(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let state = self.state.read(cx);
        let has_server = !state.data.servers.is_empty();
        let importable = state.importable();

        let done = div()
            .text_size(px(13.))
            .text_color(hex(p.ok_text))
            .child("✓ Done");
        let add_server = cx.listener(|this: &mut Self, _, window, cx| {
            sheets::server_form(this.state.clone(), None, window, cx);
        });
        let add_tunnel = cx.listener(|this: &mut Self, _, window, cx| {
            sheets::tunnel_form(this.state.clone(), None, None, None, window, cx);
        });
        let import = cx.listener(|this: &mut Self, _, window, cx| {
            sheets::import_sheet(this.state.clone(), window, cx);
        });
        let about = match importable {
            n if n > 0 && !has_server => {
                format!("The computer where the service runs. We found {n} in your ~/.ssh/config.")
            }
            _ => "The computer where the service runs.".to_string(),
        };
        let step1 = step(
            p,
            1,
            "Add a server",
            &about,
            !has_server,
            if has_server {
                done.into_any_element()
            } else if importable == 0 {
                primary_button(p, "first-server", "Add Server…", add_server).into_any_element()
            } else {
                let label = match importable {
                    1 => "Import 1 Server…".to_string(),
                    n => format!("Import {n} Servers…"),
                };
                h_flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(primary_button(p, "first-import", label, import))
                    .child(button(p, "first-server", "Add Manually…", add_server))
                    .into_any_element()
            },
        );
        let step2 = step(
            p,
            2,
            "Add a tunnel",
            if has_server {
                "Pick the service, like Postgres or a web panel."
            } else {
                "Pick the service, like Postgres or a web panel. You can do this once you have a server."
            },
            has_server,
            submit_button(p, "first-tunnel", "Add Tunnel…", has_server, add_tunnel)
                .into_any_element(),
        );

        div()
            .size_full()
            .flex()
            .flex_col()
            .child(drag_region().h(px(38.)).w_full())
            .child(
                div()
                    .id("first-run")
                    .flex_1()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(22.))
                    .px(px(40.))
                    .pt(px(40.))
                    .pb(px(40.))
                    .child(app_icon(64.))
                    .child(
                        div()
                            .max_w(px(460.))
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .text_size(px(22.))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_center()
                                    .child("Use services on your server as if they were on this Mac"),
                            )
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .text_color(hex(p.muted))
                                    .text_center()
                                    .child("A tunnel opens a database, admin panel or API at a simple address like localhost:5432."),
                            ),
                    )
                    .child(h_flex().items_stretch().gap(px(14.)).w_full().max_w(px(640.)).child(step1).child(step2)),
            )
    }
}

fn step(
    p: &Palette,
    n: u8,
    title: &str,
    text: &str,
    current: bool,
    action: AnyElement,
) -> impl IntoElement {
    let num = h_flex()
        .justify_center()
        .size(px(26.))
        .rounded(px(13.))
        .font_weight(gpui::FontWeight::BOLD)
        .map(|d| {
            if current {
                d.bg(hex(p.accent)).text_color(gpui::white())
            } else {
                d.bg(hex(p.disabled)).text_color(hex(p.disabled_text))
            }
        })
        .child(n.to_string());
    div()
        .flex_1()
        .flex_basis(px(0.))
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(10.))
        .p(px(18.))
        .rounded(px(12.))
        .border_1()
        .border_color(hex(p.card_border))
        .bg(hex(if current { p.card } else { p.content }))
        .child(
            h_flex().gap(px(10.)).child(num).child(
                div()
                    .text_size(px(15.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(title.to_string()),
            ),
        )
        .child(div().text_color(hex(p.muted)).child(text.to_string()))
        .child(div().flex_1())
        .child(div().flex().child(action))
}
