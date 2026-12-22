//! The domain: servers and the tunnels that run over them, and the rules a
//! valid one follows. No I/O here; [`crate::db`] stores them.

use std::fmt;
use std::str::FromStr;
use std::time::Duration;

use anyhow::{Result, bail};

/// Declares a database id: its own type, so a tunnel's id cannot be passed
/// where a server's is expected.
macro_rules! id_type {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(pub i64);

        impl $name {
            /// Not saved yet: `create_*` ignores it and the database assigns
            /// the real id (which starts at 1, so 0 is never one).
            pub const NEW: $name = $name(0);

            pub fn is_new(self) -> bool {
                self == Self::NEW
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.fmt(f)
            }
        }

        impl FromStr for $name {
            type Err = std::num::ParseIntError;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                s.parse().map($name)
            }
        }
    };
}

id_type!(
    /// A server's id.
    ServerId
);
id_type!(
    /// A tunnel's id.
    TunnelId
);
id_type!(
    /// A group's id.
    GroupId
);
id_type!(
    /// A set's id.
    SetId
);

/// Declares a closed set of named values with a stored form (`as_str`,
/// `parse`) and a label for people.
macro_rules! named_enum {
    ($(#[$doc:meta])* $name:ident { $($(#[$vdoc:meta])* $variant:ident => $stored:literal, $label:literal;)+ }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum $name {
            $($(#[$vdoc])* $variant,)+
        }

        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$variant,)+];

            /// The stored form.
            pub fn as_str(self) -> &'static str {
                match self {
                    $($name::$variant => $stored,)+
                }
            }

            pub fn parse(s: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|v| v.as_str() == s)
            }

            pub fn label(self) -> &'static str {
                match self {
                    $($name::$variant => $label,)+
                }
            }
        }
    };
}

named_enum!(
    /// The picture on a tunnel's or a server's tile.
    Icon {
        Database => "database", "Database";
        Layers => "layers", "Layers";
        Globe => "globe", "Globe";
        Monitor => "monitor", "Web panel";
        Container => "container", "Container";
        Plug => "plug", "Plug";
        Server => "server", "Server";
        Lock => "lock", "Lock";
        Terminal => "terminal", "Terminal";
        Mail => "mail", "Mail";
        Chart => "chart", "Chart";
        Cloud => "cloud", "Cloud";
        Home => "home", "Home";
        Key => "key", "Key";
        Shield => "shield", "Shield";
    }
);

named_enum!(
    /// The colour of a tunnel's or a server's tile. The UI owns the shades.
    Color {
        Blue => "blue", "Blue";
        Indigo => "indigo", "Indigo";
        Purple => "purple", "Purple";
        Pink => "pink", "Pink";
        Red => "red", "Red";
        Orange => "orange", "Orange";
        Yellow => "yellow", "Yellow";
        Green => "green", "Green";
        Teal => "teal", "Teal";
        Sky => "sky", "Sky";
        Graphite => "graphite", "Graphite";
    }
);

/// A named group of tunnels ("Work", "Personal"). A tunnel is in one group
/// or in none.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub id: GroupId,
    pub name: String,
}

impl Group {
    pub fn validate(&self) -> Result<()> {
        if self.name.trim().is_empty() {
            bail!("The group needs a name.");
        }
        Ok(())
    }
}

/// Tunnels turned on and off together ("Prod debug"). A tunnel can be in any
/// number of sets.
#[derive(Clone, Debug, PartialEq)]
pub struct TunnelSet {
    pub id: SetId,
    pub name: String,
    /// The keys that turn it on or off from anywhere (`alt-cmd-1`); empty for
    /// none.
    pub shortcut: String,
    /// Shown in the menu-bar panel.
    pub in_menu_bar: bool,
    /// Turning it on turns every other tunnel off.
    pub turns_others_off: bool,
    pub tunnels: Vec<TunnelId>,
}

