//! How a tunnel reads: the words of its row and its detail panel.

use std::time::{Instant, SystemTime};

use zish_core::inspect::Port;
use zish_core::model::{
    Color, EventKind, Tunnel, TunnelEvent, TunnelId, TunnelKind, TunnelSet, TurnOn, WifiRule,
};
use zish_core::tunnel::{FarEnd, Problem, State, Status};

use super::format;
use super::palette::{Palette, tile};
use crate::state::{AppState, Permission, Rate};

/// The colour a text is written in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Muted,
    Good,
    Warn,
    Bad,
}

/// What can be done about a state, as a button on the tunnel's row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Remedy {
    TryNow,
    TryAgain,
    /// Asks for what is missing (a password, a decision on a key).
    Fix,
    /// Adds the tunnel's own address to this Mac.
    SetUp,
    /// Moves the tunnel to a free port.
    UsePort(u16),
    /// Lets Zish know the Wi-Fi network's name.
    AllowLocation,
}

/// How a tunnel's state reads.
#[derive(Clone, Debug, PartialEq)]
pub struct Health {
    pub tone: Tone,
    /// The short word at the right of the row; empty when `trouble` says it.
    pub label: String,
    /// Takes the place of the row's second line.
    pub trouble: Option<String>,
    pub remedy: Option<Remedy>,
}

impl Health {
    /// `free_port` is the port to offer when the tunnel's own is busy.
    pub fn of(
        t: &Tunnel,
        server: &str,
        status: Option<&Status>,
        rate: Rate,
        free_port: Option<u16>,
    ) -> Self {
        let plain = |tone, label: String| Health {
            tone,
            label,
            trouble: None,
            remedy: None,
        };
        let Some(st) = status else {
            return plain(Tone::Muted, "Off".into());
        };
        let bad = |why: String, remedy| Health {
            tone: Tone::Bad,
            label: String::new(),
            trouble: Some(why),
            remedy,
        };
        match st.state {
            State::Stopped => plain(Tone::Muted, "Off".into()),
            State::Starting => plain(Tone::Muted, "Connecting…".into()),
            State::Running if let Some(trouble) = far_end_trouble(t, st.far_end) => Health {
                tone: Tone::Warn,
                label: "On".into(),
                trouble: Some(trouble),
                remedy: None,
            },
            State::Running => {
                let speed = format::flow(rate).unwrap_or_else(|| "idle".into());
                plain(Tone::Good, format!("On · {speed}"))
            }
            State::Retrying => {
                let why = match st.problem {
                    Some(Problem::Lost) => "Connection lost".to_string(),
                    _ => format!("{server} could not be reached"),
                };
                let left = st.retry_at.map_or(0, |at| {
                    at.saturating_duration_since(Instant::now()).as_secs()
                });
                let next = match left {
                    0 => "trying again".to_string(),
                    s => format!("next try in {s} s"),
                };
                Health {
                    tone: Tone::Warn,
                    label: "Reconnecting…".into(),
                    trouble: Some(format!("{why} · {next}")),
                    remedy: Some(Remedy::TryNow),
                }
            }
            State::Error => match st.problem {
                Some(Problem::PortBusy) => bad(
                    format!("Didn’t start: port {} is used by another app", t.bind_port),
                    Some(free_port.map_or(Remedy::TryAgain, Remedy::UsePort)),
                ),
                Some(Problem::NoAddress) => bad(
                    format!("Didn’t start: {} is not set up on this Mac", t.bind_addr),
                    Some(Remedy::SetUp),
                ),
                Some(Problem::Unreachable) => bad(
                    format!("Didn’t start: {server} could not be reached"),
                    Some(Remedy::TryAgain),
                ),
                Some(Problem::Lost) => {
                    bad("The connection was lost".into(), Some(Remedy::TryAgain))
                }
                Some(Problem::SignIn) => bad(
                    "Didn’t start: the server refused the sign-in".into(),
                    Some(Remedy::Fix),
                ),
                Some(Problem::HostKey) => bad(
                    "Didn’t start: the server’s key needs your decision".into(),
                    Some(Remedy::Fix),
                ),
                Some(Problem::Setup) | None => bad(st.detail.clone(), Some(Remedy::TryAgain)),
            },
        }
    }
}

