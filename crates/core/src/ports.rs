//! Local ports: whether one is free, and the next free one after it (for
//! "Port 8080 is busy, use 8081").

use std::io::ErrorKind;
use std::net::TcpListener;

/// How far past a busy port [`next_free`] looks.
const SEARCH: u16 = 100;

/// What binding a port tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortState {
    Free,
    Busy,
    /// This Mac has no such address, so all its ports are out of reach.
    NoAddress,
}

/// Tries whether a listener could bind `addr:port` right now.
pub fn check(addr: &str, port: u16) -> PortState {
    match TcpListener::bind((addr, port)) {
        _ if port == 0 => PortState::Busy,
        Ok(_) => PortState::Free,
        Err(e) if e.kind() == ErrorKind::AddrNotAvailable => PortState::NoAddress,
        Err(_) => PortState::Busy,
    }
}

pub fn is_free(addr: &str, port: u16) -> bool {
    check(addr, port) == PortState::Free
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
        // A documentation address: never this Mac's.
        assert_eq!(check("192.0.2.1", 5432), PortState::NoAddress);
    }
}
