//! Serving one connection of a running tunnel, for each kind of forward.

use std::net::SocketAddr;
use std::time::Duration;

use anyhow::Result;
use russh::Channel;
use russh::client::Msg;
use tokio::net::TcpStream;

use super::far_end::FarEnd;
use super::pipe::pipe;
use super::status::Traffic;
use crate::socks;
use crate::ssh::Conn;

/// How long a `-R` connection may take to reach its local destination.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// `-L`: one local connection, carried to the destination by the server.
pub(super) async fn serve_local(
    mut sock: TcpStream,
    peer: SocketAddr,
    conn: &Conn,
    host: &str,
    port: u16,
    traffic: &Traffic,
) -> Result<()> {
    let opened = conn
        .handle
        .channel_open_direct_tcpip(
            host.to_string(),
            u32::from(port),
            peer.ip().to_string(),
            u32::from(peer.port()),
        )
        .await;
    traffic.note_far_end(match &opened {
        Ok(_) => Some(FarEnd::Answers),
        Err(e) => FarEnd::of(e),
    });
    let mut stream = opened?.into_stream();
    pipe(&mut sock, &mut stream, traffic).await;
    Ok(())
}

/// `-D`: a SOCKS5 request, carried to its target by the server.
pub(super) async fn serve_socks(
    mut sock: TcpStream,
    peer: SocketAddr,
    conn: &Conn,
    traffic: &Traffic,
) -> Result<()> {
    let (host, port) = socks::accept(&mut sock).await?;
    let ch = match conn
        .handle
        .channel_open_direct_tcpip(
            host,
            u32::from(port),
            peer.ip().to_string(),
            u32::from(peer.port()),
        )
        .await
    {
        Ok(ch) => ch,
        Err(e) => {
            let _ = socks::reply(&mut sock, socks::REP_FAILURE).await;
            return Err(e.into());
        }
    };
    socks::reply(&mut sock, socks::REP_OK).await?;
    let mut stream = ch.into_stream();
    pipe(&mut sock, &mut stream, traffic).await;
    Ok(())
}

/// `-R`: a connection the server accepted, carried to a destination seen
/// from this Mac.
pub(super) async fn serve_remote(channel: Channel<Msg>, host: &str, port: u16, traffic: &Traffic) {
    let local = tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect((host, port))).await;
    let Ok(Ok(mut local)) = local else {
        traffic.note_far_end(Some(FarEnd::Silent));
        let _ = channel.close().await;
        return;
    };
    traffic.note_far_end(Some(FarEnd::Answers));
    let _ = local.set_nodelay(true);
    let mut stream = channel.into_stream();
    pipe(&mut local, &mut stream, traffic).await;
}