/// How a saved tunnel's state reads right now.
pub fn health(state: &AppState, t: &Tunnel) -> Health {
    if state.questions.waits_for_code(t.id) {
        return Health {
            tone: Tone::Warn,
            label: String::new(),
            trouble: Some("The server asks for a code".into()),
            remedy: Some(Remedy::Fix),
        };
    }
    if !state.statuses.is_on(t.id)
        && !state.statuses.needs_attention(t.id)
        && let Some(health) = kept_off(state, t)
    {
        return health;
    }
    Health::of(
        t,
        state.data.server_name(t.server_id),
        state.statuses.get(t.id),
        state.traffic.rate(t.id),
        state.suggested_port(t.id),
    )
}

/// What is wrong behind a tunnel that is up itself.
fn far_end_trouble(t: &Tunnel, seen: Option<FarEnd>) -> Option<String> {
    match (seen?, t.kind) {
        (FarEnd::Answers, _) => None,
        (FarEnd::Silent, TunnelKind::Remote) => Some(format!(
            "Connected, but nothing answers on this Mac’s port {}",
            t.dest_port
        )),
        (FarEnd::Silent, _) => Some(format!(
            "Connected, but nothing answers at {}:{}",
            t.dest_host, t.dest_port
        )),
        (FarEnd::Forbidden, _) => Some(format!(
            "Connected, but the server doesn’t allow {}:{}",
            t.dest_host, t.dest_port
        )),
    }
}

/// A running tunnel's far end in a few words.
pub fn far_end_words(seen: Option<FarEnd>) -> (Tone, &'static str) {
    match seen {
        None => (Tone::Muted, "Checking…"),
        Some(FarEnd::Answers) => (Tone::Good, "✓ Answers"),
        Some(FarEnd::Silent) => (Tone::Warn, "Nothing answers"),
        Some(FarEnd::Forbidden) => (Tone::Warn, "Not allowed by the server"),
    }
}

const DIDNT_START: &str = "Didn’t start: ";

/// A trouble without its "Didn’t start: ", where there is no room for it.
pub fn short_trouble(trouble: &str) -> String {
    let why = trouble.strip_prefix(DIDNT_START).unwrap_or(trouble);
    let mut letters = why.chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => String::new(),
    }
}

/// A notification's title and text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub title: String,
    pub text: String,
}

/// Tunnels stopped working, or did not come up.
pub fn stopped_notice(state: &AppState, tunnels: &[TunnelId]) -> Option<Notice> {
    let named: Vec<&Tunnel> = tunnels
        .iter()
        .filter_map(|t| state.data.tunnel(*t))
        .collect();
    match named.as_slice() {
        [] => None,
        [t] => Some(stopped_words(&t.name, &health(state, t))),
        many => Some(Notice {
            title: format!("{} tunnels stopped working", many.len()),
            text: names(many),
        }),
    }
}

fn stopped_words(name: &str, health: &Health) -> Notice {
    let trouble = health.trouble.as_deref().unwrap_or_default();
    let title = if trouble.starts_with(DIDNT_START) {
        format!("{name} didn’t start")
    } else if health.remedy == Some(Remedy::Fix) {
        format!("{name} needs you")
    } else {
        format!("{name} stopped working")
    };
    // "next try in 8 s" is soon untrue.
    let text = match trouble.split_once(" · ") {
        Some((why, _)) => format!("{}. Zish keeps trying.", short_trouble(why)),
        None => short_trouble(trouble),
    };
    Notice { title, text }
}

/// Tunnels work again.
pub fn back_notice(state: &AppState, tunnels: &[TunnelId]) -> Option<Notice> {
    let named: Vec<&Tunnel> = tunnels
        .iter()
        .filter_map(|t| state.data.tunnel(*t))
        .collect();
    match named.as_slice() {
        [] => None,
        [t] => Some(Notice {
            title: format!("{} is back", t.name),
            text: tunnel_address(t, state.data.server_name(t.server_id)),
        }),
        many => Some(Notice {
            title: format!("{} tunnels are back", many.len()),
            text: names(many),
        }),
    }
}

/// A Wi-Fi rule turned a tunnel on or off.
pub fn rule_notice(state: &AppState, tunnel: TunnelId, e: &TunnelEvent) -> Option<Notice> {
    let name = &state.data.tunnel(tunnel)?.name;
    let words = event_words(e);
    // "Turned on: joined “Office”", or without the network.
    let (what, why) = words.split_once(": ").unwrap_or((
        words.trim_end_matches(" by its Wi-Fi rule"),
        "by its Wi-Fi rule",
    ));
    Some(Notice {
        title: format!("{name} {}", what.to_lowercase()),
        text: short_trouble(why),
    })
}

