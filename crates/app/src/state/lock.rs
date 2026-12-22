//! The lock: Zish shows nothing until macOS knows the Mac's owner by Touch
//! ID or password. It keeps other people at the Mac out of the window; the
//! database is not encrypted by it.

use std::time::Duration;

use anyhow::{Result, anyhow, bail};
use gpui::Context;
use zish_core::model::{EventKind, TunnelId};
use zish_core::owner::{Answer, Method};

use super::AppState;

/// The lock's state while the app runs.
#[derive(Default)]
pub struct Lock {
    closed: bool,
    /// macOS is asking right now.
    asking: bool,
    error: Option<String>,
    has_touch_id: bool,
    /// Tunnels that turn on with the Mac wait for the first unlock.
    start_later: bool,
}

impl Lock {
    /// At the start: closed if the user wants a lock at all.
    pub(super) fn new(closed: bool, has_touch_id: bool, start_later: bool) -> Self {
        Self {
            closed,
            has_touch_id,
            start_later: closed && start_later,
            ..Self::default()
        }
    }
}

impl AppState {
    pub fn is_locked(&self) -> bool {
        self.lock.closed
    }

    /// Whether macOS is asking for Touch ID or the password right now.
    pub fn is_unlocking(&self) -> bool {
        self.lock.asking
    }

    pub fn lock_error(&self) -> Option<&str> {
        self.lock.error.as_deref()
    }

    pub fn has_touch_id(&self) -> bool {
        self.lock.has_touch_id
    }

    /// Whether tunnels have to stay off: the lock is closed, and the user
    /// wants none on behind it.
    pub(super) fn tunnels_locked(&self) -> bool {
        self.lock.closed && !self.settings.lock_keeps_tunnels
    }

    /// Closes the lock, if there is one.
    pub fn lock(&mut self, cx: &mut Context<Self>) {
        if !self.settings.lock || self.lock.closed {
            return;
        }
        self.lock.closed = true;
        self.lock.error = None;
        // A Mac with its lid closed, or another keyboard, may differ.
        self.lock.has_touch_id = self.machine.owner.has_touch_id();
        if self.tunnels_locked() {
            let tunnels = self.data.tunnels.iter().map(|t| t.id);
            let on: Vec<TunnelId> = tunnels.filter(|t| self.statuses.is_on(*t)).collect();
            for t in on {
                self.recorder
                    .turned_off_by(t, EventKind::OffLocked, String::new());
                self.stop(t);
            }
        }
        cx.notify();
    }

    /// Closes the lock once nobody has touched the Mac for long enough.
    pub(super) fn lock_when_away(&mut self, cx: &mut Context<Self>) {
        let after = Duration::from_secs(u64::from(self.settings.lock_after) * 60);
        if self.settings.lock
            && !self.lock.closed
            && !after.is_zero()
            && self.machine.owner.away_for() >= after
        {
            self.lock(cx);
        }
    }

    pub(super) fn lock_for_sleep(&mut self, cx: &mut Context<Self>) {
        if self.settings.lock_on_sleep {
            self.lock(cx);
        }
    }

    /// Has macOS ask for the owner, and opens the lock.
    pub fn unlock(&mut self, method: Method, cx: &mut Context<Self>) {
        if !self.lock.closed {
            return;
        }
        self.ask_owner(method, "unlock", cx, |this, answer, cx| {
            match answer {
                Ok(Answer::No) => {}
                // Without a password the Mac itself is open to anyone.
                Ok(Answer::Yes | Answer::NoPassword) => this.open_lock(cx),
                Err(e) => this.lock.error = Some(e.to_string()),
            }
        });
    }

    fn open_lock(&mut self, cx: &mut Context<Self>) {
        let kept = self.settings.lock_keeps_tunnels;
        self.lock.closed = false;
        if std::mem::take(&mut self.lock.start_later)
            && let Err(e) = self.manager.auto_start()
        {
            self.failure = Some(e.to_string());
        }
        if !kept {
            // Wi-Fi rules start over, as when the app starts.
            self.look_afresh();
        }
        cx.notify();
    }

    /// Turns the lock on or off in the settings, once macOS knows the owner:
    /// on, so that it is sure to open again; off, so that nobody else does it.
    pub fn use_lock(&mut self, on: bool, cx: &mut Context<Self>) {
        let reason = if on {
            "turn its lock on"
        } else {
            "turn its lock off"
        };
        let method = Method::TouchIdOrPassword;
        self.ask_owner(method, reason, cx, move |this, answer, cx| {
            let done: Result<()> = (|| match answer? {
                Answer::No => Ok(()),
                Answer::NoPassword if on => {
                    bail!("Set a password for this Mac first: the lock asks for it.")
                }
                Answer::Yes | Answer::NoPassword => this.change_settings(|s| s.lock = on, cx),
            })();
            this.failure = done.err().map(|e| e.to_string());
        });
    }

    fn ask_owner(
        &mut self,
        method: Method,
        reason: &'static str,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, Result<Answer>, &mut Context<Self>) + 'static,
    ) {
        if self.lock.asking {
            return;
        }
        self.lock.asking = true;
        self.lock.error = None;
        cx.notify();
        let owner = self.machine.owner.clone();
        // It waits for the user, on a thread of its own: the executor's few
        // threads have other work.
        let (tx, rx) = futures::channel::oneshot::channel();
        std::thread::spawn(move || {
            let _ = tx.send(owner.ask(method, reason));
        });
        cx.spawn(async move |this, cx| {
            let answer = rx
                .await
                .unwrap_or_else(|_| Err(anyhow!("macOS did not answer.")));
            let _ = this.update(cx, |this, cx| {
                this.lock.asking = false;
                then(this, answer, cx);
                cx.notify();
            });
        })
        .detach();
    }
}
