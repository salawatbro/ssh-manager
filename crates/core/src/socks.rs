//! The server side of a SOCKS5 handshake (RFC 1928), enough for a `-D`
//! tunnel: no authentication, CONNECT only, IPv4 / IPv6 / domain targets.

use std::net::{Ipv4Addr, Ipv6Addr};

use anyhow::{Result, bail};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

const VERSION: u8 = 5;
const NO_AUTH: u8 = 0;
const NO_ACCEPTABLE: u8 = 0xff;
const CONNECT: u8 = 1;
const ATYP_V4: u8 = 1;
const ATYP_DOMAIN: u8 = 3;
const ATYP_V6: u8 = 4;
pub const REP_OK: u8 = 0;
pub const REP_FAILURE: u8 = 1;
pub const REP_CMD_UNSUPPORTED: u8 = 7;

/// Reads the greeting and request; returns the requested host and port.
/// The caller answers with [`reply`] once it knows whether the target opens.
pub async fn accept<S: AsyncRead + AsyncWrite + Unpin>(s: &mut S) -> Result<(String, u16)> {
    let mut head = [0u8; 2];
    s.read_exact(&mut head).await?;
    if head[0] != VERSION {
        bail!("not SOCKS5");
    }
    let mut methods = vec![0u8; usize::from(head[1])];
    s.read_exact(&mut methods).await?;
    if !methods.contains(&NO_AUTH) {
        s.write_all(&[VERSION, NO_ACCEPTABLE]).await?;
        bail!("client wants authentication");
    }
    s.write_all(&[VERSION, NO_AUTH]).await?;

    let mut req = [0u8; 4];
    s.read_exact(&mut req).await?;
    if req[0] != VERSION {
        bail!("bad request");
    }
    let host = match req[3] {
        ATYP_V4 => {
            let mut a = [0u8; 4];
            s.read_exact(&mut a).await?;
            Ipv4Addr::from(a).to_string()
        }
        ATYP_V6 => {
            let mut a = [0u8; 16];
            s.read_exact(&mut a).await?;
            Ipv6Addr::from(a).to_string()
        }
        ATYP_DOMAIN => {
            let len = s.read_u8().await?;
            let mut d = vec![0u8; usize::from(len)];
            s.read_exact(&mut d).await?;
            String::from_utf8(d)?
        }
        _ => bail!("bad address type"),
    };
    let port = s.read_u16().await?;
    if req[1] != CONNECT {
        reply(s, REP_CMD_UNSUPPORTED).await?;
        bail!("only CONNECT is supported");
    }
    Ok((host, port))
}

/// Sends the reply; the bound address is reported as 0.0.0.0:0.
pub async fn reply<S: AsyncWrite + Unpin>(s: &mut S, code: u8) -> Result<()> {
    s.write_all(&[VERSION, code, 0, ATYP_V4, 0, 0, 0, 0, 0, 0])
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn parses_a_domain_connect() {
        let (mut client, mut server) = tokio::io::duplex(256);
        let task = tokio::spawn(async move { accept(&mut server).await.map(|r| (r, server)) });
        client.write_all(&[5, 1, 0]).await.unwrap();
        let mut sel = [0u8; 2];
        client.read_exact(&mut sel).await.unwrap();
        assert_eq!(sel, [5, 0]);
        let mut req = vec![5, 1, 0, 3, 11];
        req.extend_from_slice(b"example.com");
        req.extend_from_slice(&443u16.to_be_bytes());
        client.write_all(&req).await.unwrap();
        let ((host, port), _) = task.await.unwrap().unwrap();
        assert_eq!((host.as_str(), port), ("example.com", 443));
    }

    #[tokio::test]
    async fn parses_an_ipv4_connect() {
        let (mut client, mut server) = tokio::io::duplex(256);
        let task = tokio::spawn(async move { accept(&mut server).await.map(|r| (r, server)) });
        client
            .write_all(&[5, 1, 0, 5, 1, 0, 1, 10, 0, 0, 7, 0, 22])
            .await
            .unwrap();
        let ((host, port), _) = task.await.unwrap().unwrap();
        assert_eq!((host.as_str(), port), ("10.0.0.7", 22));
    }

    #[tokio::test]
    async fn refuses_auth_only_clients() {
        let (mut client, mut server) = tokio::io::duplex(256);
        let task = tokio::spawn(async move { accept(&mut server).await });
        client.write_all(&[5, 1, 2]).await.unwrap();
        let mut sel = [0u8; 2];
        client.read_exact(&mut sel).await.unwrap();
        assert_eq!(sel, [5, 0xff]);
        assert!(task.await.unwrap().is_err());
    }
}
