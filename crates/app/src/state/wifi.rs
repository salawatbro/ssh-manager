//! Wi-Fi rules: tunnels that turn on and off with the network the Mac is
//! on. A rule acts when the network changes, not all the time: what the user
//! does in between stays.

use std::time::{Duration, Instant};

use anyhow::Result;
use gpui::Context;
use zish_core::clock;
use zish_core::model::{EventKind, Tunnel, TunnelEvent, TunnelId, TurnOn, WifiRule};

use super::{Alert, AppState, Permission};

/// How often the network is looked at, in ticks.
pub(super) const LOOK_EVERY: u32 = 3;
/// How long a new network has to last before it counts.
const JOINED: Duration = Duration::from_secs(2);
/// The same for no network at all: between two networks, and after waking
/// up, a Mac is on none for a while.
const LEFT: Duration = Duration::from_secs(10);

/// The name of the network, or `None` for no Wi-Fi.
type Network = Option<String>;

/// The network the Mac is on, once it is sure.
#[derive(Default)]
pub struct Watch {
    /// `None` until it is known for the first time.
    settled: Option<Network>,
    /// Seen, but not for long enough yet.
    coming: Option<(Network, Instant)>,
    /// Looking takes a moment; one look at a time.
    pub(super) looking: bool,
}

/// From one network to another; `from` is `None` when it was not known.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Move {
    from: Option<Network>,
    to: Network,
}

impl Watch {
    /// Takes in what a look showed; the move, once it is sure.
    fn see(&mut self, now: Instant, seen: Network) -> Option<Move> {
        if self.settled.as_ref() == Some(&seen) {
            self.coming = None;
            return None;
        }
        let since = match &self.coming {
            Some((network, since)) if *network == seen => *since,
            _ => {
                self.coming = Some((seen.clone(), now));
                now
            }
        };
        let wait = if seen.is_some() { JOINED } else { LEFT };
        if now.duration_since(since) < wait {
            return None;
        }
        self.coming = None;
        let from = self.settled.replace(seen.clone());
        Some(Move { from, to: seen })
    }

    /// Without the permission nothing is known.
    fn forget(&mut self) {
        self.settled = None;
        self.coming = None;
    }
}

/// What a move means to a rule: whether to turn the tunnel on or off, if
/// anything, and the line for its history.
fn verdict(rule: &WifiRule, m: &Move) -> Option<(bool, EventKind, String)> {
    let on = rule.wants(m.to.as_deref());
    match &m.from {
        // Both networks are the same to the rule.
        Some(from) if rule.wants(from.as_deref()) == on => return None,
        // Zish just started: nothing is on that has to go off.
        None if !on => return None,
        _ => {}
    }
    let left = m.from.clone().flatten().unwrap_or_default();
    let joined = m.to.clone().unwrap_or_default();
    Some(match (on, rule.except) {
        (true, false) => (on, EventKind::OnJoined, joined),
        (true, true) => (on, EventKind::OnLeft, left),
        (false, false) => (on, EventKind::OffLeft, left),
        (false, true) => (on, EventKind::OffJoined, joined),
    })
}

impl AppState {
    /// The network the Mac is on, as far as Zish knows.
    pub fn network(&self) -> Option<&str> {
        self.wifi.settled.as_ref()?.as_deref()
    }

    /// Whether a rule keeps a tunnel off right now.
    pub fn waits_for_wifi(&self, t: &Tunnel) -> bool {
        match (&t.turn_on, &self.wifi.settled) {
            (TurnOn::ByWifi(rule), Some(network)) => !rule.wants(network.as_deref()),
            _ => false,
        }
    }

    /// Every network a rule names, and the one the Mac is on.
    pub fn known_networks(&self) -> Vec<String> {
        let rules = self.data.tunnels.iter().filter_map(|t| match &t.turn_on {
            TurnOn::ByWifi(rule) => Some(&rule.networks),
            _ => None,
        });
        let mut all: Vec<String> = rules.flatten().cloned().collect();
        all.extend(self.network().map(str::to_string));
        all.sort();
        all.dedup();
        all
    }

    pub fn location(&self) -> Permission {
        self.location
    }

    /// The shell heard whether Zish may know the network's name.
    pub fn set_location(&mut self, permission: Permission, cx: &mut Context<Self>) {
        self.location = permission;
        if permission != Permission::Allowed {
            self.wifi.forget();
        }
        cx.notify();
    }

    /// Takes the next network seen as the first.
    pub(super) fn look_afresh(&mut self) {
        self.wifi.forget();
    }