fn names(tunnels: &[&Tunnel]) -> String {
    let names: Vec<&str> = tunnels.iter().map(|t| t.name.as_str()).collect();
    names.join(", ")
}

/// A line of a tunnel's history.
pub fn event_words(e: &TunnelEvent) -> String {
    let detail = &e.detail;
    match e.kind {
        EventKind::PortBusy => format!("{DIDNT_START}port {detail} is used by another app"),
        EventKind::NoAddress => format!("{DIDNT_START}{detail} is not set up on this Mac"),
        EventKind::Setup if !detail.is_empty() => format!("{DIDNT_START}{detail}"),
        EventKind::OnJoined | EventKind::OnLeft | EventKind::OffJoined | EventKind::OffLeft
            if !detail.is_empty() =>
        {
            let on = matches!(e.kind, EventKind::OnJoined | EventKind::OnLeft);
            let joined = matches!(e.kind, EventKind::OnJoined | EventKind::OffJoined);
            format!(
                "Turned {}: {} “{detail}”",
                if on { "on" } else { "off" },
                if joined { "joined" } else { "left" }
            )
        }
        EventKind::TurnedOffBySet => format!("Turned off with “{detail}”"),
        kind => kind.label().to_string(),
    }
}

/// Whether an event is about something going wrong.
pub fn is_trouble(kind: EventKind) -> bool {
    use EventKind::*;
    match kind {
        Connected
        | Reconnected
        | ReconnectedAfterSleep
        | OnJoined
        | OnLeft
        | OffJoined
        | OffLeft
        | TurnedOff
        | TurnedOffBySet
        | OffLocked
        | Quit => false,
        ConnectionLost | LostInSleep | Unreachable | PortBusy | NoAddress | SignIn | HostKey
        | Setup => true,
    }
}

/// The dot beside an event.
pub fn event_color(p: &Palette, kind: EventKind) -> u32 {
    use EventKind::*;
    match kind {
        Connected | Reconnected | ReconnectedAfterSleep | OnJoined | OnLeft => p.ok_fill,
        ConnectionLost | LostInSleep => tile(Color::Orange),
        OffJoined | OffLeft | TurnedOff | TurnedOffBySet | OffLocked | Quit => {
            tile(Color::Graphite)
        }
        Unreachable | PortBusy | NoAddress | SignIn | HostKey | Setup => p.bad_fill,
    }
}

/// How much of a set is on: "Off", "2 of 3 on", "On".
pub fn set_state(state: &AppState, set: &TunnelSet) -> String {
    match (state.on_in_set(set), set.tunnels.len()) {
        (_, 0) => "No tunnels".into(),
        (0, _) => "Off".into(),
        (on, all) if on == all => "On".into(),
        (on, all) => format!("{on} of {all} on"),
    }
}

/// The label of a tunnel its Wi-Fi rule keeps off.
pub const WAITING_FOR_WIFI: &str = "Waiting for Wi-Fi";

/// How a tunnel with a Wi-Fi rule reads while it is off, unless the user
/// turned it off.
fn kept_off(state: &AppState, t: &Tunnel) -> Option<Health> {
    let TurnOn::ByWifi(_) = t.turn_on else {
        return None;
    };
    let blind = |why: &str, remedy| Health {
        tone: Tone::Warn,
        label: String::new(),
        trouble: Some(why.into()),
        remedy,
    };
    match state.location() {
        Permission::Allowed => state.waits_for_wifi(t).then(|| Health {
            tone: Tone::Muted,
            label: WAITING_FOR_WIFI.into(),
            trouble: None,
            remedy: None,
        }),
        Permission::NotAsked | Permission::Denied => Some(blind(
            "Zish may not see which Wi-Fi this is",
            Some(Remedy::AllowLocation),
        )),
        Permission::Unavailable => Some(blind("Wi-Fi rules work in the Zish app only", None)),
    }
}

/// `“Home” or “Office”`.
fn quoted(networks: &[String]) -> String {
    let quoted: Vec<String> = networks.iter().map(|n| format!("“{n}”")).collect();
    quoted.join(" or ")
}

