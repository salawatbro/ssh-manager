//! What the UI sees of a tunnel ([`State`], [`Status`], [`Event`]) and the
//! board that records it.
//!
//! Every run of a tunnel has a generation number. A status is accepted only
//! from the current generation, and the status map and the event are updated
//! under one lock: a run that is being aborted cannot report after its
//! successor, and the map and the events always agree.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime};

use futures::channel::{mpsc, oneshot};
use tokio::sync::Notify;
use zeroize::Zeroizing;

use super::far_end::FarEnd;
use super::{CredLoader, Env};
use crate::credentials::Credentials;
use crate::db::Db;
use crate::model::{AuthType, ServerId, TunnelId};
use crate::ssh::{AuthError, HostKeyError};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Starting,
    Running,
    /// Waiting to reconnect a tunnel that dropped on its own.
    Retrying,
    Stopped,
    Error,
}

/// What stopped a tunnel, or keeps it from coming up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// The port on this Mac is held by another process.
    PortBusy,
    /// This Mac does not answer at the tunnel's own address yet (see
    /// [`crate::loopback`]).
    NoAddress,
    /// The server could not be reached.
    Unreachable,
    /// The connection was lost after it had worked.
    Lost,
    /// The server refused the login.
    SignIn,
    /// The server's host key is unknown or changed.
    HostKey,
    /// The setup is wrong; the status's detail says how.
    Setup,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Status {
    pub tunnel_id: TunnelId,
    pub state: State,
    /// A sentence about the state, for people.
    pub detail: String,
    /// Set in [`State::Error`] and [`State::Retrying`].
    pub problem: Option<Problem>,
    /// When the next attempt is made, in [`State::Retrying`].
    pub retry_at: Option<Instant>,
    /// Bytes received from the server since the tunnel was started.
    pub down: u64,
    /// Bytes sent to the server since the tunnel was started.
    pub up: u64,
    /// Connections being carried right now.
    pub connections: u32,
    /// When the tunnel last came up, while it is [`State::Running`].
    pub since: Option<SystemTime>,
    /// Whether something answers where the tunnel goes; `None` while that is
    /// not known (and always for a proxy).
    pub far_end: Option<FarEnd>,
}

/// One change of a tunnel's state, as a run reports it.
pub(super) struct Report {
    pub(super) state: State,
    pub(super) detail: String,
    pub(super) problem: Option<Problem>,
    pub(super) retry_at: Option<Instant>,
}

impl Report {
    pub(super) fn new(state: State) -> Self {
        Self {
            state,
            detail: String::new(),
            problem: None,
            retry_at: None,
        }
    }

    pub(super) fn error(problem: Problem, detail: String) -> Self {
        Self {
            detail,
            problem: Some(problem),
            ..Self::new(State::Error)
        }
    }
}

/// A run's live side; [`super::Manager::statuses`] reads it.
#[derive(Default)]
pub(super) struct Traffic {
    pub(super) down: AtomicU64,
    pub(super) up: AtomicU64,
    pub(super) open: AtomicU32,
    far_end: Mutex<Option<FarEnd>>,
    /// The user wants the far end asked again.
    pub(super) asked: Notify,
}

impl Traffic {
    pub(super) fn far_end(&self) -> Option<FarEnd> {
        *self.far_end.lock().unwrap()
    }

    pub(super) fn note_far_end(&self, seen: Option<FarEnd>) {
        *self.far_end.lock().unwrap() = seen;
    }
}

/// A server waits for a one-time code (two-factor sign-in).
#[derive(Clone, Debug)]
pub struct CodeRequest {
    /// The tunnel being started; `None` for a connection test.
    pub tunnel_id: Option<TunnelId>,
    pub server_name: String,
    /// The server's own question ("Verification code").
    pub prompt: String,
    reply: Arc<Mutex<Option<oneshot::Sender<Zeroizing<String>>>>>,
}

impl CodeRequest {
    /// A request, and where its answer arrives.
    pub fn new(
        tunnel_id: Option<TunnelId>,
        server_name: String,
        prompt: String,
    ) -> (Self, oneshot::Receiver<Zeroizing<String>>) {
        let (tx, rx) = oneshot::channel();
        let request = Self {
            tunnel_id,
            server_name,
            prompt,
            reply: Arc::new(Mutex::new(Some(tx))),
        };
        (request, rx)
    }

    /// Hands the code to the waiting login. Only the first answer counts.
    pub fn answer(&self, code: Zeroizing<String>) {
        if let Some(tx) = self.reply.lock().unwrap().take() {
            let _ = tx.send(code);
        }
    }

    /// Gives up: the login fails.
    pub fn decline(&self) {
        self.reply.lock().unwrap().take();
    }

    /// Whether the login still waits (it stops when the tunnel is turned
    /// off, or after two minutes).
    pub fn is_waiting(&self) -> bool {
        let reply = self.reply.lock().unwrap();
        reply.as_ref().is_some_and(|tx| !tx.is_canceled())
    }
}

