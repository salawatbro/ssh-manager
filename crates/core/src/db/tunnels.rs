//! The `tunnels` table.

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, Row, params};

use super::sql::{bad_value, color, friendly, icon, port};
use super::{Db, now};
use crate::model::{Tunnel, TunnelId, TunnelKind, TurnOn, WifiRule};

/// The columns `tunnel_row` reads, in its order.
macro_rules! columns {
    () => {
        "id, server_id, name, kind, bind_addr, bind_port, dest_host, dest_port, \
         turn_on, reconnect, group_id, icon, color"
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
        let mut tunnels: Vec<Tunnel> = rows.collect::<rusqlite::Result<_>>()?;
        tunnels.iter_mut().try_for_each(|t| self.read_networks(t))?;
        Ok(tunnels)
    }

    pub fn tunnel(&self, id: TunnelId) -> Result<Option<Tunnel>> {
        let mut st = self.conn.prepare_cached(concat!(
            "SELECT ",
            columns!(),
            " FROM tunnels WHERE id = ?1"
        ))?;
        let mut found = st.query_row([id], tunnel_row).optional()?;
        found.iter_mut().try_for_each(|t| self.read_networks(t))?;
        Ok(found)
    }

    /// Saves a new tunnel and returns its id (`t.id` is ignored).
    pub fn create_tunnel(&self, t: &Tunnel) -> Result<TunnelId> {
        t.validate()?;
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO tunnels (server_id, name, kind, bind_addr, bind_port, dest_host, \
                 dest_port, turn_on, reconnect, group_id, icon, color, created_at, \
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
                turn_on_name(&t.turn_on),
                t.reconnect,
                t.group_id,
                t.icon.as_str(),
                t.color.as_str(),
                now()
            ],
        )
        .map_err(|e| friendly(e, "tunnel", &t.name))?;
        let id = TunnelId(tx.last_insert_rowid());
        write_networks(&tx, id, &t.turn_on)?;
        tx.commit()?;
        Ok(id)
    }

    pub fn update_tunnel(&self, t: &Tunnel) -> Result<()> {
        t.validate()?;
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "UPDATE tunnels SET server_id=?2, name=?3, kind=?4, bind_addr=?5, bind_port=?6, \
                 dest_host=?7, dest_port=?8, turn_on=?9, reconnect=?10, group_id=?11, \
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
                turn_on_name(&t.turn_on),
                t.reconnect,
                t.group_id,
                t.icon.as_str(),
                t.color.as_str(),
                now()
            ],
        )
        .map_err(|e| friendly(e, "tunnel", &t.name))?;
        write_networks(&tx, t.id, &t.turn_on)?;
        tx.commit()?;
        Ok(())
    }

    /// Fills in the networks of a tunnel's Wi-Fi rule.
    fn read_networks(&self, t: &mut Tunnel) -> Result<()> {
        if let TurnOn::ByWifi(rule) = &mut t.turn_on {
            let mut st = self.conn.prepare_cached(
                "SELECT name FROM tunnel_networks WHERE tunnel_id = ?1 ORDER BY name",
            )?;
            let names = st.query_map([t.id], |r| r.get(0))?;
            rule.networks = names.collect::<rusqlite::Result<_>>()?;
        }
        Ok(())
    }

    pub fn delete_tunnel(&self, id: TunnelId) -> Result<()> {
        self.conn
            .execute("DELETE FROM tunnels WHERE id = ?1", [id])?;
        Ok(())
    }
}

fn write_networks(conn: &Connection, id: TunnelId, turn_on: &TurnOn) -> Result<()> {
    conn.execute("DELETE FROM tunnel_networks WHERE tunnel_id = ?1", [id])?;
    if let TurnOn::ByWifi(rule) = turn_on {
        for name in &rule.networks {
            conn.execute(
                "INSERT OR IGNORE INTO tunnel_networks (tunnel_id, name) VALUES (?1, ?2)",
                params![id, name],
            )?;
        }
    }
    Ok(())
}

/// The stored form of [`TurnOn`]; a rule's networks are stored apart.
fn turn_on_name(t: &TurnOn) -> &'static str {
    match t {
        TurnOn::Manually => "manually",
        TurnOn::WithMac => "with_mac",
        TurnOn::ByWifi(WifiRule { except: false, .. }) => "only_on",
        TurnOn::ByWifi(WifiRule { except: true, .. }) => "except_on",
    }
}

fn turn_on(r: &Row, col: usize) -> rusqlite::Result<TurnOn> {
    let v: String = r.get(col)?;
    let rule = |except| {
        TurnOn::ByWifi(WifiRule {
            except,
            networks: Vec::new(),
        })
    };
    Ok(match v.as_str() {
        "manually" => TurnOn::Manually,
        "with_mac" => TurnOn::WithMac,
        "only_on" => rule(false),
        "except_on" => rule(true),
        _ => return Err(bad_value(col, "way to turn on", v)),
    })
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
        turn_on: turn_on(r, 8)?,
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
    use crate::model::{Tunnel, TunnelId, TunnelKind, TurnOn, WifiRule};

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

    #[test]
    fn wifi_rules_keep_their_networks() {
        let db = Db::open_memory().unwrap();
        let sid = db.create_server(&server("db")).unwrap();
        let rule = |except, networks: &[&str]| {
            TurnOn::ByWifi(WifiRule {
                except,
                networks: networks.iter().map(|n| n.to_string()).collect(),
            })
        };
        let mut t = tunnel("pg", sid);
        t.turn_on = rule(false, &["Home", "Office"]);
        t.id = db.create_tunnel(&t).unwrap();
        assert_eq!(db.tunnel(t.id).unwrap().unwrap(), t);
        t.turn_on = rule(true, &["Cafe"]);
        db.update_tunnel(&t).unwrap();
        assert_eq!(db.tunnels().unwrap(), std::slice::from_ref(&t));
        t.turn_on = TurnOn::Manually;
        db.update_tunnel(&t).unwrap();
        let left: i64 = db
            .conn
            .query_row("SELECT count(*) FROM tunnel_networks", [], |r| r.get(0))
            .unwrap();
        assert_eq!(left, 0);
    }
}
