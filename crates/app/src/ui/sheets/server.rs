//! Add Server / Edit Server: where it is, how to sign in, and a test.

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Context, Entity, PathPromptOptions, Subscription, Task, Window, div, px,
};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::select::{Select, SelectState};
use gpui_component::{IndexPath, Sizable as _, WindowExt as _, h_flex};
use zeroize::Zeroizing;
use zish_core::model::{AuthType, Color, Icon, Server, ServerId};
use zish_core::ssh::ConnectError;

use super::form::{
    Choice, error_line, field, footer, label2, look_picker, notice, parse_port, segmented, sheet,
    show, tile_button, title,
};
use crate::state::AppState;
use crate::ui::components::{
    button, card, danger_button, glyph, link_button, section_title, sub, submit_button,
};
use crate::ui::icons::Glyph;
use crate::ui::palette::{Palette, hex, palette};
use crate::ui::testing::TestState;

/// The icons a server can wear.
const ICONS: &[Icon] = &[
    Icon::Server,
    Icon::Cloud,
    Icon::Database,
    Icon::Container,
    Icon::Lock,
    Icon::Home,
    Icon::Globe,
    Icon::Terminal,
    Icon::Key,
    Icon::Shield,
    Icon::Monitor,
    Icon::Chart,
];

const AUTHS: [AuthType; 3] = [AuthType::Agent, AuthType::Key, AuthType::Password];

pub struct ServerForm {
    state: Entity<AppState>,
    /// The server being edited, as saved.
    editing: Option<Server>,
    id: ServerId,
    icon: Icon,
    color: Color,
    picking: bool,
    address: Entity<InputState>,
    port: Entity<InputState>,
    user: Entity<InputState>,
    name: Entity<InputState>,
    /// The name follows the address until the user types one.
    name_typed: bool,
    auth: AuthType,
    key_path: Entity<InputState>,
    passphrase: Entity<InputState>,
    password: Entity<InputState>,
    jump: Entity<SelectState<Vec<Choice<Option<ServerId>>>>>,
    more: bool,
    test: Option<TestState>,
    test_task: Option<Task<()>>,
    agent: Option<String>,
    error: Option<String>,
    _tasks: Vec<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

/// Opens the form as a sheet: a new server, or `editing`.
pub fn open(state: Entity<AppState>, editing: Option<Server>, window: &mut Window, cx: &mut App) {
    let form = cx.new(|cx| ServerForm::new(state, editing, window, cx));
    show(form, 520., |_| {}, window, cx);
}

impl ServerForm {
    fn new(
        state: Entity<AppState>,
        editing: Option<Server>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let s = editing.clone().unwrap_or(Server {
            id: ServerId::NEW,
            name: String::new(),
            host: String::new(),
            port: 22,
            user: String::new(),
            auth_type: AuthType::Agent,
            key_path: String::new(),
            jump_id: None,
            icon: Server::DEFAULT_ICON,
            color: Server::DEFAULT_COLOR,
        });
        let input =
            |value: &str, placeholder: &str, window: &mut Window, cx: &mut Context<Self>| {
                let (value, placeholder) = (value.to_string(), placeholder.to_string());
                cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder(placeholder)
                        .default_value(value)
                })
            };
        let secret = |placeholder: &str, window: &mut Window, cx: &mut Context<Self>| {
            let placeholder = placeholder.to_string();
            cx.new(|cx| {
                InputState::new(window, cx)
                    .masked(true)
                    .placeholder(placeholder)
            })
        };
        let address = input(&s.host, "db.example.com", window, cx);
        let port = input(&s.port.to_string(), "22", window, cx);
        let user = input(&s.user, "deploy", window, cx);
        let name = input(&s.name, "db", window, cx);
        let key_path = input(&s.key_path, "~/.ssh/id_ed25519", window, cx);
        let keep = if s.id.is_new() {
            ""
        } else {
            "Leave empty to keep the stored one"
        };
        let passphrase = secret(
            if keep.is_empty() {
                "Only if the key has one"
            } else {
                keep
            },
            window,
            cx,
        );
        let password = secret(keep, window, cx);

