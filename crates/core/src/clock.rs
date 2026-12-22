//! Moments (Unix seconds) as this Mac's clock and calendar show them.

use std::time::{SystemTime, UNIX_EPOCH};

/// A moment in the Mac's time zone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Local {
    pub year: i32,
    /// 1 to 12.
    pub month: u32,
    pub day: u32,
    /// 0 is Sunday.
    pub weekday: u32,
    pub hour: u32,
    pub minute: u32,
}

impl Local {
    /// The day as a number that sorts: `20261222`.
    pub fn date(&self) -> i64 {
        i64::from(self.year) * 10_000 + i64::from(self.month) * 100 + i64::from(self.day)
    }
}

/// Now, in Unix seconds.
pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

pub fn local(at: i64) -> Local {
    let at = at as libc::time_t;
    // SAFETY: `tm` is plain data, and localtime_r only writes to it.
    let tm = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&at, &mut tm);
        tm
    };
    // localtime_r keeps every field in its range.
    let small = |v: libc::c_int| u32::try_from(v).unwrap_or(0);
    Local {
        year: tm.tm_year + 1900,
        month: small(tm.tm_mon + 1),
        day: small(tm.tm_mday),
        weekday: small(tm.tm_wday),
        hour: small(tm.tm_hour),
        minute: small(tm.tm_min),
    }
}

/// The date of the day before a moment's.
pub fn day_before(at: i64) -> i64 {
    // From noon, a day of 23 or 25 hours does no harm.
    let hour = i64::from(local(at).hour);
    local(at - (hour - 12) * 3600 - 86_400).date()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moments_have_a_date() {
        let t = local(now());
        assert!(t.date() > 20260101 && t.date() < 21000101);
        assert!((1..=12).contains(&t.month) && (1..=31).contains(&t.day));
        assert!(t.weekday < 7 && t.hour < 24 && t.minute < 60);
        // 2026-12-22 12:00 UTC is a Tuesday from UTC-12 to UTC+11.
        let noon = local(1_797_940_800);
        assert_eq!((noon.year, noon.month), (2026, 12));
        if noon.day == 22 {
            assert_eq!(noon.weekday, 2);
        }
    }

    #[test]
    fn yesterday_is_the_day_before() {
        for hour in 0..48 {
            let at = 1_797_940_800 + hour * 3600;
            assert_eq!(day_before(at), local(at - 86_400).date());
        }
    }
}
