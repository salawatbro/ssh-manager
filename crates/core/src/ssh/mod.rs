//! SSH connections for tunnels: the jump chain, host-key checking
//! ([`hostkey`]) and logging in ([`auth`]).

mod auth;
mod error;
mod hostkey;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use russh::Channel;
use russh::client::{self, ChannelOpenHandle, Msg};
use russh::keys::PublicKeyOrCertificate;
use tokio::net::TcpStream;
use tokio::sync::mpsc;

pub(crate) use auth::AskCode;
pub use auth::agent_key_count;
pub use error::{AuthError, AuthReason, ConnectError};
pub use hostkey::{
    HostKeyError, HostKeyInfo, KnownKey, known_host_keys, known_hosts_path, replace_host_key,
    trust_host_key,
};

use crate::credentials::Credentials;
use crate::model::{Server, ServerId};
use hostkey::Known;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(30);
pub(crate) const MAX_HOPS: usize = 8;

/// The receive window we grant each channel. A channel carries at most one
/// window per round trip, so this caps a tunnel's download speed at
/// `window / RTT`: russh's (and OpenSSH's) 2 MiB allows ~19 MiB/s at 50 ms,
/// 16 MiB allowed 156 MiB/s in the same measurement (`tests/tunnels.rs`,
/// `throughput_download_with_latency`). It is a ceiling, not an allocation:
/// memory is only used while the local side reads slower than the server
/// sends.
const CHANNEL_WINDOW: u32 = 16 * 1024 * 1024;

/// A `-R` tunnel's incoming connections, as the server opens them.
pub(crate) type RemoteChannels = mpsc::UnboundedSender<Channel<Msg>>;

pub(crate) struct Handler {
    known: Known,
    host: String,
    port: u16,
    server_name: String,
    issue: Arc<Mutex<Option<HostKeyError>>>,
    remote: Option<RemoteChannels>,
}

impl client::Handler for Handler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let PublicKeyOrCertificate::PublicKey { key, .. } = key else {
            return Ok(false);
        };
        match self
            .known
            .check(&self.host, self.port, &self.server_name, key)
        {
            Ok(()) => Ok(true),
            Err(e) => {
                *self.issue.lock().unwrap() = Some(*e);
                Ok(false)
            }
        }
    }

    /// Hands a `-R` connection to the tunnel, which serves it inside its own
    /// task set: it is counted live and ends when the tunnel stops.
    async fn server_channel_open_forwarded_tcpip(
        &mut self,
        channel: Channel<Msg>,
        _connected_address: &str,
        _connected_port: u32,
        _originator_address: &str,
        _originator_port: u32,
        reply: ChannelOpenHandle,
        _session: &mut client::Session,
    ) -> Result<(), Self::Error> {
        let Some(tx) = &self.remote else {
            // Dropping `reply` rejects the channel.
            return Ok(());
        };
        reply.accept().await;
        if let Err(back) = tx.send(channel) {
            let _ = back.0.close().await;
        }
        Ok(())
    }
}

pub(crate) type Handle = client::Handle<Handler>;

/// A live connection to a server: the target's handle and the jump hosts it
/// runs through, which must stay open as long as it does.
pub(crate) struct Conn {
    pub(crate) handle: Handle,
    jumps: Vec<Handle>,
}

impl Conn {
    pub(crate) fn is_closed(&self) -> bool {
        self.handle.is_closed() || self.jumps.iter().any(|j| j.is_closed())
    }
}

/// The chain root..target for a server, following `jump_id`.
pub(crate) fn resolve_chain(
    target: &Server,
    lookup: impl Fn(ServerId) -> Option<Server>,
) -> Result<Vec<Server>, ConnectError> {
    let mut chain = vec![target.clone()];
    let mut next = target.jump_id;
    while let Some(id) = next {
        if chain.len() > MAX_HOPS || chain.iter().any(|s| s.id == id) {
            return Err(ConnectError::Config(format!(
                "The jump host chain of {} loops or is too long.",
                target.display_name()
            )));
        }
        let hop = lookup(id).ok_or_else(|| {
            ConnectError::Config(format!(
                "A jump host of {} no longer exists.",
                target.display_name()
            ))
        })?;
        next = hop.jump_id;
        chain.push(hop);
    }
    chain.reverse();
    Ok(chain)
}

/// Runs one exchange with a server, or gives up on it after
/// [`HANDSHAKE_TIMEOUT`]. Waiting for the user is not an exchange.
pub(crate) async fn within<T>(
    server: &Server,
    exchange: impl Future<Output = Result<T, ConnectError>>,
) -> Result<T, ConnectError> {
    tokio::time::timeout(HANDSHAKE_TIMEOUT, exchange)
        .await
        .map_err(|_| {
            ConnectError::Network(format!("{} stopped answering.", server.display_name()))
        })?
}

