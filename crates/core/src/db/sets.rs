//! The `sets` table, and `set_tunnels`, which says what is in each.

use std::collections::HashMap;

use anyhow::Result;
use rusqlite::params;

use super::sql::friendly;
use super::{Db, now};
use crate::model::{SetId, TunnelId, TunnelSet};

impl Db {
    /// Every set, in the order they were made.
    pub fn sets(&self) -> Result<Vec<TunnelSet>> {
        let mut inside: HashMap<SetId, Vec<TunnelId>> = HashMap::new();
        let mut st = self
            .conn
            .prepare_cached("SELECT set_id, tunnel_id FROM set_tunnels ORDER BY tunnel_id")?;
        for row in st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))? {
            let (set, tunnel) = row?;
            inside.entry(set).or_default().push(tunnel);
        }
        let mut st = self.conn.prepare_cached(
            "SELECT id, name, shortcut, in_menu_bar, turns_others_off FROM sets ORDER BY id",
        )?;
        let rows = st.query_map([], |r| {
            let id = r.get(0)?;
            Ok(TunnelSet {
                id,
                name: r.get(1)?,
                shortcut: r.get(2)?,
                in_menu_bar: r.get(3)?,
                turns_others_off: r.get(4)?,
                tunnels: inside.remove(&id).unwrap_or_default(),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Saves a set, a new one when its id is `NEW`, and returns its id.
    pub fn save_set(&self, s: &TunnelSet) -> Result<SetId> {
        s.validate()?;
        let tx = self.conn.unchecked_transaction()?;
        let id = if s.id.is_new() {
            tx.execute(
                "INSERT INTO sets (name, shortcut, in_menu_bar, turns_others_off, created_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![s.name, s.shortcut, s.in_menu_bar, s.turns_others_off, now()],
            )
            .map_err(|e| friendly(e, "set", &s.name))?;
            SetId(tx.last_insert_rowid())
        } else {
            tx.execute(
                "UPDATE sets SET name = ?2, shortcut = ?3, in_menu_bar = ?4, \
                 turns_others_off = ?5 WHERE id = ?1",
                params![s.id, s.name, s.shortcut, s.in_menu_bar, s.turns_others_off],
            )
            .map_err(|e| friendly(e, "set", &s.name))?;
            tx.execute("DELETE FROM set_tunnels WHERE set_id = ?1", [s.id])?;
            s.id
        };
        {
            let mut add = tx.prepare_cached(
                "INSERT OR IGNORE INTO set_tunnels (set_id, tunnel_id) VALUES (?1, ?2)",
            )?;
            for t in &s.tunnels {
                add.execute(params![id, t])?;
            }
        }
        tx.commit()?;
        Ok(id)
    }

    /// Deletes a set; its tunnels stay.
    pub fn delete_set(&self, id: SetId) -> Result<()> {
        self.conn.execute("DELETE FROM sets WHERE id = ?1", [id])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::fixtures::{server, tunnel};

    #[test]
    fn sets_keep_their_tunnels() {
        let db = Db::open_memory().unwrap();
        let sid = db.create_server(&server("db")).unwrap();
        let pg = db.create_tunnel(&tunnel("pg", sid)).unwrap();
        let web = db.create_tunnel(&tunnel("web", sid)).unwrap();
        let mut debug = TunnelSet {
            id: SetId::NEW,
            name: "Debug".into(),
            shortcut: "alt-cmd-1".into(),
            in_menu_bar: true,
            turns_others_off: false,
            tunnels: vec![pg, web],
        };
        debug.id = db.save_set(&debug).unwrap();
        assert_eq!(db.sets().unwrap(), [debug.clone()]);

        debug.tunnels = vec![web];
        debug.turns_others_off = true;
        assert_eq!(db.save_set(&debug).unwrap(), debug.id);
        let other = TunnelSet {
            id: SetId::NEW,
            name: "All".into(),
            tunnels: vec![pg, web],
            ..debug.clone()
        };
        db.save_set(&other).unwrap();
        assert_eq!(db.sets().unwrap()[0], debug);

        // A removed tunnel leaves its sets; a removed set leaves its tunnels.
        db.delete_tunnel(web).unwrap();
        let left: Vec<_> = db.sets().unwrap().into_iter().map(|s| s.tunnels).collect();
        assert_eq!(left, [vec![], vec![pg]]);
        db.delete_set(debug.id).unwrap();
        assert_eq!(db.sets().unwrap().len(), 1);
        assert_eq!(db.tunnels().unwrap().len(), 1);
    }

    #[test]
    fn names_are_needed_and_unique() {
        let db = Db::open_memory().unwrap();
        let named = |name: &str| TunnelSet {
            id: SetId::NEW,
            name: name.into(),
            shortcut: String::new(),
            in_menu_bar: true,
            turns_others_off: false,
            tunnels: vec![],
        };
        assert!(db.save_set(&named("  ")).is_err());
        db.save_set(&named("Debug")).unwrap();
        let err = db.save_set(&named("Debug")).unwrap_err().to_string();
        assert_eq!(err, "A set named \"Debug\" already exists.");
    }
}