        let mut jumps = vec![Choice {
            title: "None".into(),
            value: None,
        }];
        jumps.extend(
            state
                .read(cx)
                .data
                .servers
                .iter()
                .filter(|o| o.id != s.id)
                .map(|o| Choice {
                    title: o.display_name().to_string().into(),
                    value: Some(o.id),
                }),
        );
        let selected = jumps
            .iter()
            .position(|c| c.value == s.jump_id)
            .map(IndexPath::new);
        let jump = cx.new(|cx| SelectState::new(jumps, selected, window, cx));

        let subscriptions = vec![
            cx.subscribe_in(
                &address,
                window,
                |this, input, ev: &InputEvent, window, cx| {
                    if matches!(ev, InputEvent::Change) && !this.name_typed {
                        let name = short_name(&input.read(cx).value()).to_string();
                        this.name.update(cx, |n, cx| n.set_value(name, window, cx));
                    }
                },
            ),
            cx.subscribe(&name, |this, input, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) {
                    let typed = input.read(cx).value();
                    let host = this.address.read(cx).value();
                    this.name_typed = typed != short_name(&host);
                }
            }),
        ];

        let mut form = Self {
            state,
            id: s.id,
            icon: s.icon,
            color: s.color,
            picking: false,
            address,
            port,
            user,
            name,
            name_typed: editing
                .as_ref()
                .is_some_and(|e| e.name != short_name(&e.host)),
            editing,
            auth: s.auth_type,
            key_path,
            passphrase,
            password,
            jump,
            more: s.jump_id.is_some(),
            test: None,
            test_task: None,
            agent: None,
            error: None,
            _tasks: Vec::new(),
            _subscriptions: subscriptions,
        };
        form.count_agent_keys(cx);
        form
    }

    fn count_agent_keys(&mut self, cx: &mut Context<Self>) {
        let rx = self.state.read(cx).agent_key_count();
        self._tasks.push(cx.spawn(async move |this, cx| {
            let text = match rx.await {
                Ok(Ok(0)) => "No keys loaded: add one with ssh-add".to_string(),
                Ok(Ok(1)) => "1 key found".into(),
                Ok(Ok(n)) => format!("{n} keys found"),
                Ok(Err(_)) | Err(_) => "ssh-agent is not running".into(),
            };
            let _ = this.update(cx, |this, cx| {
                this.agent = Some(text);
                cx.notify();
            });
        }));
    }

    /// The server as typed, checked.
    fn draft(&self, cx: &App) -> anyhow::Result<Server> {
        let text = |i: &Entity<InputState>| i.read(cx).value().trim().to_string();
        let host = text(&self.address);
        let name = text(&self.name);
        let s = Server {
            id: self.id,
            name: if name.is_empty() {
                short_name(&host).to_string()
            } else {
                name
            },
            host,
            port: parse_port(&text(&self.port))
                .ok_or_else(|| anyhow::anyhow!("The port must be a number from 1 to 65535."))?,
            user: text(&self.user),
            auth_type: self.auth,
            key_path: if self.auth == AuthType::Key {
                expand_home(&text(&self.key_path))
            } else {
                String::new()
            },
            jump_id: self.jump.read(cx).selected_value().copied().flatten(),
            icon: self.icon,
            color: self.color,
        };
        s.validate()?;
        let stored = self
            .editing
            .as_ref()
            .is_some_and(|e| e.auth_type == AuthType::Password);
        if s.auth_type == AuthType::Password && !stored && self.typed_secret(cx).is_none() {
            anyhow::bail!("Type the password.");
        }
        Ok(s)
    }

    /// What the user typed for the chosen auth method, if anything.
    fn typed_secret(&self, cx: &App) -> Option<Zeroizing<String>> {
        let input = match self.auth {
            AuthType::Password => &self.password,
            AuthType::Key => &self.passphrase,
            AuthType::Agent => return None,
        };
        let v = input.read(cx).value();
        (!v.is_empty()).then(|| Zeroizing::new(v.to_string()))
    }

    /// Saves and closes; on a failure the sheet stays, with the reason.
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let result = self.draft(cx).and_then(|s| {
            let secret = self.typed_secret(cx);
            self.state
                .update(cx, |st, cx| st.save_server(&s, secret, cx))
        });
        match result {
            Ok(_) => window.close_dialog(cx),
            Err(e) => {
                self.error = Some(e.to_string());
                cx.notify();
            }
        }
    }

    fn run_test(&mut self, cx: &mut Context<Self>) {
        self.error = None;
        let server = match self.draft(cx) {
            Ok(s) => s,
            Err(e) => {
                self.error = Some(e.to_string());
                cx.notify();
                return;
            }
        };
        let rx = self
            .state
            .read(cx)
            .test_server(server, self.typed_secret(cx));
        self.test = Some(TestState::Running);
        self.test_task = Some(cx.spawn(async move |this, cx| {
            let Ok(result) = rx.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                let result = match result {
                    Err(ConnectError::HostKey(key)) => {
                        this.state
                            .update(cx, |s, cx| s.ask_about_key((*key).clone(), cx));
                        Err(ConnectError::HostKey(key))
                    }
                    other => other,
                };
                this.test = Some(TestState::of(result));
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// What saving does to the tunnels that are on.
    fn consequence(&self, cx: &App) -> Option<String> {
        let saved = self.editing.as_ref()?;
        let changed =
            self.typed_secret(cx).is_some() || self.draft(cx).is_ok_and(|d| !d.same_login(saved));
        let state = self.state.read(cx);
        let on = state.running_through(saved.id);
        let names: Vec<_> = on
            .iter()
            .filter_map(|id| state.data.tunnel(*id))
            .map(|t| t.name.as_str())
            .collect();
        match names.as_slice() {
            _ if !changed => None,
            [] => None,
            [one] => Some(format!("Saving reconnects {one}, which is on now.")),
            many => Some(format!(
                "Saving reconnects {}, which are on now.",
                list(many)
            )),
        }
    }

    fn choose_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose".into()),
        });
        self._tasks.push(cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.key_path.update(cx, |k, cx| {
                    k.set_value(path.display().to_string(), window, cx)
                });
            });
        }));
    }

    /// How the test went, on the footer's line.
    fn test_line(&self, p: &Palette) -> Option<AnyElement> {
        let line = |text: String, color| {
            div()
                .min_w_0()
                .text_size(px(12.))
                .text_color(hex(color))
                .truncate()
                .child(text)
                .into_any_element()
        };
        Some(match self.test.as_ref()? {
            TestState::Running => line("Connecting…".into(), p.muted),
            TestState::Passed(d) => line(format!("✓ Connected in {} ms", d.as_millis()), p.ok_text),
            TestState::Failed(f) => line(f.title.clone(), p.bad_text),
        })
    }

    /// Who depends on the server, or where else servers come from.
    fn note(&self, cx: &App) -> String {
        let data = &self.state.read(cx).data;
        let names: Vec<_> = data.tunnels_of(self.id).map(|t| t.name.as_str()).collect();
        match (self.editing.is_some(), names.as_slice()) {
            (false, _) => "Click the icon to change it".into(),
            (true, []) => "No tunnel uses it yet".into(),
            (true, [one]) => format!("Used by 1 tunnel: {one}"),
            (true, many) => format!("Used by {} tunnels: {}", many.len(), many.join(", ")),
        }
    }

    fn auth_rows(&self, p: &'static Palette, cx: &Context<Self>) -> Vec<AnyElement> {
        let wide = |e: gpui::Div| e.w(px(CONTROL));
        match self.auth {
            AuthType::Agent => vec![field(
                p,
                false,
                "Keys in your ssh-agent",
                sub(p, self.agent.clone().unwrap_or_else(|| "Looking…".into())),
            )],
            AuthType::Key => vec![
                field(
                    p,
                    false,
                    "Key file",
                    wide(h_flex())
                        .gap(px(6.))
                        .child(div().flex_1().child(Input::new(&self.key_path).small()))
                        .child(button(
                            p,
                            "choose-key",
                            "Choose…",
                            cx.listener(|this, _, window, cx| this.choose_key(window, cx)),
                        )),
                ),
                field(
                    p,
                    false,
                    label2(p, "Passphrase", "Only if the key has one"),
                    wide(div()).child(Input::new(&self.passphrase).small().mask_toggle()),
                ),
            ],
            AuthType::Password => vec![field(
                p,
                false,
                "Password",
                wide(div()).child(Input::new(&self.password).small().mask_toggle()),
            )],
        }
    }
}

