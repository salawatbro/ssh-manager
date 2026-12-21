//! The domain: servers and the tunnels that run over them, and the rules a
//! valid one follows. No I/O here; [`crate::db`] stores them.

use std::fmt;
use std::str::FromStr;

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
}

impl Server {
    pub fn display_name(&self) -> &str {
        if self.name.is_empty() {
            &self.host
        } else {
            &self.name
        }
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
    /// Start when the app starts.
    pub auto_start: bool,
    /// Come back after the connection drops on its own.
    pub reconnect: bool,
}

impl Tunnel {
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

/// The app-wide tunnel switches.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TunnelSettings {
    /// Start tunnels marked auto-start when the app starts.
    pub auto_start: bool,
    /// Let tunnels marked reconnect come back after a drop.
    pub reconnect: bool,
}

impl Default for TunnelSettings {
    fn default() -> Self {
        Self {
            auto_start: true,
            reconnect: true,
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
            auto_start: true,
            reconnect: false,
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
        };
        assert!(s.validate().is_err(), "key auth needs a key file");
        s.key_path = "/k".into();
        assert!(s.validate().is_ok());
        s.jump_id = Some(ServerId(1));
        assert!(s.validate().is_err(), "not its own jump host");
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
    }

    #[test]
    fn ids_print_and_parse() {
        assert_eq!(ServerId(42).to_string(), "42");
        assert_eq!("42".parse::<TunnelId>(), Ok(TunnelId(42)));
        assert!("abc".parse::<ServerId>().is_err());
        assert!(ServerId::NEW.is_new() && !ServerId(1).is_new());
    }
}