/// A Wi-Fi rule in a few words: `only on “Office”`.
pub fn rule_words(rule: &WifiRule) -> String {
    let how = if rule.except { "not on" } else { "only on" };
    format!("{how} {}", quoted(&rule.networks))
}

/// A Wi-Fi rule as the form explains it.
pub fn rule_sentence(rule: &WifiRule) -> String {
    let networks = quoted(&rule.networks);
    match rule.except {
        _ if rule.networks.is_empty() => "Choose at least one network.".into(),
        false => format!("On only while this Mac is on {networks}."),
        true => format!("On everywhere except {networks}."),
    }
}

/// Who holds a port: known, or guessed from its number.
pub fn port_name(port: &Port) -> String {
    let usual = match port.number {
        22 => "SSH",
        25 | 465 | 587 => "mail",
        53 => "DNS",
        80 | 443 => "a web server",
        3306 => "MySQL",
        5432 => "PostgreSQL",
        5672 => "RabbitMQ",
        6379 => "Redis",
        9200 => "Elasticsearch",
        11211 => "Memcached",
        27017 => "MongoDB",
        _ => "",
    };
    match &port.holder {
        Some(holder) => holder.clone(),
        None if usual.is_empty() => "Unknown program".into(),
        None => format!("Usually {usual}"),
    }
}

/// From where a port can be reached.
pub fn port_reach(port: &Port) -> String {
    match port.host() {
        _ if port.is_public() => "Open at every address".into(),
        "localhost" => "This server only".into(),
        host => format!("Open at {host}"),
    }
}

/// Where a tunnel is opened, without the server where there is no room.
pub fn tunnel_address(t: &Tunnel, server: &str) -> String {
    match t.kind {
        TunnelKind::Local | TunnelKind::Socks => format::local_address(&t.bind_addr, t.bind_port),
        TunnelKind::Remote => format!("{server} port {} → port {}", t.bind_port, t.dest_port),
    }
}

/// The second line of a tunnel's row: where it is opened, and through what.
pub fn tunnel_subtitle(t: &Tunnel, server: &str) -> String {
    let way = match t.kind {
        TunnelKind::Local | TunnelKind::Socks => format!(
            "{} · {server}",
            format::local_address(&t.bind_addr, t.bind_port)
        ),
        TunnelKind::Remote => format!(
            "{server} port {} → this Mac’s port {}",
            t.bind_port, t.dest_port
        ),
    };
    match &t.turn_on {
        TurnOn::ByWifi(rule) => format!("{way} · {}", rule_words(rule)),
        _ => way,
    }
}

/// "On for 2 h 14 min", while a tunnel is running.
pub fn on_for(status: Option<&Status>) -> Option<String> {
    let since = status?.since?;
    let up = SystemTime::now().duration_since(since).unwrap_or_default();
    Some(format!("On for {}", format::uptime(up)))
}

#[cfg(test)]
mod tests {
    use zish_core::model::{Icon, ServerId};

    use super::*;

    fn tunnel() -> Tunnel {
        Tunnel {
            id: TunnelId(1),
            server_id: ServerId(1),
            name: "pg".into(),
            kind: TunnelKind::Local,
            bind_addr: "127.0.0.1".into(),
            bind_port: 5432,
            dest_host: "localhost".into(),
            dest_port: 5432,
            turn_on: TurnOn::Manually,
            reconnect: true,
            group_id: None,
            icon: Icon::Database,
            color: Color::Blue,
        }
    }

    #[test]
    fn subtitles() {
        let mut t = tunnel();
        assert_eq!(tunnel_subtitle(&t, "db-01"), "localhost:5432 · db-01");
        t.kind = TunnelKind::Remote;
        t.bind_port = 9000;
        t.dest_port = 3000;
        assert_eq!(
            tunnel_subtitle(&t, "vps"),
            "vps port 9000 → this Mac’s port 3000"
        );
        let rule = |except| WifiRule {
            except,
            networks: vec!["Home".into(), "Office".into()],
        };
        t.turn_on = TurnOn::ByWifi(rule(false));
        assert!(tunnel_subtitle(&t, "vps").ends_with(" · only on “Home” or “Office”"));
        assert_eq!(
            rule_sentence(&rule(true)),
            "On everywhere except “Home” or “Office”."
        );
    }