// Events are rare (state changes, not traffic), so the host-key variant's
// size is not worth a Box that every match would have to see through.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug)]
pub enum Event {
    Status(Status),
    /// A tunnel stopped on a host key the user has to decide on.
    HostKey {
        tunnel_id: TunnelId,
        error: HostKeyError,
    },
    /// A tunnel stopped because its server refused the login.
    SignIn {
        tunnel_id: TunnelId,
        error: AuthError,
    },
    /// A login waits for a one-time code.
    Code(CodeRequest),
}

/// The current generation and last status of every tunnel.
#[derive(Default)]
pub(super) struct Board {
    generation: HashMap<TunnelId, u64>,
    pub(super) status: HashMap<TunnelId, Status>,
}

/// What every run of every tunnel shares: the database, the machine, the
/// board and the event channel.
pub(super) struct Shared {
    pub(super) db: Mutex<Db>,
    pub(super) env: Env,
    pub(super) board: Mutex<Board>,
    /// Passwords typed for this session only, not stored anywhere.
    pub(super) session: Mutex<HashMap<ServerId, Zeroizing<String>>>,
    events: mpsc::UnboundedSender<Event>,
}

impl Shared {
    pub(super) fn new(db: Db, env: Env, events: mpsc::UnboundedSender<Event>) -> Self {
        Self {
            db: Mutex::new(db),
            env,
            board: Mutex::new(Board::default()),
            session: Mutex::new(HashMap::new()),
            events,
        }
    }

    /// How to get a server's login material: a password typed for this
    /// session, else what the environment has stored.
    pub(super) fn credentials(self: &Arc<Self>) -> CredLoader {
        let shared = self.clone();
        Arc::new(move |s| {
            let typed = shared.session.lock().unwrap().get(&s.id).cloned();
            match typed {
                Some(p) if s.auth_type == AuthType::Password => Ok(Credentials::with_password(&p)),
                _ => (shared.env.credentials)(s),
            }
        })
    }

    /// Records and announces a status, if `generation` is still current.
    pub(super) fn report(&self, id: TunnelId, generation: u64, r: Report, traffic: &Traffic) {
        let mut board = self.board.lock().unwrap();
        if board.generation.get(&id) != Some(&generation) {
            return;
        }
        // A run that reports Running again keeps the time it came up.
        let since = match (r.state, board.status.get(&id)) {
            (State::Running, Some(old)) if old.state == State::Running => old.since,
            (State::Running, _) => Some(SystemTime::now()),
            _ => None,
        };
        let st = Status {
            tunnel_id: id,
            state: r.state,
            detail: r.detail,
            problem: r.problem,
            retry_at: r.retry_at,
            down: traffic.down.load(Ordering::Relaxed),
            up: traffic.up.load(Ordering::Relaxed),
            connections: 0,
            since,
            far_end: traffic.far_end().filter(|_| r.state == State::Running),
        };
        board.status.insert(id, st.clone());
        let _ = self.events.unbounded_send(Event::Status(st));
    }

    /// Announces something the user has to decide on or fill in, if
    /// `generation` is still current.
    pub(super) fn announce(&self, id: TunnelId, generation: u64, event: Event) {
        let board = self.board.lock().unwrap();
        if board.generation.get(&id) == Some(&generation) {
            let _ = self.events.unbounded_send(event);
        }
    }

    /// Announces an event of no tunnel (a connection test).
    pub(super) fn announce_test(&self, event: Event) {
        let _ = self.events.unbounded_send(event);
    }

    /// Starts a new generation for `id`; reports of older ones are dropped.
    pub(super) fn next_generation(&self, id: TunnelId, counter: &AtomicU64) -> u64 {
        let generation = counter.fetch_add(1, Ordering::Relaxed) + 1;
        self.board.lock().unwrap().generation.insert(id, generation);
        generation
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn a_code_is_answered_once() {
        let (ask, mut rx) = CodeRequest::new(None, "db".into(), "Code".into());
        assert!(ask.is_waiting());
        ask.clone().answer(Zeroizing::new("123456".into()));
        ask.answer(Zeroizing::new("654321".into()));
        assert_eq!(rx.try_recv().unwrap().unwrap().as_str(), "123456");
        assert!(!ask.is_waiting());
        let (ask, rx) = CodeRequest::new(None, "db".into(), "Code".into());
        drop(rx);
        assert!(!ask.is_waiting(), "the login gave up");
    }

    #[test]
    fn stale_generations_cannot_report() {
        let (tx, mut rx) = mpsc::unbounded();
        let env = Env {
            known_hosts: PathBuf::new(),
            credentials: Arc::new(|_| Ok(Credentials::default())),
        };
        let shared = Shared::new(Db::open_memory().unwrap(), env, tx);
        let counter = AtomicU64::new(0);
        let t = TunnelId(1);
        let old = shared.next_generation(t, &counter);
        let new = shared.next_generation(t, &counter);
        let none = Traffic::default();
        shared.report(t, new, Report::new(State::Stopped), &none);
        shared.report(t, old, Report::new(State::Running), &none);
        assert_eq!(
            shared.board.lock().unwrap().status[&t].state,
            State::Stopped
        );
        let mut seen = Vec::new();
        while let Ok(Event::Status(st)) = rx.try_recv() {
            seen.push(st.state);
        }
        assert_eq!(seen, [State::Stopped]);
    }
}
