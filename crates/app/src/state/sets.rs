//! Sets: tunnels turned on and off together, and the shortcuts of the app,
//! which are the sets' and the panel's.

use anyhow::Result;
use gpui::Context;
use zish_core::model::{EventKind, SetId, TunnelId, TunnelSet};

use super::AppState;

/// What a system-wide shortcut acts on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    Panel,
    Set(SetId),
}

impl AppState {
    /// How many of a set's tunnels are on.
    pub fn on_in_set(&self, set: &TunnelSet) -> usize {
        set.tunnels
            .iter()
            .filter(|t| self.statuses.is_on(**t))
            .count()
    }

    /// Turns a set off if any of its tunnels is on, else on.
    pub fn toggle_set(&mut self, id: SetId) -> Result<()> {
        let Some(set) = self.data.set(id).cloned() else {
            return Ok(());
        };
        if self.on_in_set(&set) > 0 {
            for t in set.tunnels {
                self.recorder
                    .turned_off_by(t, EventKind::TurnedOffBySet, set.name.clone());
                self.stop(t);
            }
            return Ok(());
        }
        if set.turns_others_off {
            let others: Vec<TunnelId> = (self.data.tunnels.iter().map(|t| t.id))
                .filter(|t| !set.tunnels.contains(t) && self.statuses.is_on(*t))
                .collect();
            for t in others {
                self.recorder
                    .turned_off_by(t, EventKind::TurnedOffBySet, set.name.clone());
                self.stop(t);
            }
        }
        set.tunnels.into_iter().try_for_each(|t| self.start(t))
    }

    /// Saves a set, a new one when its id is `NEW`.
    pub fn save_set(&mut self, set: &TunnelSet, cx: &mut Context<Self>) -> Result<SetId> {
        let id = self.manager.db(|db| db.save_set(set))?;
        self.reload(cx)?;
        Ok(id)
    }

    /// Removes a set; its tunnels stay as they are.
    pub fn delete_set(&mut self, id: SetId, cx: &mut Context<Self>) -> Result<()> {
        self.manager.db(|db| db.delete_set(id))?;
        self.reload(cx)
    }

    // --- shortcuts --------------------------------------------------------

    /// Every shortcut the app wants from macOS.
    pub fn shortcuts(&self) -> Vec<(Target, String)> {
        let panel = (Target::Panel, self.settings.panel_shortcut.clone());
        let sets = self.data.sets.iter();
        std::iter::once(panel)
            .chain(sets.map(|s| (Target::Set(s.id), s.shortcut.clone())))
            .filter(|(_, keys)| !keys.is_empty())
            .collect()
    }

    /// Who in Zish uses these keys already, apart from `except`.
    pub fn shortcut_user(&self, keys: &str, except: Target) -> Option<String> {
        let (target, _) = self
            .shortcuts()
            .into_iter()
            .find(|(target, used)| used == keys && *target != except)?;
        Some(match target {
            Target::Panel => "The menu-bar panel".into(),
            Target::Set(id) => format!("The set “{}”", self.data.set(id)?.name),
        })
    }

    /// Whether another app holds a shortcut, as the shell found when it
    /// asked macOS for it.
    pub fn shortcut_taken(&self, target: Target) -> bool {
        self.shortcuts_taken.contains(&target)
    }

    pub fn set_shortcuts_taken(&mut self, taken: Vec<Target>, cx: &mut Context<Self>) {
        if self.shortcuts_taken != taken {
            self.shortcuts_taken = taken;
            cx.notify();
        }
    }
}
