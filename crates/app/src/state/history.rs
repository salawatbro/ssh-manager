//! The tunnels' history: which changes of state are worth a line, and
//! reading the lines back.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use anyhow::Result;
use gpui::Context;
use zish_core::clock;
use zish_core::model::{EventKind, Tunnel, TunnelEvent, TunnelId};
use zish_core::tunnel::{Problem, State, Status};

use super::AppState;

/// How many lines the main window shows beside a tunnel.
pub const RECENT: u32 = 3;
/// The most a tunnel's full history shows.
const MOST: u32 = 2000;
/// A connection found dead this soon after waking up died in the sleep.
const WAKING: Duration = Duration::from_secs(60);
const DAY: i64 = 86_400;

/// Where a tunnel stands, as its history has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Up,
    /// Trying to reconnect. `worked`: it was up before; `slept`: the Mac's
    /// sleep took the connection.
    Down {
        worked: bool,
        slept: bool,
    },
}

/// Turns the many changes of state into the few lines of a history: one
/// outage is one line, however many tries it takes.
#[derive(Default)]
pub struct Recorder {
    /// Tunnels that are off are not here.
    phases: HashMap<TunnelId, Phase>,
    /// Who turned tunnels off just now, other than the user: the line to
    /// write, with its detail.
    causes: HashMap<TunnelId, (EventKind, String)>,
    sleep: Sleep,
}

#[derive(Default)]
struct Sleep {
    /// When the Mac last went to sleep, in Unix seconds.
    since: i64,
    asleep: bool,
    woke: Option<Instant>,
}

impl Recorder {
    /// The next "off" of a tunnel is not the user's own doing.
    pub fn turned_off_by(&mut self, id: TunnelId, kind: EventKind, detail: String) {
        self.causes.insert(id, (kind, detail));
    }

    pub fn fell_asleep(&mut self) {
        self.sleep.since = clock::now();
        self.sleep.asleep = true;
    }

    pub fn woke_up(&mut self) {
        self.sleep.asleep = false;
        self.sleep.woke = Some(Instant::now());
    }

    fn just_slept(&self) -> bool {
        self.sleep.asleep || self.sleep.woke.is_some_and(|at| at.elapsed() < WAKING)
    }

    /// The line a new status adds, if any.
    fn note(&mut self, t: &Tunnel, st: &Status) -> Option<TunnelEvent> {
        let id = st.tunnel_id;
        let before = self.phases.get(&id).copied();
        let lost = before == Some(Phase::Up) && st.problem == Some(Problem::Lost);
        let slept = lost && self.just_slept();
        let line = |kind| TunnelEvent {
            at: clock::now(),
            kind,
            detail: String::new(),
        };
        let loss = if slept {
            TunnelEvent {
                at: self.sleep.since,
                ..line(EventKind::LostInSleep)
            }
        } else {
            line(EventKind::ConnectionLost)
        };
        match st.state {
            // Says nothing yet: a new start, or one more try.
            State::Starting => None,
            State::Running => {
                self.phases.insert(id, Phase::Up);
                match before {
                    Some(Phase::Up) => None,
                    Some(Phase::Down { slept: true, .. }) => {
                        Some(line(EventKind::ReconnectedAfterSleep))
                    }
                    Some(Phase::Down { worked: true, .. }) => Some(line(EventKind::Reconnected)),
                    _ => Some(line(EventKind::Connected)),
                }
            }
            State::Retrying => {
                if matches!(before, Some(Phase::Down { .. })) {
                    return None;
                }
                let worked = before == Some(Phase::Up);
                self.phases.insert(id, Phase::Down { worked, slept });
                Some(if worked {
                    loss
                } else {
                    line(EventKind::Unreachable)
                })
            }
            State::Error => {
                self.phases.remove(&id);
                let (kind, detail) = match st.problem {
                    _ if lost => return Some(loss),
                    // The outage has its line.
                    Some(Problem::Lost | Problem::Unreachable)
                        if matches!(before, Some(Phase::Down { .. })) =>
                    {
                        return None;
                    }
                    Some(Problem::Lost) => (EventKind::ConnectionLost, String::new()),
                    Some(Problem::Unreachable) => (EventKind::Unreachable, String::new()),
                    Some(Problem::PortBusy) => (EventKind::PortBusy, t.bind_port.to_string()),
                    Some(Problem::NoAddress) => (EventKind::NoAddress, t.bind_addr.clone()),
                    Some(Problem::SignIn) => (EventKind::SignIn, String::new()),
                    Some(Problem::HostKey) => (EventKind::HostKey, String::new()),
                    Some(Problem::Setup) | None => (EventKind::Setup, st.detail.clone()),
                };
                Some(TunnelEvent {
                    detail,
                    ..line(kind)
                })
            }
            State::Stopped => {
                let cause = self.causes.remove(&id);
                self.phases.remove(&id)?;
                Some(match cause {
                    Some((kind, detail)) => TunnelEvent {
                        detail,
                        ..line(kind)
                    },
                    None => line(EventKind::TurnedOff),
                })
            }
        }
    }

    /// The tunnels that are on, or trying: quitting turns them off.
    fn on(&self) -> impl Iterator<Item = TunnelId> {
        self.phases.keys().copied()
    }
}

impl AppState {
    /// Writes a change of state down, if it is worth it. A line that cannot
    /// be written is only a line lost.
    pub(super) fn record(&mut self, st: &Status) {
        let Some(t) = self.data.tunnel(st.tunnel_id) else {
            return;
        };
        if let Some(e) = self.recorder.note(t, st) {
            self.write_down(t.id, &e);
        }
    }

