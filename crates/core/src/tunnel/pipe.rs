//! The data path: copying both ways while counting the bytes.

use std::sync::atomic::{AtomicU64, Ordering};

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use super::status::Traffic;

/// One SSH packet's worth (russh's maximum packet size).
const COPY_BUFFER: usize = 32 * 1024;

/// Copies both ways between a connection on this Mac and its channel to the
/// server until either side closes, counting bytes as they pass.
pub(super) async fn pipe<A, B>(local: &mut A, server: &mut B, traffic: &Traffic)
where
    A: AsyncRead + AsyncWrite + Unpin,
    B: AsyncRead + AsyncWrite + Unpin,
{
    let (mut ar, mut aw) = tokio::io::split(local);
    let (mut br, mut bw) = tokio::io::split(server);
    let up = copy_counting(&mut ar, &mut bw, &traffic.up);
    let down = copy_counting(&mut br, &mut aw, &traffic.down);
    tokio::join!(up, down);
}

async fn copy_counting<R, W>(r: &mut R, w: &mut W, bytes: &AtomicU64)
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut buf = vec![0u8; COPY_BUFFER];
    loop {
        let n = match r.read(&mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        if w.write_all(&buf[..n]).await.is_err() {
            break;
        }
        bytes.fetch_add(n as u64, Ordering::Relaxed);
    }
    let _ = w.shutdown().await;
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    #[tokio::test]
    async fn pipe_counts_both_directions() {
        let (mut a, mut a_peer) = tokio::io::duplex(64);
        let (mut b, mut b_peer) = tokio::io::duplex(64);
        let traffic = Arc::new(Traffic::default());
        let counter = traffic.clone();
        let task = tokio::spawn(async move { pipe(&mut a, &mut b, &counter).await });
        a_peer.write_all(b"hello").await.unwrap();
        let mut got = [0u8; 5];
        b_peer.read_exact(&mut got).await.unwrap();
        b_peer.write_all(b"hi").await.unwrap();
        let mut back = [0u8; 2];
        a_peer.read_exact(&mut back).await.unwrap();
        drop(a_peer);
        drop(b_peer);
        task.await.unwrap();
        assert_eq!(&got, b"hello");
        assert_eq!(&back, b"hi");
        assert_eq!(traffic.up.load(Ordering::Relaxed), 5);
        assert_eq!(traffic.down.load(Ordering::Relaxed), 2);
    }
}
