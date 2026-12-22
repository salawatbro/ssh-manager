//! One tunnel's life: attempts, and reconnects with backoff while the
//! tunnel is set to.

use std::sync::Arc;
use std::time::{Duration, Instant};

use super::Lease;
use super::run::{Outcome, run_once};
use super::status::{Problem, Report, Shared, State, Traffic};
use crate::model::TunnelId;

/// 1 s, doubling with each attempt up to `longest`.
fn reconnect_delay(attempt: u32, longest: Duration) -> Duration {
    Duration::from_secs(1 << attempt.min(16)).min(longest)
}

/// The reconnect attempt counter: back off on repeated failures, start over
/// once a run has worked.
#[derive(Default)]
struct Backoff {
    attempt: u32,
}

impl Backoff {
    fn next(&mut self, was_running: bool, longest: Duration) -> Duration {
        if was_running {
            self.attempt = 0;
        }
        let wait = reconnect_delay(self.attempt, longest);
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
        let loaded = shared.db.lock().unwrap().tunnel(id);
        let fwd = match loaded {
            Ok(Some(f)) => f,
            Ok(None) => {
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
        let (reconnect, longest) = {
            let db = shared.db.lock().unwrap();
            let saved = db.tunnel(id).ok().flatten();
            (
                saved.map_or(fwd.reconnect, |t| t.reconnect),
                db.settings().unwrap_or_default().longest_wait,
            )
        };
        if !reconnect {
            return report(Report::error(problem, detail));
        }
        let wait = backoff.next(was_running, longest);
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

    const MINUTE: Duration = Duration::from_secs(60);

    #[test]
    fn backoff_doubles_up_to_the_longest_wait() {
        let secs = |longest, n| -> Vec<u64> {
            let delay = |a| reconnect_delay(a, Duration::from_secs(longest)).as_secs();
            (0..n).map(delay).collect()
        };
        assert_eq!(secs(60, 9), [1, 2, 4, 8, 16, 32, 60, 60, 60]);
        assert_eq!(secs(300, 10)[7..], [128, 256, 300]);
        assert_eq!(reconnect_delay(u32::MAX, MINUTE), MINUTE);
    }

    #[test]
    fn backoff_starts_over_after_a_working_run() {
        let mut b = Backoff::default();
        for _ in 0..8 {
            b.next(false, MINUTE);
        }
        assert_eq!(b.next(false, MINUTE), MINUTE);
        assert_eq!(b.next(true, MINUTE), Duration::from_secs(1));
        assert_eq!(b.next(false, MINUTE), Duration::from_secs(2));
    }
}
