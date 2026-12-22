//! When the user is told about a tunnel: it stopped working, or it is back.
//! A short interruption that mends itself is not worth a word.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use zish_core::model::{TunnelEvent, TunnelId};
use zish_core::tunnel::State;

/// How long a tunnel may try to reconnect before the user hears of it.
const GRACE: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Alert {
    /// It stopped working, or never came up.
    Stopped(TunnelId),
    /// It works again after a [`Alert::Stopped`].
    Back(TunnelId),
    /// Turned off or removed after one: what was said no longer matters.
    Over(TunnelId),
    /// Its Wi-Fi rule turned it on or off.
    Rule(TunnelId, TunnelEvent),
}

/// The tunnels in trouble.
#[derive(Default)]
pub struct Alerts {
    troubles: HashMap<TunnelId, Trouble>,
}

struct Trouble {
    since: Instant,
    told: bool,
}

impl Alerts {
    /// What to tell now. `tunnels` is every tunnel's state, and whether its
    /// server waits for the user.
    pub fn check(
        &mut self,
        now: Instant,
        tunnels: impl IntoIterator<Item = (TunnelId, State, bool)>,
    ) -> Vec<Alert> {
        let mut alerts = Vec::new();
        let mut before = std::mem::take(&mut self.troubles);
        for (id, state, waits_for_user) in tunnels {
            let trouble = before.remove(&id);
            let told = trouble.as_ref().is_some_and(|t| t.told);
            // It will not mend itself.
            let stuck = state == State::Error || waits_for_user;
            match state {
                State::Running if told => alerts.push(Alert::Back(id)),
                State::Stopped if told => alerts.push(Alert::Over(id)),
                State::Running | State::Stopped => {}
                // On its way up for the first time.
                State::Starting if trouble.is_none() && !stuck => {}
                State::Starting | State::Retrying | State::Error => {
                    let mut trouble = trouble.unwrap_or(Trouble {
                        since: now,
                        told: false,
                    });
                    if !told && (stuck || now.duration_since(trouble.since) >= GRACE) {
                        trouble.told = true;
                        alerts.push(Alert::Stopped(id));
                    }
                    self.troubles.insert(id, trouble);
                }
            }
        }
        // Removed tunnels.
        let gone = before.into_iter().filter(|(_, t)| t.told);
        alerts.extend(gone.map(|(id, _)| Alert::Over(id)));
        alerts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: TunnelId = TunnelId(1);

    /// Feeds one tunnel's states, each at a second, and collects the alerts.
    fn told(states: &[(u64, State)]) -> Vec<(u64, Alert)> {
        let start = Instant::now();
        let mut alerts = Alerts::default();
        let mut out = Vec::new();
        for (at, state) in states {
            let now = start + Duration::from_secs(*at);
            let new = alerts.check(now, [(ID, *state, false)]);
            out.extend(new.into_iter().map(|a| (*at, a)));
        }
        out
    }

    #[test]
    fn a_short_interruption_is_silent() {
        use State::*;
        let states = [
            (0, Starting),
            (1, Running),
            (50, Retrying),
            (51, Starting),
            (52, Running),
            (90, Retrying),
            (99, Starting),
            (100, Running),
        ];
        assert_eq!(told(&states), []);
    }

    #[test]
    fn a_long_one_is_told_once_and_so_is_its_end() {
        use State::*;
        let states = [
            (0, Running),
            (10, Retrying),
            (11, Starting),
            (19, Retrying),
            (20, Starting),
            (40, Retrying),
            (90, Running),
            (91, Running),
        ];
        assert_eq!(
            told(&states),
            [(20, Alert::Stopped(ID)), (90, Alert::Back(ID))]
        );
    }

    #[test]
    fn an_error_is_told_at_once() {
        use State::*;
        assert_eq!(
            told(&[(0, Starting), (1, Error), (2, Error), (9, Stopped)]),
            [(1, Alert::Stopped(ID)), (9, Alert::Over(ID))]
        );
        // Turned on again: a new try, told again if it fails again.
        assert_eq!(
            told(&[(0, Error), (5, Starting), (6, Error), (7, Running)]),
            [(0, Alert::Stopped(ID)), (7, Alert::Back(ID))]
        );
    }

    #[test]
    fn a_server_that_waits_for_a_code_is_told() {
        let mut alerts = Alerts::default();
        let now = Instant::now();
        let waiting = [(ID, State::Starting, true)];
        assert_eq!(alerts.check(now, waiting), [Alert::Stopped(ID)]);
        assert_eq!(alerts.check(now, waiting), []);
        assert_eq!(alerts.check(now, []), [Alert::Over(ID)], "removed");
    }
}