    #[test]
    fn troubles_are_shortened() {
        assert_eq!(
            short_trouble("Didn’t start: the server refused the sign-in"),
            "The server refused the sign-in"
        );
        assert_eq!(
            short_trouble("Connection lost · trying again"),
            "Connection lost · trying again"
        );
    }

    #[test]
    fn events_read_as_sentences() {
        let words = |kind, detail: &str| {
            event_words(&TunnelEvent {
                at: 0,
                kind,
                detail: detail.into(),
            })
        };
        assert_eq!(words(EventKind::Connected, ""), "Connected");
        assert_eq!(
            words(EventKind::PortBusy, "5432"),
            "Didn’t start: port 5432 is used by another app"
        );
        assert_eq!(
            words(EventKind::OnJoined, "Office"),
            "Turned on: joined “Office”"
        );
        assert_eq!(
            words(EventKind::OffLeft, ""),
            "Turned off by its Wi-Fi rule"
        );
        assert_eq!(
            words(EventKind::TurnedOffBySet, "Prod debug"),
            "Turned off with “Prod debug”"
        );
    }

    #[test]
    fn notices_say_what_happened() {
        let words = |trouble: &str, remedy| {
            let n = stopped_words(
                "pg",
                &Health {
                    tone: Tone::Bad,
                    label: String::new(),
                    trouble: Some(trouble.into()),
                    remedy: Some(remedy),
                },
            );
            (n.title, n.text)
        };
        let is = |title: &str, text: &str| (title.to_string(), text.to_string());
        assert_eq!(
            words("Connection lost · next try in 8 s", Remedy::TryNow),
            is("pg stopped working", "Connection lost. Zish keeps trying.")
        );
        assert_eq!(
            words(
                "Didn’t start: port 5432 is used by another app",
                Remedy::TryAgain
            ),
            is("pg didn’t start", "Port 5432 is used by another app")
        );
        assert_eq!(
            words("The server asks for a code", Remedy::Fix),
            is("pg needs you", "The server asks for a code")
        );
    }

    #[test]
    fn a_tunnel_to_nowhere_says_so_while_it_is_on() {
        let read = |kind, far_end| {
            let st = Status {
                tunnel_id: TunnelId(1),
                state: State::Running,
                detail: String::new(),
                problem: None,
                retry_at: None,
                down: 0,
                up: 0,
                connections: 0,
                since: None,
                far_end,
            };
            let t = Tunnel { kind, ..tunnel() };
            let h = Health::of(&t, "db-01", Some(&st), Rate::default(), None);
            (h.tone, h.trouble)
        };
        let (tone, trouble) = read(TunnelKind::Local, Some(FarEnd::Silent));
        assert_eq!(tone, Tone::Warn);
        assert_eq!(
            trouble.unwrap(),
            "Connected, but nothing answers at localhost:5432"
        );
        let (_, trouble) = read(TunnelKind::Remote, Some(FarEnd::Silent));
        assert!(trouble.unwrap().ends_with("this Mac’s port 5432"));
        for fine in [None, Some(FarEnd::Answers)] {
            assert_eq!(read(TunnelKind::Local, fine), (Tone::Good, None));
        }
    }

    #[test]
    fn every_problem_has_a_way_out() {
        let read = |state, problem, free| {
            let st = Status {
                tunnel_id: TunnelId(1),
                state,
                detail: "Cannot load the key.".into(),
                problem: Some(problem),
                retry_at: Some(Instant::now() + std::time::Duration::from_millis(8900)),
                down: 0,
                up: 0,
                connections: 0,
                since: None,
                far_end: None,
            };
            Health::of(&tunnel(), "db-01", Some(&st), Rate::default(), free)
        };
        let busy = read(State::Error, Problem::PortBusy, Some(5433));
        assert_eq!(busy.remedy, Some(Remedy::UsePort(5433)));
        assert_eq!(
            busy.trouble.unwrap(),
            "Didn’t start: port 5432 is used by another app"
        );
        assert_eq!(
            read(State::Error, Problem::SignIn, None).remedy,
            Some(Remedy::Fix)
        );
        let setup = read(State::Error, Problem::Setup, None);
        assert_eq!(setup.trouble.as_deref(), Some("Cannot load the key."));
        let lost = read(State::Retrying, Problem::Lost, None);
        assert_eq!(
            lost.trouble.as_deref(),
            Some("Connection lost · next try in 8 s")
        );
        assert_eq!(lost.remedy, Some(Remedy::TryNow));
    }
}
