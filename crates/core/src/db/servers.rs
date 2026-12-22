//! The `servers` table.

use anyhow::{Result, bail};
use rusqlite::{OptionalExtension, Row, params};

use super::sql::{bad_value, color, friendly, icon, port};
use super::{Db, now};
use crate::model::{AuthType, Server, ServerId};

/// The columns `server_row` reads, in its order.
macro_rules! columns {
    () => {
        "id, name, host, port, user, auth, key_path, jump_id, icon, color"
    };
}

impl Db {
    pub fn servers(&self) -> Result<Vec<Server>> {
        let mut st = self.conn.prepare_cached(concat!(
            "SELECT ",
            columns!(),
            " FROM servers ORDER BY name COLLATE NOCASE"
        ))?;
        let rows = st.query_map([], server_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn server(&self, id: ServerId) -> Result<Option<Server>> {
        let mut st = self.conn.prepare_cached(concat!(
            "SELECT ",
            columns!(),
            " FROM servers WHERE id = ?1"
        ))?;
        Ok(st.query_row([id], server_row).optional()?)
    }

    /// Saves a new server and returns its id (`s.id` is ignored).
    pub fn create_server(&self, s: &Server) -> Result<ServerId> {
        s.validate()?;
        self.conn
            .execute(
                "INSERT INTO servers (name, host, port, user, auth, key_path, jump_id, icon, \
                 color, created_at, updated_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10)",
                params![
                    s.name,
                    s.host,
                    s.port,
                    s.user,
                    s.auth_type.as_str(),
                    s.key_path,
                    s.jump_id,
                    s.icon.as_str(),
                    s.color.as_str(),
                    now()
                ],
            )
            .map_err(|e| friendly(e, "server", &s.name))?;
        Ok(ServerId(self.conn.last_insert_rowid()))
    }

    /// Saves new servers together: all of them or none. Each comes with its
    /// jump host's place among those before it, if that is new too.
    pub fn create_servers(&self, servers: &[(Server, Option<usize>)]) -> Result<Vec<ServerId>> {
        let tx = self.conn.unchecked_transaction()?;
        let mut ids: Vec<ServerId> = Vec::with_capacity(servers.len());
        for (s, through) in servers {
            let jump_id = through.map(|i| ids[i]).or(s.jump_id);
            ids.push(self.create_server(&Server {
                jump_id,
                ..s.clone()
            })?);
        }
        tx.commit()?;
        Ok(ids)
    }

    pub fn update_server(&self, s: &Server) -> Result<()> {
        s.validate()?;
        self.conn
            .execute(
                "UPDATE servers SET name=?2, host=?3, port=?4, user=?5, auth=?6, key_path=?7, \
                 jump_id=?8, icon=?9, color=?10, updated_at=?11 WHERE id=?1",
                params![
                    s.id,
                    s.name,
                    s.host,
                    s.port,
                    s.user,
                    s.auth_type.as_str(),
                    s.key_path,
                    s.jump_id,
                    s.icon.as_str(),
                    s.color.as_str(),
                    now()
                ],
            )
            .map_err(|e| friendly(e, "server", &s.name))?;
        Ok(())
    }

    /// Deletes a server and its tunnels (ON DELETE CASCADE). A server still
    /// used as a jump host is refused (ON DELETE RESTRICT, checked first for
    /// a clear message).
    pub fn delete_server(&self, id: ServerId) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        let used: i64 = tx.query_row(
            "SELECT COUNT(*) FROM servers WHERE jump_id = ?1",
            [id],
            |r| r.get(0),
        )?;
        if used > 0 {
            bail!("Another server uses this one as its jump host.");
        }
        tx.execute("DELETE FROM servers WHERE id = ?1", [id])?;
        tx.commit()?;
        Ok(())
    }
}

fn server_row(r: &Row) -> rusqlite::Result<Server> {
    let auth: String = r.get(5)?;
    Ok(Server {
        id: r.get(0)?,
        name: r.get(1)?,
        host: r.get(2)?,
        port: port(r, 3)?,
        user: r.get(4)?,
        auth_type: AuthType::parse(&auth).ok_or_else(|| bad_value(5, "auth method", auth))?,
        key_path: r.get(6)?,
        jump_id: r.get(7)?,
        icon: icon(r, 8, Server::DEFAULT_ICON)?,
        color: color(r, 9, Server::DEFAULT_COLOR)?,
    })
}

#[cfg(test)]
mod tests {
    use crate::db::Db;
    use crate::db::fixtures::{server, tunnel};
    use crate::model::{AuthType, Server, ServerId};

    #[test]
    fn round_trips() {
        let db = Db::open_memory().unwrap();
        let id = db.create_server(&server("db")).unwrap();
        let mut s = Server { id, ..server("db") };
        assert_eq!(db.servers().unwrap(), vec![s.clone()]);
        s.auth_type = AuthType::Key;
        s.key_path = "/k".into();
        db.update_server(&s).unwrap();
        assert_eq!(db.server(id).unwrap().unwrap(), s);
        assert_eq!(db.server(ServerId(99)).unwrap(), None);
    }

    #[test]
    fn ids_count_up_and_are_never_reused() {
        let db = Db::open_memory().unwrap();
        let a = db.create_server(&server("a")).unwrap();
        let b = db.create_server(&server("b")).unwrap();
        assert_eq!((a, b), (ServerId(1), ServerId(2)));
        // Deleting the newest server must not free its id: it names the
        // server's Keychain items.
        db.delete_server(b).unwrap();
        assert_eq!(db.create_server(&server("c")).unwrap(), ServerId(3));
    }

    #[test]
    fn new_servers_are_saved_together_or_not_at_all() {
        let db = Db::open_memory().unwrap();
        let ids = db
            .create_servers(&[(server("gate"), None), (server("db"), Some(0))])
            .unwrap();
        assert_eq!(db.server(ids[1]).unwrap().unwrap().jump_id, Some(ids[0]));
        let clash = [(server("new"), None), (server("db"), None)];
        assert!(db.create_servers(&clash).is_err());
        assert_eq!(db.servers().unwrap().len(), 2, "\"new\" was not kept");
    }

    #[test]
    fn names_are_unique() {
        let db = Db::open_memory().unwrap();
        db.create_server(&server("db")).unwrap();
        let err = db.create_server(&server("db")).unwrap_err().to_string();
        assert!(err.contains("already exists"), "{err}");
    }

    #[test]
    fn deleting_a_server_deletes_its_tunnels() {
        let db = Db::open_memory().unwrap();
        let sid = db.create_server(&server("db")).unwrap();
        db.create_tunnel(&tunnel("pg", sid)).unwrap();
        db.delete_server(sid).unwrap();
        assert!(db.tunnels().unwrap().is_empty());
    }

    #[test]
    fn a_jump_host_cannot_be_deleted() {
        let db = Db::open_memory().unwrap();
        let jump = db.create_server(&server("jump")).unwrap();
        db.create_tunnel(&tunnel("pg", jump)).unwrap();
        let mut s = server("behind");
        s.jump_id = Some(jump);
        db.create_server(&s).unwrap();
        assert!(db.delete_server(jump).is_err());
        assert_eq!(db.servers().unwrap().len(), 2);
        assert_eq!(db.tunnels().unwrap().len(), 1);
        // The schema enforces it too, without the check.
        let raw = db.conn.execute("DELETE FROM servers WHERE id = ?1", [jump]);
        assert!(raw.is_err());
    }
}
