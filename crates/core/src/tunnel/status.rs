//! What the UI sees of a tunnel ([`State`], [`Status`], [`Event`]) and the
//! board that records it.
//!
//! Every run of a tunnel has a generation number. A status is accepted only
//! from the current generation, and the status map and the event are updated
//! under one lock: a run that is being aborted cannot report after its
//! successor, and the map and the events always agree.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use futures::channel::mpsc;

use super::Env;
use crate::db::Db;
use crate::model::TunnelId;
use crate::ssh::HostKeyError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Starting,
    Running,
    /// Waiting to reconnect a tunnel that dropped on its own.
    Retrying,
    Stopped,
    Error,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Status {
    pub tunnel_id: TunnelId,
    pub state: State,
    pub detail: String,
    /// The local port is held by another process.
    pub port_busy: bool,
    /// Bytes carried both ways since the tunnel was started.
    pub bytes: u64,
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
    events: mpsc::UnboundedSender<Event>,
}

impl Shared {
    pub(super) fn new(db: Db, env: Env, events: mpsc::UnboundedSender<Event>) -> Self {
        Self {
            db: Mutex::new(db),
            env,
            board: Mutex::new(Board::default()),
            events,
        }
    }

    /// Records and announces a status, if `generation` is still current.
    pub(super) fn report(
        &self,
        id: TunnelId,
        generation: u64,
        state: State,
        detail: impl Into<String>,
        port_busy: bool,
        bytes: u64,
    ) {
        let mut board = self.board.lock().unwrap();
        if board.generation.get(&id) != Some(&generation) {
            return;
        }
        let st = Status {
            tunnel_id: id,
            state,
            detail: detail.into(),
            port_busy,
            bytes,
        };
        board.status.insert(id, st.clone());
        let _ = self.events.unbounded_send(Event::Status(st));
    }

    /// Announces a host key to decide on, if `generation` is still current.
    pub(super) fn host_key(&self, id: TunnelId, generation: u64, error: HostKeyError) {
        let board = self.board.lock().unwrap();
        if board.generation.get(&id) == Some(&generation) {
            let _ = self.events.unbounded_send(Event::HostKey {
                tunnel_id: id,
                error,
            });
        }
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
    use std::sync::Arc;

    use super::*;
    use crate::credentials::Credentials;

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
        shared.report(t, new, State::Stopped, "", false, 0);
        shared.report(t, old, State::Running, "", false, 0);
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
