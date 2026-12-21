//! One attempt at a tunnel: bind, connect, then serve until the connection
//! dies.

use std::io::ErrorKind;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use russh::Channel;
use russh::client::Msg;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::task::JoinSet;

use super::serve::{serve_local, serve_remote, serve_socks};
use super::status::{Shared, State};
use crate::model::{Tunnel, TunnelKind};
use crate::ssh::{self, Conn, ConnectError};

/// How often to check that the SSH connection is still alive.
const WATCH_EVERY: Duration = Duration::from_secs(2);
/// How long to pause after `accept` fails (out of file descriptors, say),
/// instead of retrying in a tight loop.
const ACCEPT_PAUSE: Duration = Duration::from_millis(100);

/// How an attempt ended.
#[derive(Debug, PartialEq)]
pub(super) enum Outcome {
    /// Worth trying again (network trouble, the connection dropped).
    /// `was_running` tells a drop after a working stretch from a failed start.
    Retry { detail: String, was_running: bool },
    /// Not worth retrying: the configuration or the user has to change.
    Fatal { detail: String, port_busy: bool },
}

impl Outcome {
    fn fatal(detail: impl Into<String>) -> Self {
        Outcome::Fatal {
            detail: detail.into(),
            port_busy: false,
        }
    }
}

/// Opens the tunnel and serves it until its connection dies. Every
/// connection it serves runs in its `JoinSet`, so they all end with it.
pub(super) async fn run_once(
    shared: &Arc<Shared>,
    fwd: &Tunnel,
    generation: u64,
    bytes: &Arc<AtomicU64>,
) -> Outcome {
    // Bind first: a busy port fails fast, before any network round trip.
    let listener = match fwd.kind {
        TunnelKind::Local | TunnelKind::Socks => {
            match TcpListener::bind((fwd.bind_addr.as_str(), fwd.bind_port)).await {
                Ok(l) => Some(l),
                Err(e) => return bind_failure(fwd, &e),
            }
        }
        TunnelKind::Remote => None,
    };
    let (remote_tx, mut remote_rx) = match fwd.kind {
        TunnelKind::Remote => {
            let (tx, rx) = mpsc::unbounded_channel();
            (Some(tx), Some(rx))
        }
        _ => (None, None),
    };

    let conn = match connect(shared, fwd, generation, remote_tx).await {
        Ok(c) => Arc::new(c),
        Err(o) => return o,
    };

    if fwd.kind == TunnelKind::Remote
        && let Err(e) = conn
            .handle
            .tcpip_forward(fwd.bind_addr.clone(), u32::from(fwd.bind_port))
            .await
    {
        return match e {
            russh::Error::RequestDenied => Outcome::fatal(format!(
                "The server refused port {}: it may be busy or not allowed.",
                fwd.bind_port
            )),
            other => Outcome::Retry {
                detail: format!("The connection failed: {other}"),
                was_running: false,
            },
        };
    }

    shared.report(
        fwd.id,
        generation,
        State::Running,
        fwd.route(),
        false,
        bytes.load(Ordering::Relaxed),
    );
    let mut copies = JoinSet::new();
    let mut watch = tokio::time::interval(WATCH_EVERY);
    loop {
        tokio::select! {
            accepted = accept(listener.as_ref()) => {
                let (sock, peer) = match accepted {
                    Ok(a) => a,
                    Err(_) => {
                        tokio::time::sleep(ACCEPT_PAUSE).await;
                        continue;
                    }
                };
                let _ = sock.set_nodelay(true);
                let conn = conn.clone();
                let bytes = bytes.clone();
                let kind = fwd.kind;
                let (host, port) = (fwd.dest_host.clone(), fwd.dest_port);
                copies.spawn(async move {
                    let _ = match kind {
                        TunnelKind::Socks => serve_socks(sock, peer, &conn, &bytes).await,
                        _ => serve_local(sock, peer, &conn, &host, port, &bytes).await,
                    };
                });
            }
            Some(channel) = remote(remote_rx.as_mut()) => {
                let bytes = bytes.clone();
                let (host, port) = (fwd.dest_host.clone(), fwd.dest_port);
                copies.spawn(async move { serve_remote(channel, &host, port, &bytes).await });
            }
            Some(_) = copies.join_next(), if !copies.is_empty() => {}
            _ = watch.tick() => {
                if conn.is_closed() {
                    break;
                }
            }
        }
    }
    Outcome::Retry {
        detail: "The connection was lost.".into(),
        was_running: true,
    }
}

