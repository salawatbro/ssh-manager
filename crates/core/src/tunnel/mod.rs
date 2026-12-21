//! The tunnel manager: runs saved tunnels (`-L`, `-R`, `-D`) over their own
//! SSH connection, reports their state, counts their traffic, and brings a
//! dropped tunnel back when it is set to reconnect.
//!
//! - [`Manager`] (this file) is the API the UI drives from its own thread;
//!   its methods never wait on the network.
//! - `status`: what the UI sees ([`State`], [`Status`], [`Event`]) and the
//!   generation-guarded board that records it.
//! - `supervise`: one tunnel's life and its reconnect backoff.
//! - `run`: one attempt: bind, connect, serve until the connection dies.
//! - `serve` / `pipe`: one connection of a tunnel, and the counting copy.
//!
//! Each running tunnel is one tokio task that owns its listener, its SSH
//! connection and (in a `JoinSet`) every connection it serves, `-R` ones
//! included. Stopping aborts that task, which drops all of them: a stopped
//! tunnel leaves nothing behind. Each tunnel has a lease (an async mutex) that
//! a run holds for its whole life and releases only once its listener is
//! dropped: a restart binds only after every older run is gone, however many
//! restarts were stacked up in between.

mod pipe;
mod run;
mod serve;
mod status;
mod supervise;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Result, anyhow};
use futures::channel::mpsc;
use tokio::task::JoinHandle;

pub use status::{Event, State, Status};

use crate::credentials::Credentials;
use crate::db::Db;
use crate::model::{Server, TunnelId};
use crate::platform;
use crate::ssh::{self, ConnectError, HostKeyInfo};
use status::Shared;

/// How long quitting waits for the runtime's blocking work (a Keychain read
/// stuck behind an unlock prompt must not hang quit).
const SHUTDOWN_GRACE: Duration = Duration::from_secs(1);

/// Reads a server's secrets and key; the Keychain in the app, fixed values
/// in tests. Called off the async workers: it may block.
pub type CredLoader = Arc<dyn Fn(&Server) -> Result<Credentials, ConnectError> + Send + Sync>;

/// What the manager needs from the machine.
#[derive(Clone)]
pub struct Env {
    pub known_hosts: PathBuf,
    pub credentials: CredLoader,
}

impl Env {
    pub fn system() -> Result<Self> {
        Ok(Self {
            known_hosts: ssh::known_hosts_path()?,
            credentials: Arc::new(Credentials::load),
        })
    }
}

/// One tunnel's port lease; see the module doc.
type Lease = Arc<tokio::sync::Mutex<()>>;

struct Run {
    task: JoinHandle<()>,
    bytes: Arc<AtomicU64>,
}

pub struct Manager {
    // An Option only so Drop can take it and shut it down with a deadline.
    rt: Option<tokio::runtime::Runtime>,
    shared: Arc<Shared>,
    runs: Mutex<HashMap<TunnelId, Run>>,
    leases: Mutex<HashMap<TunnelId, Lease>>,
    generations: AtomicU64,
}

impl Manager {
    /// A manager and the receiving end of its events. Also raises the
    /// process's open-file limit.
    pub fn new(db: Db, env: Env) -> Result<(Self, mpsc::UnboundedReceiver<Event>)> {
        platform::raise_open_file_limit();
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("zish-tunnels")
            .enable_all()
            .build()?;
        let (tx, rx) = mpsc::unbounded();
        let manager = Self {
            rt: Some(rt),
            shared: Arc::new(Shared::new(db, env, tx)),
            runs: Mutex::new(HashMap::new()),
            leases: Mutex::new(HashMap::new()),
            generations: AtomicU64::new(0),
        };
        Ok((manager, rx))
    }

    fn rt(&self) -> &tokio::runtime::Runtime {
        self.rt.as_ref().expect("the runtime lives until drop")
    }

    /// Runs `f` with the database (for the UI's reads and edits).
    pub fn db<R>(&self, f: impl FnOnce(&Db) -> R) -> R {
        f(&self.shared.db.lock().unwrap())
    }

    /// Starts every tunnel marked auto-start, if the setting allows it.
    pub fn auto_start(&self) -> Result<()> {
        let (settings, tunnels) =
            self.db(|db| Ok::<_, anyhow::Error>((db.tunnel_settings()?, db.tunnels()?)))?;
        if !settings.auto_start {
            return Ok(());
        }
        for f in tunnels.into_iter().filter(|f| f.auto_start) {
            self.start(f.id)?;
        }
        Ok(())
    }

    /// Starts a tunnel. Starting a running one restarts it with its saved
    /// definition, once the old run has let go of its port.
    pub fn start(&self, id: TunnelId) -> Result<()> {
        self.db(|db| db.tunnel(id))?
            .ok_or_else(|| anyhow!("This tunnel no longer exists."))?;
        let mut runs = self.runs.lock().unwrap();
        if let Some(old) = runs.remove(&id) {
            old.task.abort();
        }
        let lease = self.leases.lock().unwrap().entry(id).or_default().clone();
        let generation = self.shared.next_generation(id, &self.generations);
        // Announce the new run at once: until it does, the status would still
        // be the old run's "Running" while its port is being handed over.
        self.shared
            .report(id, generation, State::Starting, "", false, 0);
        let bytes = Arc::new(AtomicU64::new(0));
        let task = self.rt().spawn(supervise::supervise(
            self.shared.clone(),
            id,
            generation,
            bytes.clone(),
            lease,
        ));
        runs.insert(id, Run { task, bytes });
        Ok(())
    }

    pub fn stop(&self, id: TunnelId) {
        let run = self.runs.lock().unwrap().remove(&id);
        let generation = self.shared.next_generation(id, &self.generations);
        let bytes = run.map_or(0, |r| {
            r.task.abort();
            r.bytes.load(Ordering::Relaxed)
        });
        self.shared
            .report(id, generation, State::Stopped, "", false, bytes);
    }

    pub fn stop_all(&self) {
        let ids: Vec<TunnelId> = self.runs.lock().unwrap().keys().copied().collect();
        for id in ids {
            self.stop(id);
        }
    }

    /// Records an approved host key and starts the tunnel again.
    pub fn trust_and_start(&self, id: TunnelId, info: &HostKeyInfo) -> Result<()> {
        ssh::trust_host_key(info, &self.shared.env.known_hosts)?;
        self.start(id)
    }

    /// The last known status of every tunnel that has one, with live traffic.
    pub fn statuses(&self) -> Vec<Status> {
        let runs = self.runs.lock().unwrap();
        let mut out: Vec<Status> = self
            .shared
            .board
            .lock()
            .unwrap()
            .status
            .values()
            .cloned()
            .collect();
        for st in &mut out {
            if let Some(r) = runs.get(&st.tunnel_id) {
                st.bytes = r.bytes.load(Ordering::Relaxed);
            }
        }
        out
    }

    pub fn is_running(&self, id: TunnelId) -> bool {
        self.runs
            .lock()
            .unwrap()
            .get(&id)
            .is_some_and(|r| !r.task.is_finished())
    }
}

impl Drop for Manager {
    fn drop(&mut self) {
        for (_, r) in self.runs.lock().unwrap().drain() {
            r.task.abort();
        }
        if let Some(rt) = self.rt.take() {
            rt.shutdown_timeout(SHUTDOWN_GRACE);
        }
    }
}
