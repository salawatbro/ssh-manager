//! Add Tunnel / Edit Tunnel: which server, what it does, its ports, its
//! name and group, and when it is on.

use gpui::prelude::*;
use gpui::{AnyElement, App, Context, ElementId, Entity, Subscription, Window, div, px};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::select::{Select, SelectState};
use gpui_component::{IndexPath, Sizable as _, WindowExt as _, h_flex, v_flex};
use zish_core::loopback;
use zish_core::model::{Color, GroupId, Icon, ServerId, Tunnel, TunnelId, TunnelKind, TurnOn};
use zish_core::ports::{self, PortState};

use super::form::{
    Choice, error_line, field, footer, hint, label2, look_picker, notice, parse_port, segmented,
    sheet, show, tile_button, title,
};
use super::networks::Networks;
use crate::actions::AllowLocation;
use crate::state::{AppState, Permission};
use crate::ui::components::{
    button, card, danger_button, glyph, link_button, section_title, sub, submit_button, toggle,
};
use crate::ui::format;
use crate::ui::icons::Glyph;
use crate::ui::palette::{Palette, hex, palette};

/// The icons a tunnel can wear.
const ICONS: &[Icon] = &[
    Icon::Database,
    Icon::Layers,
    Icon::Globe,
    Icon::Monitor,
    Icon::Container,
    Icon::Plug,
    Icon::Server,
    Icon::Lock,
    Icon::Terminal,
    Icon::Mail,
    Icon::Chart,
    Icon::Cloud,
];

/// Services people open often, for "Open a service".
struct Preset {
    label: &'static str,
    name: &'static str,
    port: u16,
    icon: Icon,
    color: Color,
}

const PRESETS: &[Preset] = &[
    Preset {
        label: "Postgres",
        name: "postgres",
        port: 5432,
        icon: Icon::Database,
        color: Color::Blue,
    },
    Preset {
        label: "MySQL",
        name: "mysql",
        port: 3306,
        icon: Icon::Database,
        color: Color::Orange,
    },
    Preset {
        label: "Redis",
        name: "redis",
        port: 6379,
        icon: Icon::Layers,
        color: Color::Red,
    },
    Preset {
        label: "Web panel",
        name: "web-panel",
        port: 8080,
        icon: Icon::Monitor,
        color: Color::Purple,
    },
];

/// What the tunnel does, in the words the form uses.
struct Kind {
    kind: TunnelKind,
    title: &'static str,
    hint: &'static str,
    step: &'static str,
    glyph: Glyph,
}

const KINDS: [Kind; 3] = [
    Kind {
        kind: TunnelKind::Local,
        title: "Open a service",
        hint: "Use a database or panel from the server on this Mac.",
        step: "Which service?",
        glyph: Glyph::OpenService,
    },
    Kind {
        kind: TunnelKind::Remote,
        title: "Share an app",
        hint: "Let the server reach one app running on this Mac.",
        step: "Which ports?",
        glyph: Glyph::ShareMac,
    },
    Kind {
        kind: TunnelKind::Socks,
        title: "Web proxy",
        hint: "Browse the web through the server.",
        step: "Proxy port",
        glyph: Glyph::WebProxy,
    },
];

/// The loopback address tunnels listen on unless the user changes it.
const LOOPBACK: &str = "127.0.0.1";
const LOCALHOST: &str = "localhost";

/// "Turn on": the choices of the form, in its order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum When {
    Manually,
    WithMac,
    ByWifi,
}

impl When {
    const ALL: [When; 3] = [When::Manually, When::WithMac, When::ByWifi];
}

