//! The schema, as numbered migrations. `PRAGMA user_version` counts the
//! applied ones; opening the database applies the rest, each in its own
//! transaction. An applied migration is never edited: a change is a new file
//! appended to [`MIGRATIONS`]. A database from a newer Zish is refused.

use anyhow::{Context as _, Result, bail};
use rusqlite::Connection;

/// The migrations, in order. Append only.
pub(super) const MIGRATIONS: &[&str] = &[
    include_str!("migrations/0001_init.sql"),
    include_str!("migrations/0002_settings.sql"),
    include_str!("migrations/0003_sets.sql"),
    include_str!("migrations/0004_notifications.sql"),
    include_str!("migrations/0005_history.sql"),
    include_str!("migrations/0006_wifi.sql"),
    include_str!("migrations/0007_lock.sql"),
];

/// Applies the migrations the database does not have yet.
pub(super) fn migrate(conn: &mut Connection) -> Result<()> {
    let applied = version(conn)? as usize;
    if applied > MIGRATIONS.len() {
        bail!("This database was written by a newer Zish (schema {applied}); update Zish.");
    }
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(applied) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)
            .with_context(|| format!("cannot apply database migration {}", i + 1))?;
        tx.pragma_update(None, "user_version", (i + 1) as u32)?;
        tx.commit()?;
    }
    Ok(())
}

fn version(conn: &Connection) -> Result<u32> {
    Ok(conn.query_row("PRAGMA user_version", [], |r| r.get(0))?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;
    use crate::db::fixtures::server;

    #[test]
    fn migrations_apply_once_and_a_newer_schema_is_refused() {
        let dir = std::env::temp_dir().join(format!("zish-db-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("zish.db");
        {
            let db = Db::open(&path).unwrap();
            db.create_server(&server("db")).unwrap();
        }
        {
            let db = Db::open(&path).unwrap();
            assert_eq!(db.servers().unwrap().len(), 1);
            assert_eq!(version(&db.conn).unwrap() as usize, MIGRATIONS.len());
            db.conn
                .pragma_update(None, "user_version", MIGRATIONS.len() as u32 + 1)
                .unwrap();
        }
        let err = Db::open(&path).err().unwrap().to_string();
        assert!(err.contains("newer Zish"), "{err}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_older_database_keeps_its_records() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(MIGRATIONS[0]).unwrap();
        conn.pragma_update(None, "user_version", 1).unwrap();
        conn.execute_batch(
            "INSERT INTO servers (id, name, host, port, user, auth, created_at, updated_at)
                 VALUES (7, 'db', 'db.example.com', 22, 'me', 'agent', 0, 0);
             INSERT INTO tunnels (server_id, name, kind, bind_addr, bind_port, auto_start,
                 created_at, updated_at) VALUES (7, 'pg', 'local', '127.1.1.9', 5432, 1, 0, 0);",
        )
        .unwrap();
        migrate(&mut conn).unwrap();
        let db = Db { conn };
        assert_eq!(db.servers().unwrap()[0].id.0, 7);
        let t = &db.tunnels().unwrap()[0];
        assert_eq!(t.bind_addr, "127.1.1.9");
        assert_eq!(t.turn_on, crate::model::TurnOn::WithMac);
        assert_eq!(db.settings().unwrap(), crate::model::Settings::default());
    }

    #[test]
    fn the_schema_rejects_bad_values() {
        let db = Db::open_memory().unwrap();
        let sid = db.create_server(&server("db")).unwrap();
        let bad = db.conn.execute(
            "INSERT INTO tunnels (server_id, name, kind, bind_addr, bind_port, created_at, \
             updated_at) VALUES (?1, 'x', 'teleport', '127.0.0.1', 1, 0, 0)",
            [sid],
        );
        assert!(bad.is_err());
        let orphan = db.conn.execute(
            "INSERT INTO tunnels (server_id, name, kind, bind_addr, bind_port, created_at, \
             updated_at) VALUES (999, 'y', 'local', '127.0.0.1', 1, 0, 0)",
            [],
        );
        assert!(orphan.is_err(), "foreign keys are on");
    }
}