/// The next local connection; never, for a `-R` tunnel (no listener).
async fn accept(l: Option<&TcpListener>) -> std::io::Result<(TcpStream, SocketAddr)> {
    match l {
        Some(l) => l.accept().await,
        None => std::future::pending().await,
    }
}

/// The next `-R` connection; never, for other tunnels.
async fn remote(rx: Option<&mut mpsc::UnboundedReceiver<Channel<Msg>>>) -> Option<Channel<Msg>> {
    match rx {
        Some(rx) => rx.recv().await,
        None => std::future::pending().await,
    }
}

fn bind_failure(fwd: &Tunnel, e: &std::io::Error) -> Outcome {
    let addr = format!("{}:{}", fwd.bind_addr, fwd.bind_port);
    match e.kind() {
        ErrorKind::AddrInUse => Outcome::Fatal {
            detail: format!("Port {addr} is already in use."),
            port_busy: true,
        },
        ErrorKind::PermissionDenied => Outcome::fatal(format!("Not allowed to listen on {addr}.")),
        _ => Outcome::fatal(format!("Cannot listen on {addr}: {e}")),
    }
}

/// Resolves the server's jump chain, loads its credentials off the async
/// workers, and connects. A host-key decision is announced as an event.
async fn connect(
    shared: &Arc<Shared>,
    fwd: &Tunnel,
    generation: u64,
    remote: Option<ssh::RemoteChannels>,
) -> Result<Conn, Outcome> {
    let chain = {
        let db = shared.db.lock().unwrap();
        let target = db
            .server(fwd.server_id)
            .map_err(|e| Outcome::fatal(e.to_string()))?
            .ok_or_else(|| Outcome::fatal("The tunnel's server no longer exists."))?;
        ssh::resolve_chain(&target, |id| db.server(id).ok().flatten())
            .map_err(|e| Outcome::fatal(e.to_string()))?
    };
    // Keychain reads and key-file KDFs block: keep them off the async workers.
    let loader = shared.env.credentials.clone();
    let with_creds = tokio::task::spawn_blocking(move || {
        chain
            .into_iter()
            .map(|s| loader(&s).map(|c| (s, c)))
            .collect::<Result<Vec<_>, _>>()
    })
    .await
    .map_err(|e| Outcome::fatal(e.to_string()))?;

    let result = match with_creds {
        Ok(chain) => ssh::connect(chain, remote, &shared.env.known_hosts).await,
        Err(e) => Err(e),
    };
    result.map_err(|e| match e {
        ConnectError::HostKey(hk) => {
            let detail = hk.to_string();
            shared.host_key(fwd.id, generation, *hk);
            Outcome::fatal(detail)
        }
        e if e.is_retryable() => Outcome::Retry {
            detail: e.to_string(),
            was_running: false,
        },
        e => Outcome::fatal(e.to_string()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ServerId, TunnelId};

    fn fwd(port: u16) -> Tunnel {
        Tunnel {
            id: TunnelId(1),
            server_id: ServerId(1),
            name: "t".into(),
            kind: TunnelKind::Local,
            bind_addr: "127.0.0.1".into(),
            bind_port: port,
            dest_host: "h".into(),
            dest_port: 1,
            auto_start: false,
            reconnect: false,
        }
    }

    #[test]
    fn a_busy_port_is_fatal_and_flagged() {
        let e = std::io::Error::from(ErrorKind::AddrInUse);
        assert_eq!(
            bind_failure(&fwd(8080), &e),
            Outcome::Fatal {
                detail: "Port 127.0.0.1:8080 is already in use.".into(),
                port_busy: true
            }
        );
        let e = std::io::Error::from(ErrorKind::PermissionDenied);
        assert!(matches!(
            bind_failure(&fwd(80), &e),
            Outcome::Fatal {
                port_busy: false,
                ..
            }
        ));
    }
}
