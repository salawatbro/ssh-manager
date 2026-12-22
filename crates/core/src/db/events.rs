//! The `events` table: each tunnel's history.

use anyhow::Result;
use rusqlite::{Row, params};

use super::Db;
use crate::model::{EventKind, TunnelEvent, TunnelId};

impl Db {
    /// Adds to a tunnel's history. A tunnel deleted meanwhile is skipped.
    pub fn add_event(&self, id: TunnelId, e: &TunnelEvent) -> Result<()> {
        self.conn.execute(
            "INSERT INTO events (tunnel_id, at, kind, detail) \
             SELECT id, ?2, ?3, ?4 FROM tunnels WHERE id = ?1",
            params![id, e.at, e.kind.as_str(), e.detail],
        )?;
        Ok(())
    }

    /// A tunnel's history since a moment, newest first, at most `limit`.
    pub fn events(&self, id: TunnelId, since: i64, limit: u32) -> Result<Vec<TunnelEvent>> {
        let mut st = self.conn.prepare_cached(
            "SELECT at, kind, detail FROM events WHERE tunnel_id = ?1 AND at >= ?2 \
             ORDER BY at DESC, id DESC LIMIT ?3",
        )?;
        let rows = st.query_map(params![id, since, limit], event_row)?;
        // A kind this build does not know is left out.
        let known = rows.filter_map(Result::transpose);
        Ok(known.collect::<rusqlite::Result<_>>()?)
    }

    pub fn clear_events(&self, id: TunnelId) -> Result<()> {
        self.conn
            .execute("DELETE FROM events WHERE tunnel_id = ?1", [id])?;
        Ok(())
    }

    /// Forgets every tunnel's history before a moment.
    pub fn forget_events(&self, before: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM events WHERE at < ?1", [before])?;
        Ok(())
    }
}

fn event_row(r: &Row) -> rusqlite::Result<Option<TunnelEvent>> {
    let kind: String = r.get(1)?;
    let Some(kind) = EventKind::parse(&kind) else {
        return Ok(None);
    };
    Ok(Some(TunnelEvent {
        at: r.get(0)?,
        kind,
        detail: r.get(2)?,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::fixtures::{server, tunnel};

    fn event(at: i64, kind: EventKind) -> TunnelEvent {
        TunnelEvent {
            at,
            kind,
            detail: String::new(),
        }
    }

    #[test]
    fn a_history_reads_newest_first() {
        let db = Db::open_memory().unwrap();
        let sid = db.create_server(&server("db")).unwrap();
        let pg = db.create_tunnel(&tunnel("pg", sid)).unwrap();
        let web = db.create_tunnel(&tunnel("web", sid)).unwrap();
        let (up, lost) = (
            event(10, EventKind::Connected),
            event(20, EventKind::ConnectionLost),
        );
        // Written late, with the time it happened.
        db.add_event(pg, &lost).unwrap();
        db.add_event(pg, &up).unwrap();
        db.add_event(web, &up).unwrap();
        db.add_event(TunnelId(99), &up).unwrap();
        assert_eq!(db.events(pg, 0, 100).unwrap(), [lost.clone(), up.clone()]);
        assert_eq!(db.events(pg, 0, 1).unwrap(), std::slice::from_ref(&lost));
        assert_eq!(db.events(pg, 15, 100).unwrap(), [lost]);

        db.conn
            .execute("UPDATE events SET kind = 'new' WHERE at = 20", [])
            .unwrap();
        assert_eq!(db.events(pg, 0, 100).unwrap(), std::slice::from_ref(&up));

        db.forget_events(15).unwrap();
        assert!(db.events(web, 0, 100).unwrap().is_empty());
        db.add_event(web, &up).unwrap();
        db.clear_events(pg).unwrap();
        assert_eq!(db.events(web, 0, 100).unwrap().len(), 1);
        db.delete_tunnel(web).unwrap();
        assert!(db.events(web, 0, 100).unwrap().is_empty());
    }
}
