//! The selected server's panel: how it is reached, its host key, its
//! tunnels, and "Test Connection".

use gpui::prelude::*;
use gpui::{AnyElement, Context, ElementId, Window, div, px};
use gpui_component::h_flex;
use zish_core::model::{AuthType, Server, ServerId};
use zish_core::ssh::{ConnectError, KnownKey};

use crate::state::AppState;
use crate::ui::MainWindow;
use crate::ui::components::{
    algorithm_name, button, card, card_row, danger_button, kv_row, link_button, mono,
    section_title, short_fingerprint, sub, tile, toggle, two_lines,
};
use crate::ui::describe::health;
use crate::ui::palette::{Palette, hex, palette};
use crate::ui::sheets;
use crate::ui::testing::TestState;
use crate::ui::tunnels::{panel, panel_head};

impl MainWindow {
    pub(in crate::ui) fn render_server_detail(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        let p = palette(cx);
        let state = self.state.read(cx);
        let s = state.data.server(self.server?)?.clone();
        let id = s.id;
        let tunnels = match state.data.tunnels_of(id).count() {
            0 => "No tunnels".to_string(),
            1 => "1 tunnel".into(),
            n => format!("{n} tunnels"),
        };
        let keys = self
            .host_keys
            .as_ref()
            .filter(|(of, _)| *of == id)
            .map(|(_, k)| k.as_slice())
            .unwrap_or_default();

        let head = panel_head(
            tile(s.icon, s.color, 44.),
            s.display_name(),
            sub(p, tunnels),
            button(
                p,
                "edit-server",
                "Edit",
                cx.listener(move |this, _, window, cx| {
                    let s = this.state.read(cx).data.server(id).cloned();
                    if s.is_some() {
                        sheets::server_form(this.state.clone(), s, window, cx);
                    }
                }),
            ),
        );
        let mut body = vec![head];
        body.extend(self.render_now(p, state, &s, cx));
        body.extend([
            section_title(p, "Connection"),
            connection_card(p, state, &s),
            section_title(p, "Host key"),
            host_key_card(p, keys),
            section_title(p, "Tunnels on this server"),
            self.tunnels_card(p, state, id, cx),
            div()
                .pt(px(14.))
                .child(self.test_card(p, state, &s, cx))
                .into_any_element(),
            h_flex()
                .pt(px(14.))
                .child(danger_button(
                    p,
                    "remove-server",
                    "Remove Server…",
                    cx.listener(move |this, _, window, cx| {
                        sheets::confirm_remove_server(this.state.clone(), id, false, window, cx);
                    }),
                ))
                .into_any_element(),
        ]);
        Some(panel(p, body))
    }

    fn tunnels_card(
        &self,
        p: &'static Palette,
        state: &AppState,
        id: ServerId,
        cx: &Context<Self>,
    ) -> AnyElement {
        let rows = state.data.tunnels_of(id).enumerate().map(|(i, t)| {
            let tid = t.id;
            let health = health(state, t);
            card_row(p, i == 0)
                .min_h(px(42.))
                .child(tile(t.icon, t.color, 22.))
                .child(div().flex_1().truncate().child(t.name.clone()))
                .when(health.trouble.is_some() && health.label.is_empty(), |d| {
                    d.child(sub(p, "Stopped").text_color(hex(p.bad_text)))
                })
                .child(toggle(
                    p,
                    ElementId::named_usize("srv-switch", tid.0 as usize),
                    state.statuses.is_on(tid),
                    cx.listener(move |this, _, window, cx| {
                        this.act(window, cx, |s, _| s.toggle(tid));
                    }),
                ))
        });
        let none = state.data.tunnels_of(id).next().is_none();
        card(p)
            .children(rows)
            .child(card_row(p, none).min_h(px(38.)).child(link_button(
                p,
                "add-tunnel-here",
                "+ Add Tunnel",
                cx.listener(move |this, _, window, cx| {
                    sheets::tunnel_form(this.state.clone(), None, Some(id), None, window, cx);
                }),
            )))
            .into_any_element()
    }

