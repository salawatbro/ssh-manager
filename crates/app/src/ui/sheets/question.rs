//! What a connection asks of the user on its way: is this the right server
//! (its host key), the password again, a one-time code.
//!
//! The view shows one [`Question`] of the state's list. Answering or
//! dismissing it takes it off the list, and the window then closes the
//! dialog: nothing here closes it by hand.

use gpui::prelude::*;
use gpui::{
    AnyElement, App, ClipboardItem, Context, Entity, FontWeight, Subscription, Window, div, px,
};
use gpui_component::checkbox::Checkbox;
use gpui_component::dialog::DialogId;
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::{h_flex, v_flex};
use zeroize::Zeroizing;
use zish_core::ssh::{AuthError, AuthReason, HostKeyError, HostKeyInfo, KnownKey};
use zish_core::tunnel::CodeRequest;

use super::form::{error_line, rich, show};
use crate::state::{AppState, Ask, Question};
use crate::ui::components::{
    algorithm_name, button, card, danger_button, glyph, link_button, mono, primary_button,
    row_fill, sub, submit_button,
};
use crate::ui::icons::Glyph;
use crate::ui::palette::{Palette, hex, palette};

pub struct QuestionView {
    state: Entity<AppState>,
    question: Question,
    /// The password or the code.
    secret: Entity<InputState>,
    save: bool,
    /// A changed key: past the first "are you sure".
    replacing: bool,
    confirmed: bool,
    error: Option<String>,
    _subscription: Subscription,
}

pub fn open(
    state: Entity<AppState>,
    question: Question,
    window: &mut Window,
    cx: &mut App,
) -> DialogId {
    let id = question.id;
    let on_close = {
        let state = state.clone();
        move |cx: &mut App| state.update(cx, |s, cx| s.dismiss(id, cx))
    };
    let view = cx.new(|cx| QuestionView::new(state, question, window, cx));
    show(view, 440., on_close, window, cx)
}

impl QuestionView {
    fn new(
        state: Entity<AppState>,
        question: Question,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let hidden = matches!(question.ask, Ask::SignIn(_));
        let secret = cx.new(|cx| InputState::new(window, cx).masked(hidden));
        if !matches!(question.ask, Ask::HostKey(_)) {
            secret.update(cx, |s, cx| s.focus(window, cx));
        }
        let subscription = cx.subscribe(&secret, |this, _, ev: &InputEvent, cx| match ev {
            InputEvent::Change => cx.notify(),
            InputEvent::PressEnter { .. } => this.submit(cx),
            _ => {}
        });
        Self {
            state,
            question,
            secret,
            save: true,
            replacing: false,
            confirmed: false,
            error: None,
            _subscription: subscription,
        }
    }

    fn dismiss(&mut self, cx: &mut Context<Self>) {
        let id = self.question.id;
        self.state.update(cx, |s, cx| s.dismiss(id, cx));
    }

    /// Sends the typed password or code.
    fn submit(&mut self, cx: &mut Context<Self>) {
        let typed = Zeroizing::new(self.secret.read(cx).value().to_string());
        if typed.is_empty() {
            return;
        }
        let (id, save) = (self.question.id, self.save);
        match &self.question.ask {
            Ask::SignIn(e) => {
                let server = e.server_id;
                self.act(cx, |s, cx| s.sign_in(id, server, typed, save, cx));
            }
            Ask::Code(_) => {
                let code = Zeroizing::new(typed.trim().to_string());
                self.act(cx, |s, cx| {
                    s.answer_code(id, code, cx);
                    Ok(())
                });
            }
            Ask::HostKey(_) => {}
        }
    }