impl TunnelSet {
    pub fn validate(&self) -> Result<()> {
        if self.name.trim().is_empty() {
            bail!("The set needs a name.");
        }
        Ok(())
    }
}

/// How a server authenticates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthType {
    /// A password from the Keychain.
    Password,
    /// A private key file (its passphrase, if any, from the Keychain).
    Key,
    /// Whatever keys the running ssh-agent (`SSH_AUTH_SOCK`) offers.
    Agent,
}

impl AuthType {
    pub const ALL: [AuthType; 3] = [AuthType::Password, AuthType::Key, AuthType::Agent];

    /// The stored form.
    pub fn as_str(self) -> &'static str {
        match self {
            AuthType::Password => "password",
            AuthType::Key => "key",
            AuthType::Agent => "agent",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|a| a.as_str() == s)
    }

    pub fn label(self) -> &'static str {
        match self {
            AuthType::Password => "Password",
            AuthType::Key => "Key file",
            AuthType::Agent => "ssh-agent",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Server {
    pub id: ServerId,
    pub name: String,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub auth_type: AuthType,
    /// The key file for [`AuthType::Key`]; empty otherwise.
    pub key_path: String,
    /// The server this one is reached through, if any.
    pub jump_id: Option<ServerId>,
    pub icon: Icon,
    pub color: Color,
}

impl Server {
    pub const DEFAULT_ICON: Icon = Icon::Server;
    pub const DEFAULT_COLOR: Color = Color::Indigo;

    pub fn display_name(&self) -> &str {
        if self.name.is_empty() {
            &self.host
        } else {
            &self.name
        }
    }

    /// Whether both are reached and logged in to the same way: running
    /// tunnels have to reconnect only when this changes.
    pub fn same_login(&self, o: &Server) -> bool {
        (&self.host, self.port, &self.user) == (&o.host, o.port, &o.user)
            && (self.auth_type, &self.key_path, self.jump_id)
                == (o.auth_type, &o.key_path, o.jump_id)
    }

    pub fn validate(&self) -> Result<()> {
        if self.name.trim().is_empty() {
            bail!("The server needs a name.");
        }
        if self.host.trim().is_empty() {
            bail!("The host is required.");
        }
        if self.user.trim().is_empty() {
            bail!("The user is required.");
        }
        if self.port == 0 {
            bail!("The port must be between 1 and 65535.");
        }
        if self.auth_type == AuthType::Key && self.key_path.trim().is_empty() {
            bail!("Choose a key file.");
        }
        if !self.id.is_new() && self.jump_id == Some(self.id) {
            bail!("A server cannot be its own jump host.");
        }
        Ok(())
    }
}

/// Which way a tunnel carries connections.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TunnelKind {
    /// `-L`: a local port forwarded to a destination seen from the server.
    Local,
    /// `-R`: a port on the server forwarded to a destination seen from here.
    Remote,
    /// `-D`: a local SOCKS5 proxy; each connection picks its own destination.
    Socks,
}

impl TunnelKind {
    pub const ALL: [TunnelKind; 3] = [TunnelKind::Local, TunnelKind::Remote, TunnelKind::Socks];

    /// The stored form.
    pub fn as_str(self) -> &'static str {
        match self {
            TunnelKind::Local => "local",
            TunnelKind::Remote => "remote",
            TunnelKind::Socks => "socks",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.as_str() == s)
    }

    pub fn label(self) -> &'static str {
        match self {
            TunnelKind::Local => "Local",
            TunnelKind::Remote => "Remote",
            TunnelKind::Socks => "SOCKS",
        }
    }
}

/// When a tunnel turns on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum TurnOn {
    /// Only when the user turns it on.
    #[default]
    Manually,
    /// When the app starts.
    WithMac,
    /// By the Wi-Fi network the Mac is on.
    ByWifi(WifiRule),
}

