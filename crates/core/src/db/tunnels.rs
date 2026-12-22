//! The `tunnels` table.

use anyhow::Result;
use rusqlite::{OptionalExtension, Row, params};

use super::sql::{bad_value, color, friendly, icon, port};
use super::{Db, now};
use crate::model::{Tunnel, TunnelId, TunnelKind};

/// The columns `tunnel_row` reads, in its order.
macro_rules! columns {
    () => {
        "id, server_id, name, kind, bind_addr, bind_port, dest_host, dest_port, \
         auto_start, reconnect, group_id, icon, color"
    };
}

impl Db {
    pub fn tunnels(&self) -> Result<Vec<Tunnel>> {
        let mut st = self.conn.prepare_cached(concat!(
            "SELECT ",
            columns!(),
            " FROM tunnels ORDER BY id"
        ))?;
        let rows = st.query_map([], tunnel_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn tunnel(&self, id: TunnelId) -> Result<Option<Tunnel>> {
        let mut st = self.conn.prepare_cached(concat!(
            "SELECT ",
            columns!(),
            " FROM tunnels WHERE id = ?1"
        ))?;
        Ok(st.query_row([id], tunnel_row).optional()?)
    }

    /// Saves a new tunnel and returns its id (`t.id` is ignored).
    pub fn create_tunnel(&self, t: &Tunnel) -> Result<TunnelId> {
        t.validate()?;
        self.conn
            .execute(
                "INSERT INTO tunnels (server_id, name, kind, bind_addr, bind_port, dest_host, \
                 dest_port, auto_start, reconnect, group_id, icon, color, created_at, \
                 updated_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?13)",
                params![
                    t.server_id,
                    t.name,
                    t.kind.as_str(),
                    t.bind_addr,
                    t.bind_port,
                    t.dest_host,
                    t.dest_port,
                    t.auto_start,
                    t.reconnect,
                    t.group_id,
                    t.icon.as_str(),
                    t.color.as_str(),
                    now()
                ],
            )
            .map_err(|e| friendly(e, "tunnel", &t.name))?;
        Ok(TunnelId(self.conn.last_insert_rowid()))
    }

    pub fn update_tunnel(&self, t: &Tunnel) -> Result<()> {
        t.validate()?;
        self.conn
            .execute(
                "UPDATE tunnels SET server_id=?2, name=?3, kind=?4, bind_addr=?5, bind_port=?6, \
                 dest_host=?7, dest_port=?8, auto_start=?9, reconnect=?10, group_id=?11, \
                 icon=?12, color=?13, updated_at=?14 WHERE id=?1",
                params![
                    t.id,
                    t.server_id,
                    t.name,
                    t.kind.as_str(),
                    t.bind_addr,
                    t.bind_port,
                    t.dest_host,
                    t.dest_port,
                    t.auto_start,
                    t.reconnect,
                    t.group_id,
                    t.icon.as_str(),
                    t.color.as_str(),
                    now()
                ],
            )
            .map_err(|e| friendly(e, "tunnel", &t.name))?;
        Ok(())
    }

    pub fn delete_tunnel(&self, id: TunnelId) -> Result<()> {
        self.conn
            .execute("DELETE FROM tunnels WHERE id = ?1", [id])?;
        Ok(())
    }
}

fn tunnel_row(r: &Row) -> rusqlite::Result<Tunnel> {
    let kind: String = r.get(3)?;
    Ok(Tunnel {
        id: r.get(0)?,
        server_id: r.get(1)?,
        name: r.get(2)?,
        kind: TunnelKind::parse(&kind).ok_or_else(|| bad_value(3, "tunnel kind", kind))?,
        bind_addr: r.get(4)?,
        bind_port: port(r, 5)?,
        dest_host: r.get(6)?,
        dest_port: port(r, 7)?,
        auto_start: r.get(8)?,
        reconnect: r.get(9)?,
        group_id: r.get(10)?,
        icon: icon(r, 11, Tunnel::DEFAULT_ICON)?,
        color: color(r, 12, Tunnel::DEFAULT_COLOR)?,
    })
}

#[cfg(test)]
mod tests {
    use crate::db::Db;
    use crate::db::fixtures::{server, tunnel};
    use crate::model::{Tunnel, TunnelId, TunnelKind};

    #[test]
    fn round_trips() {
        let db = Db::open_memory().unwrap();
        let sid = db.create_server(&server("db")).unwrap();
        let id = db.create_tunnel(&tunnel("pg", sid)).unwrap();
        let mut t = Tunnel {
            id,
            ..tunnel("pg", sid)
        };
        assert_eq!(db.tunnels().unwrap(), vec![t.clone()]);
        t.kind = TunnelKind::Socks;
        t.dest_host.clear();
        t.dest_port = 0;
        db.update_tunnel(&t).unwrap();
        assert_eq!(db.tunnel(id).unwrap().unwrap(), t);
        db.delete_tunnel(id).unwrap();
        assert_eq!(db.tunnel(id).unwrap(), None);
        assert_eq!(db.tunnel(TunnelId(99)).unwrap(), None);
    }

    #[test]
    fn names_are_unique() {
        let db = Db::open_memory().unwrap();
        let sid = db.create_server(&server("db")).unwrap();
        db.create_tunnel(&tunnel("pg", sid)).unwrap();
        let err = db
            .create_tunnel(&tunnel("pg", sid))
            .unwrap_err()
            .to_string();
        assert!(err.contains("already exists"), "{err}");
    }
}
