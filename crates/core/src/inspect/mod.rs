//! A look at a server: how busy it is, which ports are open on it and what
//! runs there. Nothing is installed on the server: [`SCRIPT`] is given to its
//! `sh` over SSH every few seconds, and `parse` reads what it prints.
//!
//! What a server does not tell (it is no Linux, a command is missing, the
//! user may not see it) is `None`, never a made-up zero.

mod parse;

use std::collections::BTreeSet;
use std::time::Duration;

use russh::ChannelMsg;
use tokio::sync::mpsc;

use crate::ssh::{Conn, ConnectError};

const SCRIPT: &str = include_str!("look.sh");

/// How often a server is looked at while someone watches.
const EVERY: Duration = Duration::from_secs(5);
/// How soon the second look follows: how busy the processor is only shows
/// between two.
const FIRST: Duration = Duration::from_secs(1);
/// How long one look may take. What has arrived by then is shown.
const PATIENCE: Duration = Duration::from_secs(15);
/// The most a look may print.
const LIMIT: usize = 1024 * 1024;

/// A server at one moment.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    /// Its system, as `uname` says it.
    pub system: String,
    /// The busy part of the processor's time since the last look, 0 to 1.
    pub cpu: Option<f64>,
    pub cores: Option<u32>,
    /// The load average of the last minute.
    pub load: Option<f64>,
    pub uptime: Option<Duration>,
    pub memory: Option<Usage>,
    pub disks: Vec<Disk>,
    /// By number.
    pub ports: Option<Vec<Port>>,
    /// The failed ones first.
    pub services: Option<Vec<Service>>,
    pub containers: Option<Vec<Container>>,
    ticks: Option<CpuTicks>,
}

impl Snapshot {
    /// What the script printed; `None` when it did not run.
    pub fn read(said: &str) -> Option<Self> {
        parse::snapshot(said)
    }
}

/// How much of something is taken, in bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    pub used: u64,
    pub total: u64,
}

impl Usage {
    /// 0 to 1.
    pub fn share(self) -> f64 {
        match self.total {
            0 => 0.0,
            total => self.used as f64 / total as f64,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Disk {
    /// Where it is mounted.
    pub mount: String,
    pub usage: Usage,
}

/// A TCP port something listens on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Port {
    pub number: u16,
    /// The addresses it is open at.
    pub addresses: BTreeSet<String>,
    /// Who holds it: a container, or a program. Without root a server names
    /// only the user's own.
    pub holder: Option<String>,
}

impl Port {
    /// Whether it is open at every address of the server, and not only to the
    /// server itself. A firewall may still be in the way.
    pub fn is_public(&self) -> bool {
        self.addresses.iter().any(|a| is_any(a))
    }

    /// The host a tunnel to it goes to, seen from the server.
    pub fn host(&self) -> &str {
        let near = |a: &String| is_any(a) || a == "127.0.0.1" || a == "::1";
        match self.addresses.first() {
            Some(first) if !self.addresses.iter().any(near) => first,
            _ => "localhost",
        }
    }
}

fn is_any(address: &str) -> bool {
    matches!(address, "0.0.0.0" | "::" | "*")
}

/// A systemd service.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Service {
    pub name: String,
    pub about: String,
    pub failed: bool,
}

/// A running Docker or Podman container.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Container {
    pub name: String,
    /// In Docker's words: `Up 3 days (healthy)`.
    pub status: String,
    /// Its ports on the server.
    pub ports: Vec<u16>,
}

impl Container {
    pub fn is_in_trouble(&self) -> bool {
        self.status.contains("unhealthy") || self.status.starts_with("Restarting")
    }
}

/// The processor's time since the server started, in its own unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CpuTicks {
    busy: u64,
    total: u64,
}

impl CpuTicks {
    fn busy_since(self, old: Self) -> Option<f64> {
        let total = self.total.checked_sub(old.total).filter(|t| *t > 0)?;
        let busy = self.busy.saturating_sub(old.busy);
        Some((busy as f64 / total as f64).min(1.0))
    }
}

/// Why a server cannot be looked at.
#[derive(Debug, thiserror::Error)]
pub enum InspectError {
    #[error(transparent)]
    Connect(#[from] ConnectError),
    /// The login works, but it may not run commands (a tunnel-only account).
    #[error("This login can’t run commands on the server.")]
    NoShell,
}

pub type Look = Result<Snapshot, InspectError>;

/// Looks at a server until nobody receives any more, or it fails: the failure
/// is the last thing sent.
pub(crate) async fn watch(conn: &Conn, tx: &mpsc::Sender<Look>) {
    let mut before = None;
    loop {
        let look = look(conn).await.map(|mut now| {
            now.cpu = now
                .ticks
                .zip(before)
                .and_then(|(new, old): (CpuTicks, CpuTicks)| new.busy_since(old));
            now
        });
        let pause = if before.is_none() { FIRST } else { EVERY };
        before = look.as_ref().ok().and_then(|now| now.ticks);
        let over = look.is_err();
        if tx.send(look).await.is_err() || over {
            return;
        }
        tokio::time::sleep(pause).await;
    }
}

async fn look(conn: &Conn) -> Look {
    let mut said = Vec::new();
    // Too slow is not wrong: a stuck Docker must not hide the rest.
    let ended = tokio::time::timeout(PATIENCE, run(conn, &mut said)).await;
    if let Ok(Err(e)) = ended {
        return Err(match e {
            russh::Error::ChannelOpenFailure(_) => InspectError::NoShell,
            _ => lost(),
        });
    }
    match Snapshot::read(&String::from_utf8_lossy(&said)) {
        Some(snapshot) => Ok(snapshot),
        None if conn.is_closed() || ended.is_err() => Err(lost()),
        None => Err(InspectError::NoShell),
    }
}

fn lost() -> InspectError {
    ConnectError::Network("The connection was lost.".into()).into()
}

/// Runs the script on the server; `said` gets what it prints, as it comes.
async fn run(conn: &Conn, said: &mut Vec<u8>) -> Result<(), russh::Error> {
    let mut channel = conn.handle.channel_open_session().await?;
    // Through stdin and not as the command: the login's own shell may be one
    // that reads it differently (fish, csh).
    channel.exec(true, "sh").await?;
    channel.data_bytes(SCRIPT).await?;
    channel.eof().await?;
    while let Some(msg) = channel.wait().await {
        match msg {
            ChannelMsg::Data { data } if said.len() < LIMIT => said.extend_from_slice(&data),
            ChannelMsg::Failure | ChannelMsg::Close => break,
            _ => {}
        }
    }
    let _ = channel.close().await;
    Ok(())
}