    fn act(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut AppState, &mut Context<AppState>) -> anyhow::Result<()>,
    ) {
        if let Err(e) = self.state.update(cx, f) {
            self.error = Some(e.to_string());
            cx.notify();
        }
    }

    /// "Starting postgres, through bastion": what the question is about.
    fn occasion(&self, asking: Option<&AuthError>, cx: &App) -> String {
        let data = &self.state.read(cx).data;
        let tunnels: Vec<_> = self
            .question
            .tunnels
            .iter()
            .filter_map(|id| data.tunnel(*id))
            .collect();
        let Some(first) = tunnels.first() else {
            return "Testing the connection".into();
        };
        let mut text = format!("Starting {}", first.name);
        if tunnels.len() > 1 {
            text.push_str(&format!(" and {} more", tunnels.len() - 1));
        }
        if let Some(e) = asking.filter(|e| e.server_id != first.server_id) {
            text.push_str(&format!(", through {}", e.server_name));
        }
        text
    }

    fn cancel(&self, p: &Palette, cx: &Context<Self>) -> AnyElement {
        button(
            p,
            "cancel",
            "Cancel",
            cx.listener(|this, _, _, cx| this.dismiss(cx)),
        )
        .into_any_element()
    }

    fn new_key(
        &self,
        p: &'static Palette,
        info: &HostKeyInfo,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let (id, key) = (self.question.id, info.clone());
        let copy = info.fingerprint.clone();
        vec![
            head(
                p,
                (Glyph::Key, p.accent_text, p.accent_soft),
                "Is this the right server?",
                rich(&[
                    ("Zish is connecting to ", false),
                    (&info.server_name, true),
                    (
                        &format!(
                            " ({}) for the first time. Compare its key with the one your server admin gave you.",
                            info.host
                        ),
                        false,
                    ),
                ]),
            ),
            card(p)
                .px(px(14.))
                .py(px(10.))
                .gap(px(4.))
                .child(
                    h_flex()
                        .child(
                            caption(
                                p.muted,
                                format!("{} key fingerprint", algorithm_name(&info.algorithm)),
                            )
                            .flex_1(),
                        )
                        .child(link_button(p, "copy-key", "Copy", move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
                        })),
                )
                .child(mono(info.fingerprint.clone()))
                .into_any_element(),
            sub(
                p,
                "If you trust it, Zish saves it in ~/.ssh/known_hosts and won’t ask again.",
            )
            .into_any_element(),
            buttons(vec![
                self.cancel(p, cx),
                primary_button(
                    p,
                    "trust",
                    "Trust and Connect",
                    cx.listener(move |this, _, _, cx| {
                        this.act(cx, |s, cx| s.trust(id, &key, cx));
                    }),
                )
                .into_any_element(),
            ]),
        ]
    }

    fn changed_key(
        &self,
        p: &'static Palette,
        info: &HostKeyInfo,
        saved: &KnownKey,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let warning = (Glyph::Warning, p.bad_text, p.bad_soft);
        if self.replacing {
            let (id, key, sure) = (self.question.id, info.clone(), self.confirmed);
            return vec![
                head(
                    p,
                    warning,
                    format!("Replace the key for {}?", info.server_name),
                    rich(&[(
                        "Do this only if your server admin confirmed the new key. If someone is intercepting the connection, they could read everything this server sends.",
                        false,
                    )]),
                ),
                Checkbox::new("confirmed")
                    .label("My server admin confirmed the new key")
                    .checked(sure)
                    .on_click(cx.listener(|this, on: &bool, _, cx| {
                        this.confirmed = *on;
                        cx.notify();
                    }))
                    .into_any_element(),
                buttons(vec![
                    submit_button(
                        p,
                        "replace",
                        "Replace and Connect",
                        sure,
                        cx.listener(move |this, _, _, cx| {
                            this.act(cx, |s, cx| s.replace_key(id, &key, cx));
                        }),
                    )
                    .when(sure, |b| {
                        // Possible now, but never the button that calls out.
                        b.bg(hex(p.button))
                            .border_color(hex(p.field_border))
                            .text_color(hex(p.bad_text))
                    })
                    .into_any_element(),
                    div().flex_1().into_any_element(),
                    primary_button(
                        p,
                        "cancel",
                        "Cancel",
                        cx.listener(|this, _, _, cx| this.dismiss(cx)),
                    )
                    .into_any_element(),
                ]),
            ];
        }
        let name = algorithm_name(&info.algorithm);
        vec![
            head(
                p,
                warning,
                format!("{} sent a different key", info.server_name),
                rich(&[
                    (
                        "This happens when a server is reinstalled, but it can also mean someone is intercepting the connection. ",
                        false,
                    ),
                    ("Zish didn’t connect.", true),
                ]),
            ),
            card(p)
                .child(
                    v_flex()
                        .gap(px(4.))
                        .px(px(14.))
                        .py(px(10.))
                        .child(caption(
                            p.muted,
                            format!("Saved in ~/.ssh/known_hosts · {name}"),
                        ))
                        .child(mono(saved.fingerprint.clone())),
                )
                .child(
                    row_fill(v_flex(), p.bad_row, false, true)
                        .gap(px(4.))
                        .px(px(14.))
                        .py(px(10.))
                        .border_t_1()
                        .border_color(hex(p.row_line))
                        .child(caption(p.bad_text, format!("Sent now · {name}")))
                        .child(mono(info.fingerprint.clone()).text_color(hex(p.bad_text))),
                )
                .into_any_element(),
            buttons(vec![
                danger_button(
                    p,
                    "replace-saved",
                    "Replace Saved Key…",
                    cx.listener(|this, _, _, cx| {
                        this.replacing = true;
                        cx.notify();
                    }),
                )
                .into_any_element(),
                div().flex_1().into_any_element(),
                primary_button(
                    p,
                    "dont",
                    "Don’t Connect",
                    cx.listener(|this, _, _, cx| this.dismiss(cx)),
                )
                .into_any_element(),
            ]),
        ]
    }

    fn sign_in(&self, p: &'static Palette, e: &AuthError, cx: &Context<Self>) -> Vec<AnyElement> {
        let password = |text: gpui::StyledText| {
            vec![
                head(
                    p,
                    (Glyph::Lock, p.bad_text, p.bad_soft),
                    format!("Couldn’t sign in to {}", e.server_name),
                    text,
                ),
                v_flex()
                    .gap(px(6.))
                    .child(caption(
                        p.muted,
                        format!("Password for {} on {}", e.user, e.server_name),
                    ))
                    .child(Input::new(&self.secret).mask_toggle())
                    .into_any_element(),
                Checkbox::new("save")
                    .label("Save it in Keychain")
                    .checked(self.save)
                    .on_click(cx.listener(|this, on: &bool, _, cx| {
                        this.save = *on;
                        cx.notify();
                    }))
                    .into_any_element(),
                buttons(vec![
                    self.cancel(p, cx),
                    self.send_button(p, "Try Again", cx),
                ]),
            ]
        };
        let explained = |title: String, text: gpui::StyledText, advice: &'static str| {
            let server = e.server_id;
            vec![
                head(p, (Glyph::Key, p.warn_text, p.warn_soft), title, text),
                card(p)
                    .px(px(14.))
                    .py(px(10.))
                    .text_size(px(12.5))
                    .text_color(hex(p.body_text))
                    .child(advice)
                    .into_any_element(),
                buttons(vec![
                    self.cancel(p, cx),
                    primary_button(
                        p,
                        "edit-server",
                        "Edit Server…",
                        cx.listener(move |this, _, window, cx| {
                            this.dismiss(cx);
                            let saved = this.state.read(cx).data.server(server).cloned();
                            super::server_form(this.state.clone(), saved, window, cx);
                        }),
                    )
                    .into_any_element(),
                ]),
            ]
        };
        let refused = format!("{} didn’t accept your key", e.server_name);
        const KEY_ADVICE: &str = "Check that the user name is right and that your public key is in ~/.ssh/authorized_keys on the server.";
        match &e.reason {
            AuthReason::WrongPassword => password(rich(&[
                ("The server didn’t accept the password for ", false),
                (&e.user, true),
                (".", false),
            ])),
            AuthReason::NoPassword => password(rich(&[
                ("Zish has no password for ", false),
                (&e.user, true),
                (" on this server.", false),
            ])),
            AuthReason::KeyRefused(path) => explained(
                refused,
                rich(&[
                    ("Signing in as ", false),
                    (&e.user, true),
                    (
                        &format!(" with {} was refused.", super::server::shorten_home(path)),
                        false,
                    ),
                ]),
                KEY_ADVICE,
            ),
            AuthReason::AgentRefused => explained(
                refused,
                rich(&[
                    ("Signing in as ", false),
                    (&e.user, true),
                    (" with the keys in your ssh-agent was refused.", false),
                ]),
                KEY_ADVICE,
            ),
            AuthReason::Agent(why) => explained(
                format!("Couldn’t sign in to {}", e.server_name),
                rich(&[(why, false)]),
                "Load a key with ssh-add, or choose another way to sign in to this server.",
            ),
            AuthReason::Unsupported => explained(
                format!("Couldn’t sign in to {}", e.server_name),
                rich(&[(
                    "The server wants a sign-in step that Zish does not know.",
                    false,
                )]),
                "Ask your server admin which ways to sign in this server accepts.",
            ),
            AuthReason::CodeRefused => {
                let id = self.question.id;
                vec![
                    head(
                        p,
                        (Glyph::Shield, p.bad_text, p.bad_soft),
                        format!("Couldn’t sign in to {}", e.server_name),
                        rich(&[(
                            "The server didn’t accept the code. Codes change every few seconds, so use a new one.",
                            false,
                        )]),
                    ),
                    buttons(vec![
                        self.cancel(p, cx),
                        primary_button(
                            p,
                            "again",
                            "Try Again",
                            cx.listener(move |this, _, _, cx| {
                                this.act(cx, |s, cx| s.start_again(id, cx));
                            }),
                        )
                        .into_any_element(),
                    ]),
                ]
            }
        }
    }

    fn code(
        &self,
        p: &'static Palette,
        request: &CodeRequest,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        vec![
            head(
                p,
                (Glyph::Shield, p.accent_text, p.accent_soft),
                format!("{} asks for a code", request.server_name),
                // The server's own words: it may want something else than
                // six digits from an app.
                rich(&[("It says: ", false), (&request.prompt, true)]),
            ),
            div()
                .w(px(220.))
                .mx_auto()
                .child(Input::new(&self.secret).text_size(px(18.)).text_center())
                .into_any_element(),
            sub(p, "The code is used once and never saved.")
                .text_center()
                .into_any_element(),
            buttons(vec![
                self.cancel(p, cx),
                self.send_button(p, "Continue", cx),
            ]),
        ]
    }

    fn send_button(&self, p: &Palette, label: &'static str, cx: &Context<Self>) -> AnyElement {
        let ready = !self.secret.read(cx).value().is_empty();
        submit_button(
            p,
            "send",
            label,
            ready,
            cx.listener(|this, _, _, cx| this.submit(cx)),
        )
        .into_any_element()
    }
}