/// The width of a row's control.
const CONTROL: f32 = 270.;

impl Render for ServerForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let entity = cx.entity();
        let new = self.editing.is_none();
        let small = |i: &Entity<InputState>, w: f32| div().w(px(w)).child(Input::new(i).small());

        let auth_index = AUTHS.iter().position(|a| *a == self.auth).unwrap_or(0);
        let pick_auth = {
            let entity = entity.clone();
            move |i: usize, _: &mut Window, cx: &mut App| {
                entity.update(cx, |f, cx| {
                    f.auth = AUTHS[i];
                    f.test = None;
                    cx.notify();
                });
            }
        };
        let kept = match self.auth {
            AuthType::Agent => "Uses keys already loaded with ssh-add. Zish stores nothing.",
            AuthType::Key => "The passphrase is kept in your Mac’s Keychain, never in a file.",
            AuthType::Password => "The password is kept in your Mac’s Keychain, never in a file.",
        };

        let mut body: Vec<AnyElement> = Vec::new();
        body.extend(self.consequence(cx).map(|text| notice(p, text)));
        body.push(section_title(
            p,
            if new {
                "Where is the server?"
            } else {
                "Server"
            },
        ));
        let name_label: AnyElement = if new {
            label2(p, "Name in Zish", "Filled in from the address").into_any_element()
        } else {
            "Name in Zish".into_any_element()
        };
        body.push(
            card(p)
                .child(field(
                    p,
                    true,
                    "Address",
                    h_flex()
                        .gap(px(6.))
                        .child(small(&self.address, CONTROL - 64.))
                        .child(small(&self.port, 58.)),
                ))
                .child(field(p, false, "User name", small(&self.user, CONTROL)))
                .child(field(p, false, name_label, small(&self.name, CONTROL)))
                .into_any_element(),
        );
        body.push(section_title(p, "Sign in with"));
        body.push(
            card(p)
                .child(div().px(px(12.)).py(px(8.)).child(segmented(
                    p,
                    "auth",
                    &["ssh-agent", "Key file", "Password"],
                    auth_index,
                    pick_auth,
                )))
                .children(self.auth_rows(p, cx))
                .child(
                    h_flex()
                        .gap(px(10.))
                        .min_h(px(36.))
                        .px(px(12.))
                        .border_t_1()
                        .border_color(hex(p.row_line))
                        .child(glyph(Glyph::Lock, 14., hex(p.muted)))
                        .child(sub(p, kept)),
                )
                .into_any_element(),
        );
        body.push(
            h_flex()
                .pt(px(14.))
                .pl(px(12.))
                .child(link_button(
                    p,
                    "more",
                    if self.more {
                        "Fewer options"
                    } else {
                        "More options…"
                    },
                    cx.listener(|this, _, _, cx| {
                        this.more = !this.more;
                        cx.notify();
                    }),
                ))
                .into_any_element(),
        );
        if self.more {
            body.push(
                card(p)
                    .mt(px(10.))
                    .child(field(
                        p,
                        true,
                        label2(
                            p,
                            "Go through another server",
                            "Only if this one can’t be reached directly",
                        ),
                        div().w(px(180.)).child(Select::new(&self.jump).small()),
                    ))
                    .into_any_element(),
            );
        }
        if !new {
            let id = self.id;
            body.push(
                h_flex()
                    .pt(px(16.))
                    .child(danger_button(
                        p,
                        "remove",
                        "Remove Server…",
                        cx.listener(move |this, _, window, cx| {
                            super::confirm_remove_server(this.state.clone(), id, true, window, cx);
                        }),
                    ))
                    .into_any_element(),
            );
        }
        body.extend(error_line(p, self.error.as_deref()));

        let testing = matches!(self.test, Some(TestState::Running));
        let test_button = match &self.test {
            Some(TestState::Running) => button(
                p,
                "test",
                "Stop",
                cx.listener(|this, _, _, cx| {
                    // Dropping the task cancels the test.
                    this.test_task = None;
                    this.test = None;
                    cx.notify();
                }),
            ),
            tested => button(
                p,
                "test",
                if tested.is_some() {
                    "Test Again"
                } else {
                    "Test Connection"
                },
                cx.listener(|this, _, _, cx| this.run_test(cx)),
            ),
        };
        let ready = self.draft(cx).is_ok() && !testing;
        let mut left = vec![test_button.into_any_element()];
        left.extend(self.test_line(p));
        let foot = footer(left)
            .child(button(p, "cancel", "Cancel", |_, window, cx| {
                window.close_dialog(cx);
            }))
            .child(submit_button(
                p,
                "save",
                if new { "Add Server" } else { "Save" },
                ready,
                cx.listener(|this, _, window, cx| this.save(window, cx)),
            ));

        let header = h_flex()
            .gap(px(12.))
            .child(tile_button(
                self.icon,
                self.color,
                cx.listener(|this, _, _, cx| {
                    this.picking = !this.picking;
                    cx.notify();
                }),
            ))
            .child(title(
                p,
                if new { "Add Server" } else { "Edit Server" },
                self.note(cx),
            ));
        let look = self.picking.then(|| {
            let (on_icon, on_color) = (entity.clone(), entity.clone());
            look_picker(
                p,
                ICONS,
                (self.icon, self.color),
                move |i, _, cx| {
                    on_icon.update(cx, |f, cx| {
                        f.icon = i;
                        cx.notify();
                    })
                },
                move |c, _, cx| {
                    on_color.update(cx, |f, cx| {
                        f.color = c;
                        cx.notify();
                    })
                },
                cx.listener(|this, _, _, cx| {
                    this.picking = false;
                    cx.notify();
                }),
            )
        });
        sheet(p, header, body, foot, window).children(look)
    }
}

