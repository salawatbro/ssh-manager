//! The single-row `settings` table.

use std::time::Duration;

use anyhow::Result;
use rusqlite::params;

use super::Db;
use crate::model::{Appearance, Settings};

impl Db {
    pub fn settings(&self) -> Result<Settings> {
        Ok(self.conn.query_row(
            "SELECT appearance, show_in_dock, panel_shortcut, new_tunnels_reconnect, \
             suggest_port, longest_wait, notify_stopped, notify_back, notify_sound, \
             keep_history, notify_wifi, lock, lock_after, lock_on_sleep, lock_keeps_tunnels \
             FROM settings WHERE id = 1",
            [],
            |r| {
                Ok(Settings {
                    appearance: Appearance::parse(&r.get::<_, String>(0)?).unwrap_or_default(),
                    show_in_dock: r.get(1)?,
                    panel_shortcut: r.get(2)?,
                    new_tunnels_reconnect: r.get(3)?,
                    suggest_port: r.get(4)?,
                    longest_wait: Duration::from_secs(u64::from(r.get::<_, u32>(5)?)),
                    notify_stopped: r.get(6)?,
                    notify_back: r.get(7)?,
                    notify_sound: r.get(8)?,
                    keep_history: r.get(9)?,
                    notify_wifi: r.get(10)?,
                    lock: r.get(11)?,
                    lock_after: r.get(12)?,
                    lock_on_sleep: r.get(13)?,
                    lock_keeps_tunnels: r.get(14)?,
                })
            },
        )?)
    }

    pub fn set_settings(&self, s: &Settings) -> Result<()> {
        self.conn.execute(
            "UPDATE settings SET appearance = ?1, show_in_dock = ?2, panel_shortcut = ?3, \
             new_tunnels_reconnect = ?4, suggest_port = ?5, longest_wait = ?6, \
             notify_stopped = ?7, notify_back = ?8, notify_sound = ?9, \
             keep_history = ?10, notify_wifi = ?11, lock = ?12, \
             lock_after = ?13, lock_on_sleep = ?14, lock_keeps_tunnels = ?15 WHERE id = 1",
            params![
                s.appearance.as_str(),
                s.show_in_dock,
                s.panel_shortcut,
                s.new_tunnels_reconnect,
                s.suggest_port,
                s.longest_wait.as_secs() as i64,
                s.notify_stopped,
                s.notify_back,
                s.notify_sound,
                s.keep_history,
                s.notify_wifi,
                s.lock,
                s.lock_after,
                s.lock_on_sleep,
                s.lock_keeps_tunnels,
            ],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_database_has_the_defaults() {
        let db = Db::open_memory().unwrap();
        assert_eq!(db.settings().unwrap(), Settings::default());
    }

    #[test]
    fn every_setting_is_saved() {
        let db = Db::open_memory().unwrap();
        let s = Settings {
            appearance: Appearance::Dark,
            show_in_dock: true,
            panel_shortcut: String::new(),
            new_tunnels_reconnect: false,
            suggest_port: false,
            longest_wait: Duration::from_secs(900),
            notify_stopped: false,
            notify_back: false,
            notify_sound: true,
            keep_history: 0,
            notify_wifi: true,
            lock: true,
            lock_after: 5,
            lock_on_sleep: false,
            lock_keeps_tunnels: false,
        };
        db.set_settings(&s).unwrap();
        assert_eq!(db.settings().unwrap(), s);
    }
}