/// On which networks a tunnel is on. It decides when the network changes;
/// what the user does in between stays.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WifiRule {
    /// On everywhere but on these, instead of only on these.
    pub except: bool,
    /// The networks' names, in alphabetical order.
    pub networks: Vec<String>,
}

impl WifiRule {
    /// Whether the tunnel should be on while the Mac is on this network
    /// (`None`: on no Wi-Fi).
    pub fn wants(&self, network: Option<&str>) -> bool {
        let listed = network.is_some_and(|n| self.networks.iter().any(|l| l == n));
        listed != self.except
    }
}

/// A saved tunnel. A SOCKS tunnel has no fixed destination: its `dest_host`
/// is empty and its `dest_port` is 0.
#[derive(Clone, Debug, PartialEq)]
pub struct Tunnel {
    pub id: TunnelId,
    pub server_id: ServerId,
    pub name: String,
    pub kind: TunnelKind,
    pub bind_addr: String,
    pub bind_port: u16,
    pub dest_host: String,
    pub dest_port: u16,
    pub turn_on: TurnOn,
    /// Come back after the connection drops on its own.
    pub reconnect: bool,
    pub group_id: Option<GroupId>,
    pub icon: Icon,
    pub color: Color,
}

impl Tunnel {
    pub const DEFAULT_ICON: Icon = Icon::Plug;
    pub const DEFAULT_COLOR: Color = Color::Blue;

    /// Whether two definitions carry the same traffic: a running tunnel has
    /// to restart only when this changes, not for a name or a switch.
    pub fn same_route(&self, o: &Tunnel) -> bool {
        self.server_id == o.server_id
            && self.kind == o.kind
            && (&self.bind_addr, self.bind_port) == (&o.bind_addr, o.bind_port)
            && (&self.dest_host, self.dest_port) == (&o.dest_host, o.dest_port)
    }

    /// A one-line description of where the tunnel goes.
    pub fn route(&self) -> String {
        match self.kind {
            TunnelKind::Local => format!(
                "{}:{} → {}:{}",
                self.bind_addr, self.bind_port, self.dest_host, self.dest_port
            ),
            TunnelKind::Remote => format!(
                "server {}:{} → {}:{}",
                self.bind_addr, self.bind_port, self.dest_host, self.dest_port
            ),
            TunnelKind::Socks => format!("SOCKS5 on {}:{}", self.bind_addr, self.bind_port),
        }
    }

    pub fn validate(&self) -> Result<()> {
        if self.name.trim().is_empty() {
            bail!("The tunnel needs a name.");
        }
        if self.server_id.is_new() {
            bail!("Choose a server.");
        }
        if self.bind_addr.trim().is_empty() {
            bail!("The bind address is required.");
        }
        if self.bind_port == 0 {
            bail!("The bind port must be between 1 and 65535.");
        }
        if let TurnOn::ByWifi(rule) = &self.turn_on
            && rule.networks.is_empty()
        {
            bail!("Choose at least one network.");
        }
        if self.kind == TunnelKind::Socks {
            if !self.dest_host.is_empty() || self.dest_port != 0 {
                bail!("A SOCKS tunnel has no destination.");
            }
            return Ok(());
        }
        if self.dest_host.trim().is_empty() {
            bail!("The destination host is required.");
        }
        if self.dest_port == 0 {
            bail!("The destination port must be between 1 and 65535.");
        }
        Ok(())
    }
}