/// Connects through a resolved chain. `remote` is set for a `-R` tunnel;
/// `ask` gets the one-time codes the servers want.
pub(crate) async fn connect(
    chain: Vec<(Server, Credentials)>,
    remote: Option<RemoteChannels>,
    known_hosts: &Path,
    ask: &AskCode,
) -> Result<Conn, ConnectError> {
    let hops = chain.len();
    let mut opened: Vec<Handle> = Vec::with_capacity(hops);
    for (i, (server, creds)) in chain.into_iter().enumerate() {
        let handler_remote = if i + 1 == hops { remote.clone() } else { None };
        let mut handle = if let Some(prev) = opened.last() {
            let ch = within(&server, async {
                prev.channel_open_direct_tcpip(
                    server.host.clone(),
                    u32::from(server.port),
                    "127.0.0.1",
                    0,
                )
                .await
                .map_err(|e| {
                    ConnectError::Network(format!(
                        "Cannot reach {} through the jump host: {e}",
                        server.display_name()
                    ))
                })
            })
            .await?;
            handshake(&server, ch.into_stream(), handler_remote, known_hosts).await?
        } else {
            let tcp = tokio::time::timeout(
                CONNECT_TIMEOUT,
                TcpStream::connect((server.host.as_str(), server.port)),
            )
            .await
            .map_err(|_| {
                ConnectError::Network(format!(
                    "No answer from {}:{} after {} s.",
                    server.host,
                    server.port,
                    CONNECT_TIMEOUT.as_secs()
                ))
            })?
            .map_err(|e| {
                ConnectError::Network(format!("Cannot connect to {}: {e}", server.display_name()))
            })?;
            let _ = tcp.set_nodelay(true);
            handshake(&server, tcp, handler_remote, known_hosts).await?
        };
        auth::authenticate(&mut handle, &server, &creds, ask).await?;
        opened.push(handle);
    }
    let handle = opened
        .pop()
        .ok_or_else(|| ConnectError::Config("Nothing to connect to.".into()))?;
    Ok(Conn {
        handle,
        jumps: opened,
    })
}

/// Connects through a resolved chain and hangs up: how long logging in took
/// ("Test Connection").
pub(crate) async fn probe(
    chain: Vec<(Server, Credentials)>,
    known_hosts: &Path,
    ask: &AskCode,
) -> Result<Duration, ConnectError> {
    let started = std::time::Instant::now();
    let conn = connect(chain, None, known_hosts, ask).await?;
    let took = started.elapsed();
    let _ = conn
        .handle
        .disconnect(russh::Disconnect::ByApplication, "", "en")
        .await;
    Ok(took)
}

fn client_config(known: &Known) -> Arc<client::Config> {
    let mut cfg = client::Config {
        keepalive_interval: Some(Duration::from_secs(15)),
        keepalive_max: 3,
        window_size: CHANNEL_WINDOW,
        ..Default::default()
    };
    if let Some(pref) = known.preferred(&cfg.preferred.key) {
        cfg.preferred.key = pref;
    }
    Arc::new(cfg)
}

async fn handshake<S>(
    server: &Server,
    stream: S,
    remote: Option<RemoteChannels>,
    known_hosts: &Path,
) -> Result<Handle, ConnectError>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    // Read known_hosts once per hop, off the async workers.
    let (path, host, port): (PathBuf, String, u16) =
        (known_hosts.to_path_buf(), server.host.clone(), server.port);
    let known = tokio::task::spawn_blocking(move || Known::load(&path, &host, port))
        .await
        .map_err(|e| ConnectError::Config(e.to_string()))?;
    let config = client_config(&known);
    let issue = Arc::new(Mutex::new(None));
    let handler = Handler {
        known,
        host: server.host.clone(),
        port: server.port,
        server_name: server.display_name().to_string(),
        issue: issue.clone(),
        remote,
    };
    within(server, async {
        client::connect_stream(config, stream, handler)
            .await
            .map_err(|e| {
                if let Some(hk) = issue.lock().unwrap().take() {
                    return hk.into();
                }
                ConnectError::Network(format!(
                    "SSH handshake with {} failed: {e}",
                    server.display_name()
                ))
            })
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::AuthType;

    fn srv(id: i64, jump: Option<i64>) -> Server {
        Server {
            id: ServerId(id),
            name: format!("s{id}"),
            host: "h".into(),
            port: 22,
            user: "u".into(),
            auth_type: AuthType::Agent,
            key_path: String::new(),
            jump_id: jump.map(ServerId),
            icon: Server::DEFAULT_ICON,
            color: Server::DEFAULT_COLOR,
        }
    }

    #[test]
    fn resolves_a_jump_chain_root_first() {
        let all = [srv(1, None), srv(2, Some(1)), srv(3, Some(2))];
        let find = |id: ServerId| all.iter().find(|s| s.id == id).cloned();
        let chain = resolve_chain(&all[2], find).unwrap();
        let ids: Vec<i64> = chain.iter().map(|s| s.id.0).collect();
        assert_eq!(ids, [1, 2, 3]);
    }

    #[test]
    fn refuses_a_looping_chain() {
        let all = [srv(1, Some(2)), srv(2, Some(1))];
        let find = |id: ServerId| all.iter().find(|s| s.id == id).cloned();
        assert!(matches!(
            resolve_chain(&all[0], find),
            Err(ConnectError::Config(_))
        ));
    }

    #[test]
    fn refuses_a_missing_jump_host() {
        assert!(resolve_chain(&srv(1, Some(9)), |_| None).is_err());
    }
}
