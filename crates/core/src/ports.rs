//! Local ports: whether one is free, and the next free one after it (for
//! "Port 8080 is busy, use 8081").

use std::net::TcpListener;

/// How far past a busy port [`next_free`] looks.
const SEARCH: u16 = 100;

/// Whether a listener could bind `addr:port` right now.
pub fn is_free(addr: &str, port: u16) -> bool {
    port != 0 && TcpListener::bind((addr, port)).is_ok()
}

/// The first free port after `busy`, within the next hundred.
pub fn next_free(addr: &str, busy: u16) -> Option<u16> {
    (busy.saturating_add(1)..=u16::MAX)
        .take(usize::from(SEARCH))
        .find(|&p| is_free(addr, p))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_next_free_port() {
        let held = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = held.local_addr().unwrap().port();
        assert!(!is_free("127.0.0.1", port));
        let next = next_free("127.0.0.1", port).unwrap();
        assert!(next > port && is_free("127.0.0.1", next));
        assert!(!is_free("127.0.0.1", 0));
    }
}