pub struct TunnelForm {
    state: Entity<AppState>,
    /// The tunnel being edited, as saved.
    editing: Option<Tunnel>,
    kind: TunnelKind,
    preset: Option<usize>,
    icon: Icon,
    color: Color,
    picking: bool,
    server: Entity<SelectState<Vec<Choice<ServerId>>>>,
    group: Entity<SelectState<Vec<Choice<Option<GroupId>>>>>,
    /// `-L`: the destination host seen from the server.
    host: Entity<InputState>,
    /// `-L`: the destination port; `-R`: the port of the app on this Mac.
    port: Entity<InputState>,
    /// `-L`/SOCKS: the port on this Mac; `-R`: the port on the server.
    listen: Entity<InputState>,
    name: Entity<InputState>,
    /// The name the form filled in; a different one was typed by the user.
    auto_name: String,
    when: When,
    /// The Wi-Fi rule, used with [`When::ByWifi`].
    networks: Entity<Networks>,
    reconnect: bool,
    /// `-L`/SOCKS: the address on this Mac, `localhost` or `127.x.y.z`.
    address: Entity<InputState>,
    /// What became of trying `address` and `listen` (`-L`, SOCKS); `None`
    /// while one of them is not typed right.
    listen_state: Option<PortState>,
    error: Option<String>,
    servers_seen: usize,
    _subscriptions: Vec<Subscription>,
}

fn server_choices(state: &Entity<AppState>, cx: &App) -> Vec<Choice<ServerId>> {
    state
        .read(cx)
        .data
        .servers
        .iter()
        .map(|s| Choice {
            title: format!("{}  ({}@{})", s.display_name(), s.user, s.host).into(),
            value: s.id,
        })
        .collect()
}

/// Opens the form as a sheet: a new tunnel (on `server`, in `group` when
/// given), or `editing`.
pub fn open(
    state: Entity<AppState>,
    editing: Option<Tunnel>,
    server: Option<ServerId>,
    group: Option<GroupId>,
    window: &mut Window,
    cx: &mut App,
) {
    let form = cx.new(|cx| TunnelForm::new(state, editing, server, group, window, cx));
    show(form, 520., |_| {}, window, cx);
}

/// Opens the form for a new tunnel to a port of `server`, called `name` if
/// it is known who holds it.
pub fn open_to(
    state: Entity<AppState>,
    server: ServerId,
    host: &str,
    port: u16,
    name: Option<&str>,
    window: &mut Window,
    cx: &mut App,
) {
    let form = cx.new(|cx| {
        let mut form = TunnelForm::new(state, None, Some(server), None, window, cx);
        form.go_to(host, port, name, window, cx);
        form
    });
    show(form, 520., |_| {}, window, cx);
}

