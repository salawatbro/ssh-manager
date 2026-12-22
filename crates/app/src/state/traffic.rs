//! Speeds from the manager's byte counters: the current rate of each
//! tunnel and a ten-minute history for its chart. The manager only counts
//! bytes; the UI samples the counters once a second.

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use zish_core::model::TunnelId;
use zish_core::tunnel::Status;

/// One bar of the chart.
pub const BUCKET: Duration = Duration::from_secs(30);
/// Bars in the chart: ten minutes.
pub const BUCKETS: usize = 20;
/// How much a new sample moves the shown rate (smoothing).
const WEIGHT: f64 = 0.5;

/// One counter: its last reading and the smoothed speed.
#[derive(Default)]
struct Flow {
    last: u64,
    rate: f64,
}

impl Flow {
    /// Takes a reading `secs` after the previous one; what came since.
    fn read(&mut self, now: u64, secs: Option<f64>) -> u64 {
        let Some(secs) = secs else {
            self.last = now;
            return 0;
        };
        // A restarted tunnel counts from zero again.
        let new = now.checked_sub(self.last).unwrap_or(now);
        self.last = now;
        if secs > 0.0 {
            self.rate = WEIGHT * (new as f64 / secs) + (1.0 - WEIGHT) * self.rate;
        }
        new
    }
}

#[derive(Default)]
struct Meter {
    read_at: Option<Instant>,
    down: Flow,
    up: Flow,
    bucket_start: Option<Instant>,
    bucket_bytes: u64,
    /// Average bytes/s of each finished bucket, oldest first.
    history: VecDeque<f64>,
}

/// Bytes per second from the server and to it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rate {
    pub down: f64,
    pub up: f64,
}

impl std::iter::Sum for Rate {
    fn sum<I: Iterator<Item = Rate>>(iter: I) -> Rate {
        iter.fold(Rate::default(), |a, b| Rate {
            down: a.down + b.down,
            up: a.up + b.up,
        })
    }
}

#[derive(Default)]
pub struct Traffic {
    meters: HashMap<TunnelId, Meter>,
}

impl Traffic {
    /// Takes a reading of every status's counters at `now`; returns what
    /// each tunnel carried since the previous one.
    pub fn sample(&mut self, now: Instant, statuses: &[Status]) -> Vec<(TunnelId, u64)> {
        let mut carried = Vec::new();
        for st in statuses {
            let m = self.meters.entry(st.tunnel_id).or_default();
            let secs = m.read_at.map(|t| now.duration_since(t).as_secs_f64());
            m.read_at = Some(now);
            let new = m.down.read(st.down, secs) + m.up.read(st.up, secs);
            if new > 0 {
                carried.push((st.tunnel_id, new));
            }
            let start = *m.bucket_start.get_or_insert(now);
            m.bucket_bytes += new;
            let age = now.duration_since(start);
            if age >= BUCKET {
                m.history
                    .push_back(m.bucket_bytes as f64 / age.as_secs_f64());
                if m.history.len() > BUCKETS {
                    m.history.pop_front();
                }
                m.bucket_start = Some(now);
                m.bucket_bytes = 0;
            }
        }
        carried
    }

    /// The speed right now.
    pub fn rate(&self, id: TunnelId) -> Rate {
        self.meters.get(&id).map_or(Rate::default(), |m| Rate {
            down: m.down.rate,
            up: m.up.rate,
        })
    }

    /// The chart's bars, oldest first, padded with zeros to [`BUCKETS`].
    pub fn history(&self, id: TunnelId) -> Vec<f64> {
        let h = self.meters.get(&id).map(|m| &m.history);
        let have = h.map_or(0, VecDeque::len);
        let mut out = vec![0.0; BUCKETS - have];
        if let Some(h) = h {
            out.extend(h.iter().copied());
        }
        out
    }

    /// Forgets a tunnel (deleted, or stopped and reset).
    pub fn forget(&mut self, id: TunnelId) {
        self.meters.remove(&id);
    }
}

#[cfg(test)]
mod tests {
    use zish_core::tunnel::State;

    use super::*;

    fn status(bytes: u64) -> Status {
        Status {
            tunnel_id: TunnelId(1),
            state: State::Running,
            detail: String::new(),
            problem: None,
            retry_at: None,
            down: bytes,
            up: 0,
            connections: 0,
            since: None,
        }
    }

    #[test]
    fn measures_rates_and_buckets() {
        let mut t = Traffic::default();
        let t0 = Instant::now();
        t.sample(t0, &[status(0)]);
        for s in 1..=30 {
            t.sample(t0 + Duration::from_secs(s), &[status(s * 1000)]);
        }
        assert!((t.rate(TunnelId(1)).down - 1000.0).abs() < 1.0);
        let h = t.history(TunnelId(1));
        assert_eq!(h.len(), BUCKETS);
        assert!((h[BUCKETS - 1] - 1000.0).abs() < 1.0);
        assert_eq!(h[0], 0.0);
    }

    #[test]
    fn a_restart_does_not_read_as_negative() {
        let mut t = Traffic::default();
        let t0 = Instant::now();
        t.sample(t0, &[status(5000)]);
        let carried = t.sample(t0 + Duration::from_secs(1), &[status(100)]);
        assert_eq!(carried, [(TunnelId(1), 100)]);
        assert!(t.rate(TunnelId(1)).down >= 0.0);
    }
}