impl Render for QuestionView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        // More tunnels may have come to the same question meanwhile.
        if let Some(q) = self.state.read(cx).questions.get(self.question.id) {
            self.question = q.clone();
        }
        let (asking, body) = match &self.question.ask {
            Ask::HostKey(HostKeyError::Unknown(info)) => (None, self.new_key(p, info, cx)),
            Ask::HostKey(HostKeyError::Changed { info, saved }) => {
                (None, self.changed_key(p, info, saved, cx))
            }
            Ask::SignIn(e) => (Some(e), self.sign_in(p, e, cx)),
            Ask::Code(request) => (None, self.code(p, request, cx)),
        };
        v_flex()
            .p(px(22.))
            .gap(px(14.))
            .text_size(px(13.))
            .text_color(hex(p.text))
            .child(sub(p, self.occasion(asking, cx)))
            .children(body)
            .children(error_line(p, self.error.as_deref()))
    }
}

/// The icon in its circle, the question, and the paragraph under it.
fn head(
    p: &Palette,
    (icon, ink, soft): (Glyph, u32, u32),
    title: impl Into<gpui::SharedString>,
    text: impl IntoElement,
) -> AnyElement {
    h_flex()
        .items_start()
        .gap(px(14.))
        .child(
            div()
                .flex_none()
                .size(px(48.))
                .rounded(px(24.))
                .bg(hex(soft))
                .flex()
                .items_center()
                .justify_center()
                .child(glyph(icon, 24., hex(ink))),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap(px(5.))
                .child(
                    div()
                        .text_size(px(16.))
                        .font_weight(FontWeight::BOLD)
                        .child(title.into()),
                )
                .child(div().text_color(hex(p.body_text)).child(text)),
        )
        .into_any_element()
}

fn caption(color: u32, text: impl Into<gpui::SharedString>) -> gpui::Div {
    div()
        .text_size(px(12.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(hex(color))
        .child(text.into())
}

fn buttons(items: Vec<AnyElement>) -> AnyElement {
    h_flex()
        .justify_end()
        .gap(px(8.))
        .children(items)
        .into_any_element()
}