impl TunnelForm {
    fn new(
        state: Entity<AppState>,
        editing: Option<Tunnel>,
        server: Option<ServerId>,
        group: Option<GroupId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let data = &state.read(cx).data;
        let servers = server_choices(&state, cx);
        let want_server = editing
            .as_ref()
            .map(|t| t.server_id)
            .or(server)
            .or(servers.first().map(|c| c.value));
        let server_index = servers
            .iter()
            .position(|c| Some(c.value) == want_server)
            .map(IndexPath::new);
        let mut groups = vec![Choice {
            title: "None".into(),
            value: None,
        }];
        groups.extend(data.groups.iter().map(|g| Choice {
            title: g.name.clone().into(),
            value: Some(g.id),
        }));
        let want_group = editing.as_ref().map_or(group, |t| t.group_id);
        let group_index = groups
            .iter()
            .position(|c| c.value == want_group)
            .map(IndexPath::new);
        let server = cx.new(|cx| SelectState::new(servers, server_index, window, cx));
        let group = cx.new(|cx| SelectState::new(groups, group_index, window, cx));

        let (kind, host, port, listen, name, icon, color, when, reconnect) = match &editing {
            Some(t) => {
                let (port, listen) = match t.kind {
                    TunnelKind::Remote => (t.dest_port, t.bind_port),
                    _ => (t.dest_port, t.bind_port),
                };
                (
                    t.kind,
                    t.dest_host.clone(),
                    port.to_string(),
                    listen.to_string(),
                    t.name.clone(),
                    t.icon,
                    t.color,
                    match t.turn_on {
                        TurnOn::Manually => When::Manually,
                        TurnOn::WithMac => When::WithMac,
                        TurnOn::ByWifi(_) => When::ByWifi,
                    },
                    t.reconnect,
                )
            }
            None => (
                TunnelKind::Local,
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                Tunnel::DEFAULT_ICON,
                Tunnel::DEFAULT_COLOR,
                When::Manually,
                state.read(cx).settings().new_tunnels_reconnect,
            ),
        };
        let input = |v: String, window: &mut Window, cx: &mut Context<Self>| {
            cx.new(|cx| InputState::new(window, cx).default_value(v))
        };
        let host = input(host, window, cx);
        let port = input(port, window, cx);
        let listen = input(listen, window, cx);
        let address = editing
            .as_ref()
            .filter(|t| t.kind != TunnelKind::Remote)
            .map_or(LOCALHOST.to_string(), |t| shown(&t.bind_addr));
        let address = input(address, window, cx);
        let name = input(name.clone(), window, cx);

        let networks = cx.new(|cx| {
            let rule = editing.as_ref().and_then(|t| match &t.turn_on {
                TurnOn::ByWifi(rule) => Some(rule),
                _ => None,
            });
            Networks::new(state.clone(), rule, cx)
        });
        let subscriptions = vec![
            // Whether the form can be saved depends on them.
            cx.observe(&networks, |_, _, cx| cx.notify()),
            // A server added with "New Server…" joins the list, chosen.
            cx.observe_in(&state, window, |this, state, window, cx| {
                let choices = server_choices(&state, cx);
                if choices.len() == this.servers_seen {
                    return;
                }
                this.servers_seen = choices.len();
                let newest = choices.iter().map(|c| c.value).max();
                this.server.update(cx, |sel, cx| {
                    sel.set_items(choices, window, cx);
                    if let Some(id) = newest {
                        sel.set_selected_value(&id, window, cx);
                    }
                });
            }),
            cx.subscribe(&listen, |this, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.check_listen(cx);
                }
            }),
            cx.subscribe(&address, |this, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.check_listen(cx);
                }
            }),
        ];
        let servers_seen = state.read(cx).data.servers.len();
        let mut form = Self {
            servers_seen,
            state,
            auto_name: if editing.is_some() {
                String::new()
            } else {
                name.read(cx).value().to_string()
            },
            editing,
            kind,
            preset: None,
            icon,
            color,
            picking: false,
            server,
            group,
            host,
            port,
            listen,
            name,
            when,
            networks,
            reconnect,
            address,
            listen_state: None,
            error: None,
            _subscriptions: subscriptions,
        };
        if form.editing.is_none() {
            form.pick_preset(0, window, cx);
        } else {
            form.check_listen(cx);
        }
        form
    }

    fn set(
        &self,
        input: &Entity<InputState>,
        value: impl Into<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let value = value.into();
        input.update(cx, |i, cx| i.set_value(value, window, cx));
    }

    /// Fills the name in, unless the user typed one: `postgres`, or
    /// `postgres 2` when that is taken.
    fn suggest_name(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let name = &self.state.read(cx).data.free_tunnel_name(name);
        let current = self.name.read(cx).value();
        if current.is_empty() || current == self.auto_name.as_str() {
            self.auto_name = name.to_string();
            self.set(&self.name.clone(), name, window, cx);
        }
    }

    fn pick_kind(&mut self, kind: TunnelKind, window: &mut Window, cx: &mut Context<Self>) {
        if self.kind == kind {
            return;
        }
        self.kind = kind;
        if self.editing.is_none() {
            match kind {
                TunnelKind::Local => self.pick_preset(0, window, cx),
                TunnelKind::Remote => {
                    self.preset = None;
                    self.set(&self.listen.clone(), "9000", window, cx);
                    self.set(&self.port.clone(), "3000", window, cx);
                    self.set(&self.host.clone(), LOOPBACK, window, cx);
                    (self.icon, self.color) = (Icon::Plug, Color::Orange);
                    self.suggest_name("webhook", window, cx);
                }
                TunnelKind::Socks => {
                    self.preset = None;
                    let port = self.free_or_next(1080, cx);
                    self.set(&self.listen.clone(), port.to_string(), window, cx);
                    (self.icon, self.color) = (Icon::Globe, Color::Teal);
                    self.suggest_name("proxy", window, cx);
                }
            }
        }
        self.check_listen(cx);
        cx.notify();
    }

    /// A service preset, or `None` for "Other…" (everything blank).
    fn pick_preset(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.preset = Some(index);
        match PRESETS.get(index) {
            Some(p) => {
                self.set(&self.host.clone(), "localhost", window, cx);
                let port = self.free_or_next(p.port, cx).to_string();
                self.set(&self.port.clone(), p.port.to_string(), window, cx);
                self.set(&self.listen.clone(), port, window, cx);
                (self.icon, self.color) = (p.icon, p.color);
                self.suggest_name(p.name, window, cx);
            }
            None => {
                self.set(&self.host.clone(), "localhost", window, cx);
                self.set(&self.port.clone(), "", window, cx);
                self.set(&self.listen.clone(), "", window, cx);
                (self.icon, self.color) = (Icon::Plug, Color::Graphite);
                self.suggest_name("service", window, cx);
            }
        }
        self.check_listen(cx);
        cx.notify();
    }

    /// Fills in where the tunnel goes.
    fn go_to(
        &mut self,
        host: &str,
        port: u16,
        name: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let preset = PRESETS.iter().position(|p| p.port == port);
        self.pick_preset(preset.unwrap_or(PRESETS.len()), window, cx);
        self.set(&self.host.clone(), host, window, cx);
        if preset.is_none() {
            // macOS keeps the ports below 1024 to itself: 80 becomes 8080.
            let near = if port < 1024 { port + 8000 } else { port };
            let near = self.free_or_next(near, cx).to_string();
            self.set(&self.port.clone(), port.to_string(), window, cx);
            self.set(&self.listen.clone(), near, window, cx);
        }
        if let Some(name) = name {
            self.suggest_name(name, window, cx);
        }
        self.check_listen(cx);
    }

    /// `port` if it is free at the chosen address, else the next free one.
    fn free_or_next(&self, port: u16, cx: &App) -> u16 {
        let addr = self.bind_addr(cx).unwrap_or_else(|| LOOPBACK.to_string());
        match ports::check(&addr, port) {
            PortState::Busy if self.suggests(cx) => ports::next_free(&addr, port).unwrap_or(port),
            _ => port,
        }
    }

    /// Whether the user wants a free port offered for a busy one.
    fn suggests(&self, cx: &App) -> bool {
        self.state.read(cx).settings().suggest_port
    }

    /// The address on this Mac, as typed; one saved before stays allowed.
    fn bind_addr(&self, cx: &App) -> Option<String> {
        let typed = self.address.read(cx).value();
        let saved = self
            .editing
            .as_ref()
            .filter(|t| shown(&t.bind_addr) == typed.trim())
            .map(|t| t.bind_addr.clone());
        saved.or_else(|| loopback::parse(&typed).map(|a| a.to_string()))
    }

    fn check_listen(&mut self, cx: &mut Context<Self>) {
        let place = self
            .bind_addr(cx)
            .zip(parse_port(&self.listen.read(cx).value()));
        self.listen_state =
            place
                .filter(|_| self.kind != TunnelKind::Remote)
                .map(|(addr, port)| {
                    // Its own place, while it runs, is not "in use by another app".
                    if self.is_own_place(&addr, port) {
                        PortState::Free
                    } else {
                        ports::check(&addr, port)
                    }
                });
        cx.notify();
    }

    fn is_own_place(&self, addr: &str, port: u16) -> bool {
        self.editing.as_ref().is_some_and(|t| {
            t.bind_port == port
                && t.bind_addr == addr
                && loopback::parse(addr).is_none_or(loopback::is_set_up)
        })
    }

    /// The tunnel as typed; `None` while something is missing or wrong.
    fn draft(&self, cx: &App) -> Option<Tunnel> {
        let text = |i: &Entity<InputState>| i.read(cx).value().trim().to_string();
        let port = |i| parse_port(&text(i));
        let (dest_host, dest_port) = match self.kind {
            TunnelKind::Local => (text(&self.host), port(&self.port)?),
            TunnelKind::Remote => (LOOPBACK.to_string(), port(&self.port)?),
            TunnelKind::Socks => (String::new(), 0),
        };
        let bind_addr = match (&self.editing, self.kind) {
            (_, TunnelKind::Local | TunnelKind::Socks) => self.bind_addr(cx)?,
            // Where a server listens is not in the form.
            (Some(t), TunnelKind::Remote) if t.kind == TunnelKind::Remote => t.bind_addr.clone(),
            (_, TunnelKind::Remote) => LOCALHOST.to_string(),
        };
        let t = Tunnel {
            id: self.editing.as_ref().map_or(TunnelId::NEW, |t| t.id),
            server_id: self.server.read(cx).selected_value().copied()?,
            name: text(&self.name),
            kind: self.kind,
            bind_addr,
            bind_port: port(&self.listen)?,
            dest_host,
            dest_port,
            turn_on: match self.when {
                When::Manually => TurnOn::Manually,
                When::WithMac => TurnOn::WithMac,
                When::ByWifi => TurnOn::ByWifi(self.networks.read(cx).rule()),
            },
            reconnect: self.reconnect,
            group_id: self.group.read(cx).selected_value().copied().flatten(),
            icon: self.icon,
            color: self.color,
        };
        t.validate().is_ok().then_some(t)
    }

    /// Whether the form can be saved.
    fn ready(&self, cx: &App) -> bool {
        self.listen_state != Some(PortState::Busy) && self.draft(cx).is_some()
    }

    /// Saves (and turns a new tunnel on) and closes; on a failure the sheet
    /// stays, with the reason.
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(t) = self.draft(cx) else {
            return;
        };
        // A new tunnel is turned on; so is one that was on, once its new
        // address is there.
        let start = match &self.editing {
            // Its Wi-Fi rule decides.
            None if self.when == When::ByWifi => false,
            None => true,
            Some(t) => self.state.read(cx).statuses.is_on(t.id),
        };
        let turn_on = self.editing.is_none() && start;
        let address_missing = self.listen_state == Some(PortState::NoAddress);
        let result = self.state.update(cx, |s, cx| {
            let id = s.save_tunnel(&t, cx)?;
            if address_missing {
                s.set_up_address(id, start, cx);
                Ok(())
            } else if turn_on {
                s.start(id)
            } else {
                Ok(())
            }
        });
        match result {
            Ok(()) => window.close_dialog(cx),
            Err(e) => {
                self.error = Some(e.to_string());
                cx.notify();
            }
        }
    }

    /// What saving does to the tunnel while it is on.
    fn consequence(&self, cx: &App) -> Option<String> {
        let saved = self.editing.as_ref()?;
        let on = self.state.read(cx).statuses.is_on(saved.id);
        let moves = self.draft(cx).is_some_and(|d| !d.same_route(saved));
        (on && moves).then(|| {
            format!(
                "{} is on. Saving restarts it, so open connections drop for a moment.",
                saved.name
            )
        })
    }

    /// Under the label of the address and port on this Mac: whether they
    /// can be used.
    fn listen_note(&self, p: &'static Palette, cx: &Context<Self>) -> AnyElement {
        let typed = self.listen.read(cx).value();
        let line = |text: &'static str, color| sub(p, text).text_color(hex(color));
        let Some(addr) = self.bind_addr(cx) else {
            return line("Use localhost or an address like 127.1.1.9", p.bad_text)
                .into_any_element();
        };
        match self.listen_state {
            None if typed.trim().is_empty() => line("Any free port", p.muted).into_any_element(),
            None => line("The port is a number from 1 to 65535", p.bad_text).into_any_element(),
            Some(PortState::Free) => line("✓ Free", p.ok_text).into_any_element(),
            Some(PortState::NoAddress) => {
                line("New address on this Mac", p.warn_text).into_any_element()
            }
            Some(PortState::Busy) => {
                let free = parse_port(&typed)
                    .filter(|_| self.suggests(cx))
                    .and_then(|busy| ports::next_free(&addr, busy));
                h_flex()
                    .gap(px(8.))
                    .child(line("In use", p.bad_text))
                    .children(free.map(|port| {
                        link_button(
                            p,
                            "use-free",
                            format!("Use {port}"),
                            cx.listener(move |this, _, window, cx| {
                                this.set(&this.listen.clone(), port.to_string(), window, cx);
                                this.check_listen(cx);
                            }),
                        )
                        .text_size(px(12.))
                    }))
                    .into_any_element()
            }
        }
    }

    /// The line under the ports: what the tunnel will do with them.
    fn result(&self, cx: &App) -> String {
        let (listen, port) = (self.listen.read(cx).value(), self.port.read(cx).value());
        if self.listen_state == Some(PortState::Busy) {
            return format!("Another app uses port {listen}. Pick a different one.");
        }
        let place = match self.kind {
            TunnelKind::Remote => String::new(),
            _ => match (self.bind_addr(cx), parse_port(&listen)) {
                (Some(addr), Some(port)) => format::local_address(&addr, port),
                _ => return "Enter an address and a port to see where it opens.".into(),
            },
        };
        let new = if self.listen_state == Some(PortState::NoAddress) {
            " The address is new, so macOS will ask for your password to add it."
        } else {
            ""
        };
        let missing = parse_port(&listen).is_none()
            || (self.kind != TunnelKind::Socks && parse_port(&port).is_none());
        if missing {
            return "Enter a port to see the address.".into();
        }
        match self.kind {
            TunnelKind::Local => format!("You’ll open it at {place}.{new}"),
            TunnelKind::Remote => {
                format!("Port {listen} on the server reaches your app on port {port}")
            }
            TunnelKind::Socks => format!("Set your browser’s SOCKS proxy to {place}.{new}"),
        }
    }

    fn render_ports(&self, p: &'static Palette, cx: &Context<Self>) -> Vec<AnyElement> {
        let small = |i: &Entity<InputState>, w: f32| div().w(px(w)).child(Input::new(i).small());
        let listen = |label: &'static str, first| {
            let label = v_flex()
                .gap(px(2.))
                .child(label)
                .child(self.listen_note(p, cx));
            let control = h_flex()
                .gap(px(10.))
                .child(small(&self.address, 150.))
                .child(small(&self.listen, 68.));
            field(p, first, label, control)
        };
        let mut rows = match self.kind {
            TunnelKind::Local => vec![
                h_flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .px(px(12.))
                    .py(px(8.))
                    .children(self.preset_pills(p, cx))
                    .into_any_element(),
                field(
                    p,
                    false,
                    "Address and port on the server",
                    h_flex()
                        .gap(px(10.))
                        .child(small(&self.host, 150.))
                        .child(small(&self.port, 68.)),
                ),
                listen("Address and port on this Mac", false),
            ],
            TunnelKind::Remote => vec![
                field(p, true, "Port on the server", small(&self.listen, 68.)),
                field(
                    p,
                    false,
                    "Your app’s port on this Mac",
                    small(&self.port, 68.),
                ),
            ],
            TunnelKind::Socks => vec![listen("Proxy address and port on this Mac", true)],
        };
        rows.push(hint(p, self.result(cx)));
        rows
    }

    fn preset_pills(&self, p: &'static Palette, cx: &Context<Self>) -> Vec<AnyElement> {
        PRESETS
            .iter()
            .map(|pr| pr.label)
            .chain(["Other…"])
            .enumerate()
            .map(|(i, label)| {
                let (border, fill, ink) = if self.preset == Some(i) {
                    (hex(p.accent), hex(p.accent), gpui::white())
                } else {
                    (hex(p.field_border), hex(p.button), hex(p.text))
                };
                h_flex()
                    .id(ElementId::named_usize("preset", i))
                    .h(px(28.))
                    .px(px(12.))
                    .rounded(px(14.))
                    .border_1()
                    .border_color(border)
                    .bg(fill)
                    .text_color(ink)
                    .cursor_pointer()
                    .child(label)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.pick_preset(i, window, cx);
                    }))
                    .into_any_element()
            })
            .collect()
    }

    fn kind_cards(&self, p: &'static Palette, cx: &Context<Self>) -> AnyElement {
        let cards = KINDS.iter().enumerate().map(|(i, k)| {
            let kind = k.kind;
            let (border, fill, ink) = if kind == self.kind {
                (p.accent, p.kind_fill, p.accent_text)
            } else {
                (p.field_border, p.button, p.body_text)
            };
            div()
                .id(ElementId::named_usize("kind", i))
                .flex_1()
                .flex_basis(px(0.))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(6.))
                .min_h(px(76.))
                .p(px(8.))
                .rounded(px(10.))
                .border_1()
                .border_color(hex(border))
                .bg(hex(fill))
                .cursor_pointer()
                .child(glyph(k.glyph, 22., hex(ink)))
                .child(div().font_weight(gpui::FontWeight::MEDIUM).child(k.title))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.pick_kind(kind, window, cx);
                }))
        });
        h_flex()
            .gap(px(8.))
            .items_stretch()
            .children(cards)
            .into_any_element()
    }
}

