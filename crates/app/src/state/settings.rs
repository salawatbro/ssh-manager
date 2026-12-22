//! The settings: the saved ones, and "Open at login", which macOS keeps.

use anyhow::Result;
use gpui::Context;
use zish_core::login_item::LoginItem;
use zish_core::model::Settings;

use super::AppState;

impl AppState {
    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// Changes the settings and saves them.
    pub fn change_settings(
        &mut self,
        change: impl FnOnce(&mut Settings),
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let mut new = self.settings.clone();
        change(&mut new);
        self.manager.db(|db| db.set_settings(&new))?;
        self.settings = new;
        cx.notify();
        Ok(())
    }

    pub fn login_item(&self) -> LoginItem {
        self.login_item
    }

    /// Reads the switch again: the user may have flipped it in System
    /// Settings.
    pub fn refresh_login_item(&mut self, cx: &mut Context<Self>) {
        let now = self.machine.login.status();
        if self.login_item != now {
            self.login_item = now;
            cx.notify();
        }
    }

    pub fn set_open_at_login(&mut self, on: bool, cx: &mut Context<Self>) -> Result<()> {
        let done = self.machine.login.set(on);
        self.refresh_login_item(cx);
        done
    }

    pub fn open_login_settings(&self) {
        self.machine.login.open_system_settings();
    }

    /// Whether another app holds the panel's shortcut, as the shell found
    /// when it asked macOS for it.
    pub fn shortcut_taken(&self) -> bool {
        self.shortcut_taken
    }

    pub fn set_shortcut_taken(&mut self, taken: bool, cx: &mut Context<Self>) {
        if self.shortcut_taken != taken {
            self.shortcut_taken = taken;
            cx.notify();
        }
    }
}