    pub(super) fn write_down(&mut self, id: TunnelId, e: &TunnelEvent) {
        let _ = self.manager.db(|db| db.add_event(id, e));
        self.reread_recent(id);
    }

    pub(super) fn record_quit(&mut self) {
        let e = TunnelEvent {
            at: clock::now(),
            kind: EventKind::Quit,
            detail: String::new(),
        };
        for id in self.recorder.on() {
            let _ = self.manager.db(|db| db.add_event(id, &e));
        }
    }

    fn reread_recent(&mut self, id: TunnelId) {
        let since = self.history_starts();
        if let Ok(events) = self.manager.db(|db| db.events(id, since, RECENT)) {
            self.recent.insert(id, events);
        }
    }

    /// Reads every tunnel's last lines, and drops those too old to keep.
    pub(super) fn refresh_history(&mut self) {
        let since = self.history_starts();
        let _ = self.manager.db(|db| db.forget_events(since));
        let ids: Vec<TunnelId> = self.data.tunnels.iter().map(|t| t.id).collect();
        ids.into_iter().for_each(|id| self.reread_recent(id));
    }

    /// The moment before which history is not kept.
    fn history_starts(&self) -> i64 {
        match self.settings.keep_history {
            0 => 0,
            days => clock::now() - i64::from(days) * DAY,
        }
    }

    /// A tunnel's last lines, newest first.
    pub fn recent_events(&self, id: TunnelId) -> &[TunnelEvent] {
        self.recent.get(&id).map_or(&[], Vec::as_slice)
    }

    /// A tunnel's whole history, newest first. Reads the database: not for
    /// a render.
    pub fn history(&self, id: TunnelId) -> Result<Vec<TunnelEvent>> {
        let since = self.history_starts();
        self.manager.db(|db| db.events(id, since, MOST))
    }

    pub fn clear_history(&mut self, id: TunnelId, cx: &mut Context<Self>) -> Result<()> {
        self.manager.db(|db| db.clear_events(id))?;
        self.recent.remove(&id);
        cx.notify();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use zish_core::model::{Color, Icon, ServerId, TunnelKind, TurnOn};

    use super::*;

    const ID: TunnelId = TunnelId(1);

    fn note(r: &mut Recorder, state: State, problem: Option<Problem>) -> Option<TunnelEvent> {
        let t = Tunnel {
            id: ID,
            server_id: ServerId(1),
            name: "pg".into(),
            kind: TunnelKind::Local,
            bind_addr: "127.0.0.1".into(),
            bind_port: 5432,
            dest_host: "localhost".into(),
            dest_port: 5432,
            turn_on: TurnOn::Manually,
            reconnect: true,
            group_id: None,
            icon: Icon::Database,
            color: Color::Blue,
        };
        let st = Status {
            tunnel_id: ID,
            state,
            detail: String::new(),
            problem,
            retry_at: None,
            down: 0,
            up: 0,
            connections: 0,
            since: None,
            far_end: None,
        };
        r.note(&t, &st)
    }

    fn kinds(r: &mut Recorder, states: &[(State, Option<Problem>)]) -> Vec<EventKind> {
        let lines = states.iter().filter_map(|(s, p)| note(r, *s, *p));
        lines.map(|e| e.kind).collect()
    }

    #[test]
    fn an_outage_is_one_line_and_its_end_another() {
        use State::*;
        let (lost, away) = (Some(Problem::Lost), Some(Problem::Unreachable));
        let lines = kinds(
            &mut Recorder::default(),
            &[
                (Starting, None),
                (Running, None),
                (Retrying, lost),
                (Starting, None),
                (Retrying, away),
                (Starting, None),
                (Running, None),
                (Stopped, None),
                (Stopped, None),
            ],
        );
        assert_eq!(
            lines,
            [
                EventKind::Connected,
                EventKind::ConnectionLost,
                EventKind::Reconnected,
                EventKind::TurnedOff
            ]
        );
    }

    #[test]
    fn a_first_connection_may_take_its_time() {
        use State::*;
        let away = Some(Problem::Unreachable);
        let lines = kinds(
            &mut Recorder::default(),
            &[
                (Starting, None),
                (Retrying, away),
                (Starting, None),
                (Error, away),
                (Starting, None),
                (Running, None),
                // Restarted while it is on: nothing happened to it.
                (Starting, None),
                (Running, None),
            ],
        );
        assert_eq!(lines, [EventKind::Unreachable, EventKind::Connected]);
    }

    #[test]
    fn errors_keep_what_they_were_about() {
        let mut r = Recorder::default();
        let e = note(&mut r, State::Error, Some(Problem::PortBusy)).unwrap();
        assert_eq!((e.kind, e.detail.as_str()), (EventKind::PortBusy, "5432"));
        // Off already: turning it off says nothing.
        assert_eq!(note(&mut r, State::Stopped, None), None);
    }

    #[test]
    fn a_set_and_sleep_are_named() {
        let mut r = Recorder::default();
        note(&mut r, State::Running, None);
        r.fell_asleep();
        r.sleep.since = 1000;
        r.woke_up();
        let e = note(&mut r, State::Retrying, Some(Problem::Lost)).unwrap();
        assert_eq!((e.kind, e.at), (EventKind::LostInSleep, 1000));
        let e = note(&mut r, State::Running, None).unwrap();
        assert_eq!(e.kind, EventKind::ReconnectedAfterSleep);
        r.turned_off_by(ID, EventKind::TurnedOffBySet, "Debug".into());
        let e = note(&mut r, State::Stopped, None).unwrap();
        assert_eq!(
            (e.kind, e.detail.as_str()),
            (EventKind::TurnedOffBySet, "Debug")
        );
        assert_eq!(r.on().count(), 0);
    }
}