impl Render for TunnelForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let entity = cx.entity();
        let new = self.editing.is_none();
        let kind = KINDS
            .iter()
            .find(|k| k.kind == self.kind)
            .unwrap_or(&KINDS[0]);
        // A new tunnel is made step by step; an existing one just has parts.
        let step = |n: u8, asked: &str, named: &str| {
            section_title(
                p,
                if new {
                    format!("{n} · {asked}")
                } else {
                    named.to_string()
                },
            )
        };
        let when = {
            let entity = entity.clone();
            segmented(
                p,
                "when",
                &["Manually", "With the Mac", "By Wi-Fi"],
                self.when as usize,
                move |i, window, cx| {
                    entity.update(cx, |f, cx| {
                        f.when = When::ALL[i];
                        // The one moment it is clear what it is for.
                        let location = f.state.read(cx).location();
                        if f.when == When::ByWifi && location == Permission::NotAsked {
                            window.dispatch_action(Box::new(AllowLocation), cx);
                        }
                        cx.notify();
                    });
                },
            )
        };

        let mut body: Vec<AnyElement> = Vec::new();
        body.extend(self.consequence(cx).map(|text| notice(p, text)));
        body.push(step(1, "Which server?", "Server"));
        body.push(
            card(p)
                .child(
                    h_flex()
                        .gap(px(10.))
                        .px(px(12.))
                        .py(px(7.))
                        .child(
                            div().flex_1().child(
                                Select::new(&self.server)
                                    .small()
                                    .placeholder("Add a server first"),
                            ),
                        )
                        .child(link_button(
                            p,
                            "new-server",
                            "New Server…",
                            cx.listener(|this, _, window, cx| {
                                super::server_form(this.state.clone(), None, window, cx);
                            }),
                        )),
                )
                .into_any_element(),
        );
        body.push(step(2, "What should it do?", "What it does"));
        body.push(self.kind_cards(p, cx));
        body.push(sub(p, kind.hint).px(px(12.)).pt(px(8.)).into_any_element());
        body.push(step(3, kind.step, kind.step));
        body.push(
            card(p)
                .children(self.render_ports(p, cx))
                .into_any_element(),
        );
        body.push(step(4, "Name and group", "Name and group"));
        body.push(
            card(p)
                .child(field(
                    p,
                    true,
                    "Name",
                    div().w(px(224.)).child(Input::new(&self.name).small()),
                ))
                .child(field(
                    p,
                    false,
                    "Group",
                    div().w(px(224.)).child(Select::new(&self.group).small()),
                ))
                .into_any_element(),
        );
        body.push(step(5, "When should it be on?", "When it’s on"));
        body.push(
            card(p)
                .child(field(p, true, "Turn on", div().w(px(300.)).child(when)))
                .when(self.when == When::ByWifi, |d| {
                    d.child(self.networks.clone())
                })
                .child(field(
                    p,
                    false,
                    label2(p, "Reconnect by itself", "After sleep or a lost connection"),
                    toggle(
                        p,
                        "reconnect",
                        self.reconnect,
                        cx.listener(|this, _, _, cx| {
                            this.reconnect = !this.reconnect;
                            cx.notify();
                        }),
                    ),
                ))
                .into_any_element(),
        );
        body.extend(error_line(p, self.error.as_deref()));

        let mut left = Vec::new();
        if let Some(t) = &self.editing {
            let id = t.id;
            left.push(
                danger_button(
                    p,
                    "remove",
                    "Remove Tunnel…",
                    cx.listener(move |this, _, window, cx| {
                        super::confirm_remove_tunnel(this.state.clone(), id, true, window, cx);
                    }),
                )
                .into_any_element(),
            );
        }
        let foot = footer(left)
            .child(button(p, "cancel", "Cancel", |_, window, cx| {
                window.close_dialog(cx);
            }))
            .child(submit_button(
                p,
                "save",
                match self.when {
                    _ if !new => "Save",
                    When::ByWifi => "Add Tunnel",
                    _ => "Add and Turn On",
                },
                self.ready(cx),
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
                if new { "Add Tunnel" } else { "Edit Tunnel" },
                "Click the icon to change it",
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

/// A saved address as the form shows it.
fn shown(bind_addr: &str) -> String {
    match bind_addr {
        LOOPBACK => LOCALHOST.to_string(),
        other => other.to_string(),
    }
}
