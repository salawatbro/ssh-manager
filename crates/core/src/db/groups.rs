//! The `groups` table.

use anyhow::Result;
use rusqlite::{Row, params};

use super::sql::friendly;
use super::{Db, now};
use crate::model::{Group, GroupId};

impl Db {
    /// Every group, in the order they were made.
    pub fn groups(&self) -> Result<Vec<Group>> {
        let mut st = self
            .conn
            .prepare_cached("SELECT id, name FROM groups ORDER BY id")?;
        let rows = st.query_map([], group_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Saves a new group and returns its id (`g.id` is ignored).
    pub fn create_group(&self, g: &Group) -> Result<GroupId> {
        g.validate()?;
        self.conn
            .execute(
                "INSERT INTO groups (name, created_at) VALUES (?1, ?2)",
                params![g.name, now()],
            )
            .map_err(|e| friendly(e, "group", &g.name))?;
        Ok(GroupId(self.conn.last_insert_rowid()))
    }

    pub fn update_group(&self, g: &Group) -> Result<()> {
        g.validate()?;
        self.conn
            .execute(
                "UPDATE groups SET name = ?2 WHERE id = ?1",
                params![g.id, g.name],
            )
            .map_err(|e| friendly(e, "group", &g.name))?;
        Ok(())
    }

    /// Deletes a group; its tunnels stay, ungrouped (ON DELETE SET NULL).
    pub fn delete_group(&self, id: GroupId) -> Result<()> {
        self.conn
            .execute("DELETE FROM groups WHERE id = ?1", [id])?;
        Ok(())
    }
}

fn group_row(r: &Row) -> rusqlite::Result<Group> {
    Ok(Group {
        id: r.get(0)?,
        name: r.get(1)?,
    })
}

#[cfg(test)]
mod tests {
    use crate::db::Db;
    use crate::db::fixtures::{server, tunnel};
    use crate::model::{Group, GroupId};

    fn group(name: &str) -> Group {
        Group {
            id: GroupId::NEW,
            name: name.into(),
        }
    }

    #[test]
    fn round_trips_in_creation_order() {
        let db = Db::open_memory().unwrap();
        let work = db.create_group(&group("Work")).unwrap();
        let personal = db.create_group(&group("Personal")).unwrap();
        let names: Vec<_> = db.groups().unwrap().into_iter().map(|g| g.name).collect();
        assert_eq!(names, ["Work", "Personal"]);
        db.update_group(&Group {
            id: personal,
            name: "Home".into(),
        })
        .unwrap();
        assert_eq!(db.groups().unwrap()[1].name, "Home");
        let err = db.create_group(&group("Work")).unwrap_err().to_string();
        assert!(err.contains("already exists"), "{err}");
        assert!(db.create_group(&group(" ")).is_err());
        let _ = work;
    }

    #[test]
    fn deleting_a_group_keeps_its_tunnels() {
        let db = Db::open_memory().unwrap();
        let gid = db.create_group(&group("Work")).unwrap();
        let sid = db.create_server(&server("db")).unwrap();
        let mut t = tunnel("pg", sid);
        t.group_id = Some(gid);
        let tid = db.create_tunnel(&t).unwrap();
        assert_eq!(db.tunnel(tid).unwrap().unwrap().group_id, Some(gid));
        db.delete_group(gid).unwrap();
        assert_eq!(db.tunnel(tid).unwrap().unwrap().group_id, None);
    }
}