named_enum!(
    /// What happened to a tunnel. The labels are complete where an event
    /// needs no detail; the UI words the others.
    EventKind {
        Connected => "connected", "Connected";
        Reconnected => "reconnected", "Reconnected";
        ReconnectedAfterSleep => "reconnected_after_sleep", "Reconnected after sleep";
        ConnectionLost => "connection_lost", "Connection lost";
        LostInSleep => "lost_in_sleep", "Connection lost: Mac went to sleep";
        Unreachable => "unreachable", "The server could not be reached";
        /// Detail: the port.
        PortBusy => "port_busy", "Didn’t start: its port is used by another app";
        /// Detail: the address.
        NoAddress => "no_address", "Didn’t start: its address is not set up on this Mac";
        SignIn => "sign_in", "Didn’t start: the server refused the sign-in";
        HostKey => "host_key", "Didn’t start: the server’s key needed your decision";
        /// Detail: a sentence.
        Setup => "setup", "Didn’t start";
        /// Detail: the network joined.
        OnJoined => "on_joined", "Turned on by its Wi-Fi rule";
        /// Detail: the network left; empty when that is not known.
        OnLeft => "on_left", "Turned on by its Wi-Fi rule";
        /// Detail: the network joined.
        OffJoined => "off_joined", "Turned off by its Wi-Fi rule";
        /// Detail: the network left; empty when that is not known.
        OffLeft => "off_left", "Turned off by its Wi-Fi rule";
        TurnedOff => "turned_off", "Turned off by you";
        /// Detail: the set's name.
        TurnedOffBySet => "turned_off_by_set", "Turned off by a set";
        OffLocked => "off_locked", "Turned off: Zish was locked";
        Quit => "quit", "Turned off: Zish quit";
    }
);

/// One line of a tunnel's history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TunnelEvent {
    /// Unix seconds.
    pub at: i64,
    pub kind: EventKind,
    /// What the kind needs to be told; empty for most.
    pub detail: String,
}

named_enum!(
    /// Whether the app is light or dark.
    Appearance {
        Auto => "auto", "Auto";
        Light => "light", "Light";
        Dark => "dark", "Dark";
    }
);

impl Default for Appearance {
    /// Whatever macOS is.
    fn default() -> Self {
        Self::Auto
    }
}

