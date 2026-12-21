//! The single-row `settings` table.

use anyhow::Result;
use rusqlite::{OptionalExtension, params};

use super::Db;
use crate::model::TunnelSettings;

impl Db {
    pub fn tunnel_settings(&self) -> Result<TunnelSettings> {
        Ok(self
            .conn
            .query_row(
                "SELECT tunnels_auto_start, tunnels_reconnect FROM settings WHERE id = 1",
                [],
                |r| {
                    Ok(TunnelSettings {
                        auto_start: r.get(0)?,
                        reconnect: r.get(1)?,
                    })
                },
            )
            .optional()?
            .unwrap_or_default())
    }

    pub fn set_tunnel_settings(&self, s: TunnelSettings) -> Result<()> {
        self.conn.execute(
            "UPDATE settings SET tunnels_auto_start = ?1, tunnels_reconnect = ?2 WHERE id = 1",
            params![s.auto_start, s.reconnect],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::db::Db;
    use crate::model::TunnelSettings;

    #[test]
    fn default_to_on_and_save() {
        let db = Db::open_memory().unwrap();
        assert_eq!(db.tunnel_settings().unwrap(), TunnelSettings::default());
        let off = TunnelSettings {
            auto_start: false,
            reconnect: true,
        };
        db.set_tunnel_settings(off).unwrap();
        assert_eq!(db.tunnel_settings().unwrap(), off);
    }
}