/// "a", "a and b", "a, b and c".
pub(super) fn list(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => one.to_string(),
        [start @ .., last] => format!("{} and {last}", start.join(", ")),
    }
}

/// The name an address suggests: its first label (`db-02.example.com` →
/// `db-02`), or all of it for an IP address or a single label.
fn short_name(host: &str) -> &str {
    let host = host.trim();
    if host.parse::<std::net::IpAddr>().is_ok() {
        return host;
    }
    host.split('.').next().unwrap_or(host)
}

/// `~/x` → `/Users/me/x`: key paths are stored absolute.
fn expand_home(path: &str) -> String {
    match (path.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(home)) => std::path::Path::new(&home).join(rest).display().to_string(),
        _ => path.to_string(),
    }
}

/// `/Users/me/x` → `~/x`, for showing a path.
pub(in crate::ui) fn shorten_home(path: &str) -> String {
    std::env::var("HOME")
        .ok()
        .and_then(|home| {
            path.strip_prefix(&format!("{home}/"))
                .map(|r| format!("~/{r}"))
        })
        .unwrap_or_else(|| path.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_come_from_addresses() {
        assert_eq!(short_name("db-02.example.com"), "db-02");
        assert_eq!(short_name("10.0.4.12"), "10.0.4.12");
        assert_eq!(short_name("nas"), "nas");
        assert_eq!(list(&["a", "b", "c"]), "a, b and c");
    }
}
