//! One tunnel's life: attempts, and reconnects with backoff while the
//! tunnel is set to.

use std::sync::Arc;
use std::time::{Duration, Instant};

use super::Lease;
use super::run::{Outcome, run_once};
use super::status::{Problem, Report, Shared, State, Traffic};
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
    traffic: Arc<Traffic>,
    lease: Lease,
) {
    // Held until this future is dropped, after everything declared below it
    // (the listener included): the next run of this tunnel waits here.
    let _lease = lease.lock_owned().await;
    let report = |r: Report| shared.report(id, generation, r, &traffic);
    let mut backoff = Backoff::default();
    loop {
        let loaded = {
            let db = shared.db.lock().unwrap();
            db.tunnel(id).and_then(|f| Ok((f, db.tunnel_settings()?)))
        };
        let (fwd, settings) = match loaded {
            Ok((Some(f), s)) => (f, s),
            Ok((None, _)) => {
                return report(Report::error(
                    Problem::Setup,
                    "This tunnel no longer exists.".into(),
                ));
            }
            Err(e) => return report(Report::error(Problem::Setup, e.to_string())),
        };
        report(Report::new(State::Starting));

        let (detail, was_running) = match run_once(&shared, &fwd, generation, &traffic).await {
            Outcome::Fatal { problem, detail } => return report(Report::error(problem, detail)),
            Outcome::Retry {
                detail,
                was_running,
            } => (detail, was_running),
        };
        let problem = if was_running {
            Problem::Lost
        } else {
            Problem::Unreachable
        };
        // Read the switch again: it may have been flipped while it ran.
        let reconnect = shared
            .db
            .lock()
            .unwrap()
            .tunnel(id)
            .ok()
            .flatten()
            .map_or(fwd.reconnect, |t| t.reconnect);
        if !(reconnect && settings.reconnect) {
            return report(Report::error(problem, detail));
        }
        let wait = backoff.next(was_running);
        report(Report {
            retry_at: Some(Instant::now() + wait),
            state: State::Retrying,
            ..Report::error(problem, detail)
        });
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
