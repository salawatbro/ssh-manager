//! How numbers read in the interface: sizes, speeds and how long a tunnel
//! has been on. Decimal units, as macOS uses (1 KB = 1000 bytes).

use std::time::Duration;

use zish_core::clock;

use crate::state::Rate;

const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];

/// `1.8 GB`, `12 KB`, `512 B`.
pub fn bytes(n: u64) -> String {
    let mut v = n as f64;
    let mut unit = 0;
    while v >= 1000.0 && unit + 1 < UNITS.len() {
        v /= 1000.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{n} B")
    } else if v < 10.0 {
        format!("{v:.1} {}", UNITS[unit])
    } else {
        format!("{v:.0} {}", UNITS[unit])
    }
}

/// `1.2 MB/s`, or `None` while (almost) nothing moves: the UI says "idle".
pub fn rate(bytes_per_sec: f64) -> Option<String> {
    (bytes_per_sec >= 1.0).then(|| format!("{}/s", bytes(bytes_per_sec.round() as u64)))
}

/// The speed to show for a tunnel: the direction that moves more, as
/// `↓ 1.2 MB/s` or `↑ 88 KB/s`; `None` while idle.
pub fn flow(r: Rate) -> Option<String> {
    let (arrow, speed) = if r.up > r.down {
        ('↑', r.up)
    } else {
        ('↓', r.down)
    };
    rate(speed).map(|s| format!("{arrow} {s}"))
}

/// `2 h 14 min`, `5 min`, `under a minute`, `3 d 4 h`.
pub fn uptime(d: Duration) -> String {
    let mins = d.as_secs() / 60;
    let (days, hours, mins) = (mins / 1440, mins / 60 % 24, mins % 60);
    match (days, hours, mins) {
        (0, 0, 0) => "under a minute".into(),
        (0, 0, m) => format!("{m} min"),
        (0, h, 0) => format!("{h} h"),
        (0, h, m) => format!("{h} h {m} min"),
        (d, h, _) => format!("{d} d {h} h"),
    }
}

/// `08:30`.
pub fn time(at: i64) -> String {
    let t = clock::local(at);
    format!("{:02}:{:02}", t.hour, t.minute)
}

/// `Today`, `Yesterday`, `Friday 18 December`, and the year if it is not
/// this one.
pub fn day(at: i64, now: i64) -> String {
    const DAYS: [&str; 7] = [
        "Sunday",
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
    ];
    let (t, today) = (clock::local(at), clock::local(now));
    if t.date() == today.date() {
        return "Today".into();
    }
    if t.date() == clock::day_before(now) {
        return "Yesterday".into();
    }
    let name = format!("{} {} {}", DAYS[t.weekday as usize], t.day, month(t));
    if t.year == today.year {
        name
    } else {
        format!("{name} {}", t.year)
    }
}

/// When something happened, in a word: `08:30` today, else the day
/// (`Yesterday`, `18 Dec`).
pub fn when(at: i64, now: i64) -> String {
    let t = clock::local(at);
    if t.date() == clock::local(now).date() {
        time(at)
    } else if t.date() == clock::day_before(now) {
        "Yesterday".into()
    } else {
        format!("{} {}", t.day, &month(t)[..3])
    }
}

fn month(t: clock::Local) -> &'static str {
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    MONTHS[t.month as usize - 1]
}

/// `localhost:5432`: how a tunnel's local end is opened. A tunnel bound to
/// the loopback address reads as `localhost`.
pub fn local_address(bind_addr: &str, port: u16) -> String {
    let host = match bind_addr {
        "127.0.0.1" | "::1" | "localhost" => "localhost",
        "0.0.0.0" | "::" => "any address",
        other => other,
    };
    format!("{host}:{port}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        assert_eq!(bytes(512), "512 B");
        assert_eq!(bytes(12_345), "12 KB");
        assert_eq!(bytes(1_234_567), "1.2 MB");
        assert_eq!(bytes(1_800_000_000), "1.8 GB");
    }

    #[test]
    fn rates() {
        assert_eq!(rate(0.2), None);
        assert_eq!(rate(1_200_000.0).as_deref(), Some("1.2 MB/s"));
    }

    #[test]
    fn flows() {
        let r = |down, up| flow(Rate { down, up });
        assert_eq!(r(1_200_000.0, 10.0).as_deref(), Some("↓ 1.2 MB/s"));
        assert_eq!(r(10.0, 88_000.0).as_deref(), Some("↑ 88 KB/s"));
        assert_eq!(r(0.0, 0.0), None);
    }

    #[test]
    fn uptimes() {
        assert_eq!(uptime(Duration::from_secs(30)), "under a minute");
        assert_eq!(uptime(Duration::from_secs(5 * 60 + 9)), "5 min");
        assert_eq!(uptime(Duration::from_secs(2 * 3600)), "2 h");
        assert_eq!(
            uptime(Duration::from_secs(2 * 3600 + 14 * 60)),
            "2 h 14 min"
        );
        assert_eq!(uptime(Duration::from_secs(3 * 86400 + 4 * 3600)), "3 d 4 h");
    }

    #[test]
    fn days_are_named() {
        // Around noon UTC on Tuesday 22 December 2026.
        let now = 1_797_940_800;
        let ago = |days: i64| now - days * 86_400;
        assert_eq!(day(now, now), "Today");
        assert_eq!(when(now, now), time(now));
        assert_eq!(day(ago(1), now), "Yesterday");
        assert_eq!(when(ago(1), now), "Yesterday");
        let t = clock::local(ago(4));
        assert!(day(ago(4), now).ends_with(&format!(" {} December", t.day)));
        assert_eq!(when(ago(4), now), format!("{} Dec", t.day));
        assert!(day(ago(365), now).ends_with(" December 2025"));
        assert_eq!(time(now).len(), 5);
    }

    #[test]
    fn local_addresses() {
        assert_eq!(local_address("127.0.0.1", 5432), "localhost:5432");
        assert_eq!(local_address("0.0.0.0", 1080), "any address:1080");
    }
}