/// What the user set for the whole app.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub appearance: Appearance,
    /// Keep the Dock icon while no window is open.
    pub show_in_dock: bool,
    /// The keys that open the menu-bar panel from anywhere (`alt-cmd-t`);
    /// empty for none.
    pub panel_shortcut: String,
    /// What a new tunnel's "Reconnect by itself" starts as.
    pub new_tunnels_reconnect: bool,
    /// Look for a free port when a tunnel's own is busy.
    pub suggest_port: bool,
    /// The longest pause between two tries to reconnect.
    pub longest_wait: Duration,
    /// Send a macOS notification when a tunnel stops working.
    pub notify_stopped: bool,
    /// And when it works again.
    pub notify_back: bool,
    /// And when a Wi-Fi rule turns one on or off.
    pub notify_wifi: bool,
    pub notify_sound: bool,
    /// How many days of the tunnels' history to keep; 0 keeps all of it.
    pub keep_history: u32,
    /// Ask for Touch ID or the Mac's password before showing anything.
    pub lock: bool,
    /// Minutes nobody touched the Mac before the lock closes; 0 for never.
    pub lock_after: u32,
    pub lock_on_sleep: bool,
    /// Whether tunnels stay on behind a closed lock.
    pub lock_keeps_tunnels: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            appearance: Appearance::Auto,
            show_in_dock: false,
            panel_shortcut: "alt-cmd-t".into(),
            new_tunnels_reconnect: true,
            suggest_port: true,
            longest_wait: Duration::from_secs(60),
            notify_stopped: true,
            notify_back: true,
            notify_wifi: false,
            notify_sound: false,
            keep_history: 30,
            lock: false,
            lock_after: 15,
            lock_on_sleep: true,
            lock_keeps_tunnels: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tunnel(kind: TunnelKind) -> Tunnel {
        Tunnel {
            id: TunnelId(1),
            server_id: ServerId(1),
            name: "postgres".into(),
            kind,
            bind_addr: "127.0.0.1".into(),
            bind_port: 15432,
            dest_host: "localhost".into(),
            dest_port: 5432,
            turn_on: TurnOn::WithMac,
            reconnect: false,
            group_id: None,
            icon: Tunnel::DEFAULT_ICON,
            color: Tunnel::DEFAULT_COLOR,
        }
    }

    #[test]
    fn validates_tunnels() {
        assert!(tunnel(TunnelKind::Local).validate().is_ok());
        let mut t = tunnel(TunnelKind::Local);
        t.dest_host.clear();
        assert!(t.validate().is_err());
        t.kind = TunnelKind::Socks;
        t.dest_port = 0;
        assert!(t.validate().is_ok());
        t.dest_port = 80;
        assert!(t.validate().is_err(), "a SOCKS tunnel keeps no destination");
        let mut t = tunnel(TunnelKind::Local);
        t.bind_port = 0;
        assert!(t.validate().is_err());
    }

    #[test]
    fn validates_servers() {
        let mut s = Server {
            id: ServerId(1),
            name: "db".into(),
            host: "db.example".into(),
            port: 22,
            user: "deploy".into(),
            auth_type: AuthType::Key,
            key_path: String::new(),
            jump_id: None,
            icon: Server::DEFAULT_ICON,
            color: Server::DEFAULT_COLOR,
        };
        assert!(s.validate().is_err(), "key auth needs a key file");
        s.key_path = "/k".into();
        assert!(s.validate().is_ok());
        s.jump_id = Some(ServerId(1));
        assert!(s.validate().is_err(), "not its own jump host");
    }

    #[test]
    fn a_name_or_a_switch_keeps_the_route() {
        let t = tunnel(TunnelKind::Local);
        let mut o = t.clone();
        o.name = "other".into();
        o.reconnect = !t.reconnect;
        assert!(t.same_route(&o));
        o.bind_port += 1;
        assert!(!t.same_route(&o));
    }

    #[test]
    fn describes_routes() {
        assert_eq!(
            tunnel(TunnelKind::Local).route(),
            "127.0.0.1:15432 → localhost:5432"
        );
        assert_eq!(
            tunnel(TunnelKind::Socks).route(),
            "SOCKS5 on 127.0.0.1:15432"
        );
    }

    #[test]
    fn stored_forms_round_trip() {
        for k in TunnelKind::ALL {
            assert_eq!(TunnelKind::parse(k.as_str()), Some(k));
        }
        for a in AuthType::ALL {
            assert_eq!(AuthType::parse(a.as_str()), Some(a));
        }
        assert_eq!(AuthType::parse("zishkey"), None);
        for &i in Icon::ALL {
            assert_eq!(Icon::parse(i.as_str()), Some(i));
        }
        for &c in Color::ALL {
            assert_eq!(Color::parse(c.as_str()), Some(c));
        }
    }

    #[test]
    fn ids_print_and_parse() {
        assert_eq!(ServerId(42).to_string(), "42");
        assert_eq!("42".parse::<TunnelId>(), Ok(TunnelId(42)));
        assert!("abc".parse::<ServerId>().is_err());
        assert!(ServerId::NEW.is_new() && !ServerId(1).is_new());
    }

    #[test]
    fn a_wifi_rule_knows_where_it_holds() {
        let rule = |except| WifiRule {
            except,
            networks: vec!["Home".into(), "Office".into()],
        };
        let (only, except) = (rule(false), rule(true));
        assert!(only.wants(Some("Office")) && !except.wants(Some("Office")));
        assert!(!only.wants(Some("Cafe")) && except.wants(Some("Cafe")));
        assert!(!only.wants(None) && except.wants(None), "by cable, say");
        assert!(!only.wants(Some("office")), "names are exact");

        let mut t = tunnel(TunnelKind::Local);
        t.turn_on = TurnOn::ByWifi(rule(false));
        assert!(t.validate().is_ok());
        t.turn_on = TurnOn::ByWifi(WifiRule {
            except: true,
            networks: vec![],
        });
        assert!(t.validate().is_err());
    }
}