    /// Looks at the network in the background.
    pub(super) fn look_at_wifi(&mut self, cx: &mut Context<Self>) {
        if self.location != Permission::Allowed || self.wifi.looking {
            return;
        }
        self.wifi.looking = true;
        let look = self.machine.wifi.clone();
        let seen = cx.background_executor().spawn(async move { look() });
        cx.spawn(async move |this, cx| {
            let seen = seen.await;
            let _ = this.update(cx, |this, cx| {
                this.wifi.looking = false;
                // The permission may have gone meanwhile.
                if this.location == Permission::Allowed {
                    this.saw_wifi(Instant::now(), seen, cx);
                }
            });
        })
        .detach();
    }

    /// Takes in the network the Mac was seen on, and follows the rules once
    /// it is sure.
    pub fn saw_wifi(&mut self, now: Instant, seen: Option<String>, cx: &mut Context<Self>) {
        let Some(m) = self.wifi.see(now, seen) else {
            return;
        };
        let ruled: Vec<(TunnelId, WifiRule)> = self
            .data
            .tunnels
            .iter()
            .filter_map(|t| match &t.turn_on {
                TurnOn::ByWifi(rule) => Some((t.id, rule.clone())),
                _ => None,
            })
            .collect();
        for (id, rule) in ruled {
            if let Some((on, kind, network)) = verdict(&rule, &m) {
                // A tunnel that cannot start says so on its row.
                let _ = self.follow(id, on, kind, network);
            }
        }
        cx.notify();
    }

    /// Follows a rule that was just saved.
    pub(super) fn follow_new_rule(&mut self, id: TunnelId, rule: &WifiRule) -> Result<()> {
        let Some(network) = self.wifi.settled.clone() else {
            return Ok(());
        };
        let on = rule.wants(network.as_deref());
        let (kind, name) = match (on, rule.except) {
            (true, false) => (EventKind::OnJoined, network.unwrap_or_default()),
            (true, true) => (EventKind::OnLeft, String::new()),
            (false, false) => (EventKind::OffLeft, String::new()),
            (false, true) => (EventKind::OffJoined, network.unwrap_or_default()),
        };
        self.follow(id, on, kind, name)
    }

    fn follow(&mut self, id: TunnelId, on: bool, kind: EventKind, network: String) -> Result<()> {
        if self.statuses.is_on(id) == on || (on && self.tunnels_locked()) {
            return Ok(());
        }
        let event = TunnelEvent {
            at: clock::now(),
            kind,
            detail: network,
        };
        if self.settings.notify_wifi {
            self.alerts.push(Alert::Rule(id, event.clone()));
        }
        if on {
            self.write_down(id, &event);
            self.start(id)
        } else {
            self.recorder.turned_off_by(id, event.kind, event.detail);
            self.stop(id);
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn office() -> Network {
        Some("Office".into())
    }

    #[test]
    fn a_network_counts_once_it_lasts() {
        let start = Instant::now();
        let at = |s: u64| start + Duration::from_secs(s);
        let mut w = Watch::default();
        assert_eq!(w.see(at(0), office()), None);
        let first = w.see(at(3), office()).unwrap();
        assert_eq!((first.from, first.to), (None, office()));
        assert_eq!(w.see(at(6), office()), None);
        // Gone for a moment, as when waking up.
        assert_eq!(w.see(at(9), None), None);
        assert_eq!(w.see(at(12), None), None);
        assert_eq!(w.see(at(15), office()), None);
        // Gone for good.
        assert_eq!(w.see(at(18), None), None);
        assert_eq!(w.see(at(24), None), None);
        let left = w.see(at(30), None).unwrap();
        assert_eq!((left.from, left.to), (Some(office()), None));
    }

    #[test]
    fn rules_act_only_on_a_move_that_matters() {
        let rule = |except| WifiRule {
            except,
            networks: vec!["Home".into(), "Office".into()],
        };
        let says = |except, from: Option<Option<&str>>, to: Option<&str>| {
            let m = Move {
                from: from.map(|n| n.map(str::to_string)),
                to: to.map(str::to_string),
            };
            verdict(&rule(except), &m)
        };
        let is = |on, kind, name: &str| Some((on, kind, name.to_string()));
        let (cafe, work) = (Some("Cafe"), Some("Office"));
        assert_eq!(
            says(false, Some(cafe), work),
            is(true, EventKind::OnJoined, "Office")
        );
        assert_eq!(
            says(false, Some(work), None),
            is(false, EventKind::OffLeft, "Office")
        );
        assert_eq!(
            says(true, Some(work), cafe),
            is(true, EventKind::OnLeft, "Office")
        );
        assert_eq!(
            says(true, Some(cafe), work),
            is(false, EventKind::OffJoined, "Office")
        );
        // The same to the rule: the user's own switch stays as it is.
        assert_eq!(says(false, Some(work), Some("Home")), None);
        assert_eq!(says(false, Some(cafe), None), None);
        // At the start only turning on makes sense.
        assert_eq!(
            says(false, None, work),
            is(true, EventKind::OnJoined, "Office")
        );
        assert_eq!(says(false, None, cafe), None);
    }
}