    /// "Test Connection" and how the last one went.
    fn test_card(
        &self,
        p: &'static Palette,
        state: &AppState,
        s: &Server,
        cx: &Context<Self>,
    ) -> AnyElement {
        let id = s.id;
        let test = self
            .test
            .as_ref()
            .filter(|(of, _)| *of == id)
            .map(|(_, t)| t);
        let again = |label: &'static str| {
            button(
                p,
                "test-server",
                label,
                cx.listener(move |this, _, window, cx| this.test_server(id, window, cx)),
            )
        };
        let strong = |text: String, color: u32| {
            div()
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(hex(color))
                .child(text)
        };
        let (first, second, action) = match test {
            None => (
                strong("Not tested yet".into(), p.text),
                "Zish connects only when you ask or a tunnel starts.".to_string(),
                again("Test Connection"),
            ),
            Some(TestState::Running) => (
                strong("Connecting…".into(), p.text),
                match s.jump_id {
                    Some(j) => {
                        format!("{} through {}", s.display_name(), state.data.server_name(j))
                    }
                    None => s.display_name().to_string(),
                },
                button(
                    p,
                    "stop-test",
                    "Stop",
                    cx.listener(|this, _, _, cx| {
                        // Dropping the task cancels the test.
                        this.test_task = None;
                        this.test = None;
                        cx.notify();
                    }),
                ),
            ),
            Some(TestState::Passed(d)) => (
                strong(format!("✓ Connected in {} ms", d.as_millis()), p.ok_text),
                "The sign-in works.".into(),
                again("Test Again"),
            ),
            Some(TestState::Failed(f)) => (
                strong(f.title.clone(), p.bad_text),
                f.detail.clone(),
                if f.sign_in {
                    button(
                        p,
                        "edit-after-test",
                        "Edit…",
                        cx.listener(move |this, _, window, cx| {
                            let s = this.state.read(cx).data.server(id).cloned();
                            sheets::server_form(this.state.clone(), s, window, cx);
                        }),
                    )
                } else {
                    again("Test Again")
                },
            ),
        };
        card(p)
            .child(
                card_row(p, true)
                    .min_h(px(56.))
                    .py(px(8.))
                    .child(two_lines(first, sub(p, second)))
                    .child(action),
            )
            .into_any_element()
    }

    /// Logs in to a saved server and shows how it went.
    fn test_server(&mut self, id: ServerId, _: &mut Window, cx: &mut Context<Self>) {
        let Some(server) = self.state.read(cx).data.server(id).cloned() else {
            return;
        };
        let rx = self.state.read(cx).test_server(server, None);
        self.test = Some((id, TestState::Running));
        self.test_task = Some(cx.spawn(async move |this, cx| {
            let Ok(result) = rx.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                if let Err(ConnectError::HostKey(key)) = &result {
                    let key = (**key).clone();
                    this.state.update(cx, |s, cx| s.ask_about_key(key, cx));
                }
                this.test = Some((id, TestState::of(result)));
                // The test may have followed a freshly trusted key.
                if this.server == Some(id) {
                    this.select_server(id, cx);
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
}

fn connection_card(p: &Palette, state: &AppState, s: &Server) -> AnyElement {
    let jump = match s.jump_id {
        Some(j) => state.data.server_name(j).to_string(),
        None => "Nothing, directly".into(),
    };
    let sign_in = match s.auth_type {
        AuthType::Agent => "ssh-agent".to_string(),
        AuthType::Password => "Password".into(),
        AuthType::Key => sheets::shorten_home(&s.key_path),
    };
    card(p)
        .child(kv_row(
            p,
            true,
            "Address",
            mono(format!("{}:{}", s.host, s.port)),
        ))
        .child(kv_row(p, false, "User name", div().child(s.user.clone())))
        .child(kv_row(p, false, "Go through", div().child(jump)))
        .child(kv_row(
            p,
            false,
            "Sign in with",
            div().truncate().child(sign_in),
        ))
        .into_any_element()
}

fn host_key_card(p: &Palette, keys: &[KnownKey]) -> AnyElement {
    if keys.is_empty() {
        let text = "Not known yet: you’ll be asked on the first connection.";
        return card(p)
            .child(
                card_row(p, true)
                    .min_h(px(44.))
                    .py(px(8.))
                    .child(sub(p, text).flex_1().min_w_0()),
            )
            .into_any_element();
    }
    card(p)
        .children(keys.iter().enumerate().map(|(i, k)| {
            let key = format!(
                "{} · {}",
                algorithm_name(&k.algorithm),
                short_fingerprint(&k.fingerprint)
            );
            card_row(p, i == 0)
                .min_h(px(52.))
                .child(two_lines(mono(key), sub(p, "Saved in ~/.ssh/known_hosts")))
        }))
        .into_any_element()
}
