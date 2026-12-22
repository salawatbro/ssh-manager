//! The `usage` table: how much each tunnel carried, day by day.

use anyhow::Result;
use rusqlite::params;

use super::Db;
use crate::model::TunnelId;

/// Days are kept this long; only the last ones are ever shown.
const KEEP_DAYS: usize = 60;

/// Today on this Mac's clock and in its time zone, as `20261222`.
pub fn today() -> i64 {
    let now = super::now() as libc::time_t;
    // SAFETY: `tm` is plain data, and localtime_r only writes to it.
    let tm = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&now, &mut tm);
        tm
    };
    i64::from(tm.tm_year + 1900) * 10_000 + i64::from(tm.tm_mon + 1) * 100 + i64::from(tm.tm_mday)
}

impl Db {
    /// What each tunnel carried on a day.
    pub fn usage(&self, day: i64) -> Result<Vec<(TunnelId, u64)>> {
        let mut st = self
            .conn
            .prepare_cached("SELECT tunnel_id, bytes FROM usage WHERE day = ?1")?;
        let rows = st.query_map([day], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as u64)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Adds to a day's counts and forgets days too old to show. A tunnel
    /// deleted meanwhile is skipped.
    pub fn add_usage(&self, day: i64, carried: &[(TunnelId, u64)]) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        for (id, bytes) in carried {
            tx.execute(
                "INSERT INTO usage (tunnel_id, day, bytes) \
                 SELECT id, ?2, ?3 FROM tunnels WHERE id = ?1 \
                 ON CONFLICT (tunnel_id, day) DO UPDATE SET bytes = bytes + excluded.bytes",
                params![id, day, *bytes as i64],
            )?;
        }
        tx.execute(
            "DELETE FROM usage WHERE day NOT IN \
             (SELECT DISTINCT day FROM usage ORDER BY day DESC LIMIT ?1)",
            [KEEP_DAYS as i64],
        )?;
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::fixtures::{server, tunnel};

    #[test]
    fn adds_up_by_day() {
        let db = Db::open_memory().unwrap();
        let sid = db.create_server(&server("db")).unwrap();
        let id = db.create_tunnel(&tunnel("pg", sid)).unwrap();
        db.add_usage(20261221, &[(id, 5)]).unwrap();
        db.add_usage(20261222, &[(id, 10), (TunnelId(99), 1)])
            .unwrap();
        db.add_usage(20261222, &[(id, 7)]).unwrap();
        assert_eq!(db.usage(20261222).unwrap(), [(id, 17)]);
        assert_eq!(db.usage(20261221).unwrap(), [(id, 5)]);
        db.delete_tunnel(id).unwrap();
        assert!(db.usage(20261222).unwrap().is_empty());
    }

    #[test]
    fn old_days_are_forgotten() {
        let db = Db::open_memory().unwrap();
        let sid = db.create_server(&server("db")).unwrap();
        let id = db.create_tunnel(&tunnel("pg", sid)).unwrap();
        for day in 0..(KEEP_DAYS as i64 + 5) {
            db.add_usage(day, &[(id, 1)]).unwrap();
        }
        assert!(db.usage(4).unwrap().is_empty());
        assert!(!db.usage(5).unwrap().is_empty());
    }

    #[test]
    fn today_is_a_date() {
        let d = today();
        assert!(
            d > 20260101 && (1..=12).contains(&(d / 100 % 100)) && (1..=31).contains(&(d % 100))
        );
    }
}
