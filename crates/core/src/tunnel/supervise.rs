//! One tunnel's life: attempts, and reconnects with backoff while the
//! tunnel is set to.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use super::Lease;
use super::run::{Outcome, run_once};
use super::status::{Shared, State};
use crate::model::TunnelId;

const MAX_BACKOFF: Duration = Duration::from_secs(60);

fn reconnect_delay(attempt: u32) -> Duration {
    let secs = 1u64 << attempt.min(6);
    Duration::from_secs(secs).min(MAX_BACKOFF)
}

/// The reconnect attempt counter: back off on repeated failures, start over
/// once a run has worked.
#[derive(Default)]
struct Backoff {
    attempt: u32,
}

impl Backoff {
    fn next(&mut self, was_running: bool) -> Duration {
        if was_running {
            self.attempt = 0;
        }
        let wait = reconnect_delay(self.attempt);
        self.attempt += 1;
        wait
    }
}

pub(super) async fn supervise(
    shared: Arc<Shared>,
    id: TunnelId,
    generation: u64,
    bytes: Arc<AtomicU64>,
    lease: Lease,
) {
    // Held until this future is dropped, after everything declared below it
    // (the listener included): the next run of this tunnel waits here.
    let _lease = lease.lock_owned().await;
    let report = |state: State, detail: String, port_busy: bool| {
        shared.report(
            id,
            generation,
            state,
            detail,
            port_busy,
            bytes.load(Ordering::Relaxed),
        );
    };
    let mut backoff = Backoff::default();
    loop {
        let loaded = {
            let db = shared.db.lock().unwrap();
            db.tunnel(id).and_then(|f| Ok((f, db.tunnel_settings()?)))
        };
        let (fwd, settings) = match loaded {
            Ok((Some(f), s)) => (f, s),
            Ok((None, _)) => {
                return report(State::Error, "This tunnel no longer exists.".into(), false);
            }
            Err(e) => return report(State::Error, e.to_string(), false),
        };
        report(State::Starting, String::new(), false);

        let (detail, was_running) = match run_once(&shared, &fwd, generation, &bytes).await {
            Outcome::Fatal { detail, port_busy } => return report(State::Error, detail, port_busy),
            Outcome::Retry {
                detail,
                was_running,
            } => (detail, was_running),
        };
        if !(fwd.reconnect && settings.reconnect) {
            return report(State::Error, detail, false);
        }
        let wait = backoff.next(was_running);
        report(
            State::Retrying,
            format!("{detail} Retrying in {}s.", wait.as_secs()),
            false,
        );
        tokio::time::sleep(wait).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_doubles_up_to_a_minute() {
        let secs: Vec<u64> = (0..9).map(|a| reconnect_delay(a).as_secs()).collect();
        assert_eq!(secs, [1, 2, 4, 8, 16, 32, 60, 60, 60]);
    }

    #[test]
    fn backoff_starts_over_after_a_working_run() {
        let mut b = Backoff::default();
        for _ in 0..8 {
            b.next(false);
        }
        assert_eq!(b.next(false), MAX_BACKOFF);
        assert_eq!(b.next(true), Duration::from_secs(1));
        assert_eq!(b.next(false), Duration::from_secs(2));
    }
}
