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
//! - `far_end`: whether something answers where the tunnel goes.
//! - `serve` / `pipe`: one connection of a tunnel, and the counting copy.
//!
//! Each running tunnel is one tokio task that owns its listener, its SSH
//! connection and (in a `JoinSet`) every connection it serves, `-R` ones
//! included. Stopping aborts that task, which drops all of them: a stopped
//! tunnel leaves nothing behind. Each tunnel has a lease (an async mutex) that
//! a run holds for its whole life and releases only once its listener is
//! dropped: a restart binds only after every older run is gone, however many
//! restarts were stacked up in between.

mod far_end;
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
use futures::channel::{mpsc, oneshot};
use tokio::task::JoinHandle;
use zeroize::Zeroizing;

pub use far_end::FarEnd;
pub use status::{CodeRequest, Event, Problem, State, Status};

use crate::credentials::Credentials;
use crate::db::Db;
use crate::inspect::{self, Look};
use crate::model::{Server, ServerId, TunnelId, TurnOn};
use crate::platform;
use crate::ssh::{self, AskCode, ConnectError, HostKeyInfo, KnownKey};
use status::{Report, Shared, Traffic};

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
    traffic: Arc<Traffic>,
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

    /// Starts every tunnel set to turn on with the Mac.
    pub fn auto_start(&self) -> Result<()> {
        let tunnels = self.db(Db::tunnels)?;
        for f in tunnels.into_iter().filter(|f| f.turn_on == TurnOn::WithMac) {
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
        let traffic = Arc::new(Traffic::default());
        // Announce the new run at once: until it does, the status would still
        // be the old run's "Running" while its port is being handed over.
        self.shared
            .report(id, generation, Report::new(State::Starting), &traffic);
        let task = self.rt().spawn(supervise::supervise(
            self.shared.clone(),
            id,
            generation,
            traffic.clone(),
            lease,
        ));
        runs.insert(id, Run { task, traffic });
        Ok(())
    }

    pub fn stop(&self, id: TunnelId) {
        let run = self.runs.lock().unwrap().remove(&id);
        let generation = self.shared.next_generation(id, &self.generations);
        let traffic = run.map_or_else(Default::default, |r| {
            r.task.abort();
            r.traffic
        });
        self.shared
            .report(id, generation, Report::new(State::Stopped), &traffic);
    }

    /// Asks again whether something answers where a running tunnel goes; the
    /// answer arrives in its status.
    pub fn check_far_end(&self, id: TunnelId) {
        if let Some(run) = self.runs.lock().unwrap().get(&id) {
            run.traffic.asked.notify_one();
        }
    }

    pub fn stop_all(&self) {
        let ids: Vec<TunnelId> = self.runs.lock().unwrap().keys().copied().collect();
        for id in ids {
            self.stop(id);
        }
    }

    /// Records an approved host key and starts the tunnel again.
    pub fn trust_and_start(&self, id: TunnelId, info: &HostKeyInfo) -> Result<()> {
        self.trust_host_key(info)?;
        self.start(id)
    }

    /// Puts a changed host key in the place of the saved one, after the user
    /// confirmed the change. Blocking: it runs `ssh-keygen`.
    pub fn replace_host_key(&self, info: &HostKeyInfo) -> Result<()> {
        ssh::replace_host_key(info, &self.shared.env.known_hosts)
    }

    /// Uses `password` for a server until the app quits, without storing
    /// it; `None` goes back to the stored one.
    pub fn set_session_password(&self, id: ServerId, password: Option<Zeroizing<String>>) {
        let mut session = self.shared.session.lock().unwrap();
        match password {
            Some(p) => session.insert(id, p),
            None => session.remove(&id),
        };
    }

    /// Records a host key the user approved.
    pub fn trust_host_key(&self, info: &HostKeyInfo) -> Result<()> {
        ssh::trust_host_key(info, &self.shared.env.known_hosts)
    }

    /// The keys known_hosts holds for a server. Reads the file.
    pub fn known_host_keys(&self, server: &Server) -> Vec<KnownKey> {
        ssh::known_host_keys(&self.shared.env.known_hosts, &server.host, server.port)
    }

    /// Logs in to a server (through its jump hosts) and hangs up; the answer
    /// is how long it took. `entered` is what the user just typed in a form
    /// (a password or a passphrase) for a server that may not be saved yet;
    /// without it, the server's stored secrets are used. An unknown host key
    /// comes back as [`ConnectError::HostKey`], for the user to decide on.
    pub fn test_server(
        &self,
        server: Server,
        entered: Option<Zeroizing<String>>,
    ) -> oneshot::Receiver<Result<Duration, ConnectError>> {
        let shared = self.shared.clone();
        self.spawn(async move {
            let chain = login_chain(&shared, &server, entered).await?;
            let ask = ask_without_tunnel(&shared);
            ssh::probe(chain, &shared.env.known_hosts, &ask).await
        })
    }

    /// Logs in to a saved server and looks at it every few seconds
    /// ([`crate::inspect`]) until the receiver is dropped. A failure is the
    /// last thing received.
    pub fn inspect(&self, server: Server) -> tokio::sync::mpsc::Receiver<Look> {
        let (tx, rx) = tokio::sync::mpsc::channel(1);
        let shared = self.shared.clone();
        self.rt().spawn(async move {
            let work = async {
                let connected = async {
                    let chain = login_chain(&shared, &server, None).await?;
                    let ask = ask_without_tunnel(&shared);
                    ssh::connect(chain, None, &shared.env.known_hosts, &ask).await
                };
                match connected.await {
                    Ok(conn) => inspect::watch(&conn, &tx).await,
                    Err(e) => drop(tx.send(Err(e.into())).await),
                }
            };
            tokio::select! {
                () = work => {}
                () = tx.closed() => {}
            }
        });
        rx
    }

    /// How many keys the running ssh-agent offers.
    pub fn agent_key_count(&self) -> oneshot::Receiver<Result<usize>> {
        self.spawn(ssh::agent_key_count())
    }

    /// Runs `work` on the manager's runtime; the UI awaits the answer on its
    /// own executor. Dropping the receiver cancels the work.
    fn spawn<T: Send + 'static>(
        &self,
        work: impl Future<Output = T> + Send + 'static,
    ) -> oneshot::Receiver<T> {
        let (mut tx, rx) = oneshot::channel();
        self.rt().spawn(async move {
            let done = tokio::select! {
                done = work => done,
                () = tx.cancellation() => return,
            };
            let _ = tx.send(done);
        });
        rx
    }

    /// The last known status of every tunnel that has one, with live traffic
    /// (bytes and open connections).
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
                st.down = r.traffic.down.load(Ordering::Relaxed);
                st.up = r.traffic.up.load(Ordering::Relaxed);
                st.connections = r.traffic.open.load(Ordering::Relaxed);
                st.far_end = r.traffic.far_end();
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

/// A server and the hosts on the way to it, each with its login material.
/// `entered` takes the place of the server's stored secret.
async fn login_chain(
    shared: &Arc<Shared>,
    server: &Server,
    entered: Option<Zeroizing<String>>,
) -> Result<Vec<(Server, Credentials)>, ConnectError> {
    let chain = {
        let db = shared.db.lock().unwrap();
        ssh::resolve_chain(server, |id| db.server(id).ok().flatten())?
    };
    let loader = shared.credentials();
    let target = server.id;
    tokio::task::spawn_blocking(move || {
        chain
            .into_iter()
            .map(|s| {
                let creds = match &entered {
                    Some(secret) if s.id == target => Credentials::entered(&s, secret),
                    _ => loader(&s),
                };
                creds.map(|c| (s, c))
            })
            .collect()
    })
    .await
    .map_err(|e| ConnectError::Config(e.to_string()))?
}

/// Has the user asked for one-time codes by a login that is no tunnel's.
fn ask_without_tunnel(shared: &Arc<Shared>) -> AskCode {
    let shared = shared.clone();
    Arc::new(move |server, prompt| {
        let (request, answer) = CodeRequest::new(None, server, prompt);
        shared.announce_test(Event::Code(request));
        answer
    })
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
