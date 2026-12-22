//! Whether something answers where a tunnel goes. A tunnel can be up while
//! the database behind it is not.
//!
//! Asking costs the service a connection that says nothing, and some count
//! those against the caller (MySQL blocks a host after `max_connect_errors`
//! of them). So Zish asks once when the tunnel comes up, again while nothing
//! answers, and when the user wants to know; otherwise it goes by how the
//! tunnel's real connections fare.

use std::convert::Infallible;
use std::time::Duration;

use russh::ChannelOpenFailure;
use tokio::net::TcpStream;

use super::status::Traffic;
use crate::model::{Tunnel, TunnelKind};
use crate::ssh::Conn;

/// How long a service may take to answer before it counts as silent.
const PATIENCE: Duration = Duration::from_secs(10);
/// How long to wait before asking a silent one again.
const ASK_AGAIN: Duration = Duration::from_secs(10);

/// What is known about the place a tunnel goes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FarEnd {
    Answers,
    /// Nothing accepts connections there.
    Silent,
    /// The server does not let this login open the connection.
    Forbidden,
}

impl FarEnd {
    /// What a refused connection says; `None` when it was the SSH connection
    /// that failed, which says nothing about the far end.
    pub(super) fn of(error: &russh::Error) -> Option<Self> {
        match error {
            russh::Error::ChannelOpenFailure(ChannelOpenFailure::AdministrativelyProhibited) => {
                Some(FarEnd::Forbidden)
            }
            russh::Error::ChannelOpenFailure(_) => Some(FarEnd::Silent),
            _ => None,
        }
    }
}

/// Keeps `traffic`'s word on the far end up to date for as long as it is
/// polled; it never ends by itself.
pub(super) async fn watch(conn: &Conn, tunnel: &Tunnel, traffic: &Traffic) -> Infallible {
    // A proxy goes wherever each connection asks it to.
    if tunnel.kind == TunnelKind::Socks {
        std::future::pending::<()>().await;
    }
    loop {
        ask(conn, tunnel, traffic).await;
        loop {
            tokio::select! {
                () = traffic.asked.notified() => {
                    traffic.note_far_end(None);
                    break;
                }
                () = tokio::time::sleep(ASK_AGAIN) => {
                    if traffic.far_end() == Some(FarEnd::Silent) {
                        break;
                    }
                }
            }
        }
    }
}

async fn ask(conn: &Conn, tunnel: &Tunnel, traffic: &Traffic) {
    let (host, port) = (tunnel.dest_host.as_str(), tunnel.dest_port);
    let answer = async {
        if tunnel.kind == TunnelKind::Remote {
            let open = TcpStream::connect((host, port)).await;
            return Some(open.map_or(FarEnd::Silent, |_| FarEnd::Answers));
        }
        let open = conn
            .handle
            .channel_open_direct_tcpip(host, u32::from(port), "127.0.0.1", 0)
            .await;
        match open {
            Ok(channel) => {
                let _ = channel.close().await;
                Some(FarEnd::Answers)
            }
            Err(e) => FarEnd::of(&e),
        }
    };
    tokio::pin!(answer);
    let answer = match tokio::time::timeout(PATIENCE, &mut answer).await {
        Ok(answer) => answer,
        Err(_) => {
            traffic.note_far_end(Some(FarEnd::Silent));
            // Not given up: a channel the server opens after nobody waits for
            // it any more would stay open.
            answer.await
        }
    };
    traffic.note_far_end(answer);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_tells_silence_from_a_ban() {
        let of = |f| FarEnd::of(&russh::Error::ChannelOpenFailure(f));
        assert_eq!(of(ChannelOpenFailure::ConnectFailed), Some(FarEnd::Silent));
        assert_eq!(
            of(ChannelOpenFailure::AdministrativelyProhibited),
            Some(FarEnd::Forbidden)
        );
        assert_eq!(FarEnd::of(&russh::Error::Disconnect), None);
    }
}
