//! Async Port Forwarding engine (`-L`, `-R`, `-D` SOCKS5) over `tokio` with lock-free live telemetry.

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use std::future::Future;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use serde::{Deserialize, Serialize};
use tb_core::{ErrorCode, Result, TermBaseError, TunnelDirection, TunnelRule};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::watch;

/// Live lock-free telemetry counters for an active SSH tunnel.
#[derive(Debug, Default)]
pub struct TunnelTelemetry {
    bytes_rx: AtomicU64,
    bytes_tx: AtomicU64,
    active_connections: AtomicUsize,
}

/// Snapshot of live tunnel throughput metrics rendered in the Port Forwarding UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TunnelTelemetrySnapshot {
    /// Total bytes received through the tunnel.
    pub bytes_rx: u64,
    /// Total bytes transmitted through the tunnel.
    pub bytes_tx: u64,
    /// Current active forwarded TCP streams.
    pub active_connections: usize,
}

impl TunnelTelemetry {
    /// Records received bytes.
    pub fn add_rx(&self, n: u64) {
        self.bytes_rx.fetch_add(n, Ordering::Relaxed);
    }

    /// Records transmitted bytes.
    pub fn add_tx(&self, n: u64) {
        self.bytes_tx.fetch_add(n, Ordering::Relaxed);
    }

    /// Increments active stream count.
    pub fn connection_opened(&self) {
        self.active_connections.fetch_add(1, Ordering::Relaxed);
    }

    /// Decrements active stream count.
    pub fn connection_closed(&self) {
        self.active_connections.fetch_sub(1, Ordering::Relaxed);
    }

    /// Returns a point-in-time telemetry snapshot.
    pub fn snapshot(&self) -> TunnelTelemetrySnapshot {
        TunnelTelemetrySnapshot {
            bytes_rx: self.bytes_rx.load(Ordering::Relaxed),
            bytes_tx: self.bytes_tx.load(Ordering::Relaxed),
            active_connections: self.active_connections.load(Ordering::Relaxed),
        }
    }
}

/// Validates a port forwarding rule before starting a tunnel listener.
pub fn validate_tunnel_rule(rule: &TunnelRule) -> Result<()> {
    if rule.bind_port == 0 {
        return Err(TermBaseError::invalid_input(
            "tunnel bind_port must be non-zero",
        ));
    }
    if matches!(
        rule.direction,
        TunnelDirection::Local | TunnelDirection::Remote
    ) {
        let missing_target = rule
            .target_host
            .as_deref()
            .is_none_or(|h| h.trim().is_empty())
            || rule.target_port.is_none_or(|p| p == 0);
        if missing_target {
            return Err(TermBaseError::invalid_input(
                "local and remote tunnels require target_host and non-zero target_port",
            ));
        }
    }
    Ok(())
}

/// Parsed SOCKS5 `CONNECT` destination request (RFC 1928).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Socks5Target {
    /// Target hostname or IP address string.
    pub host: String,
    /// Target TCP port.
    pub port: u16,
}

/// Runs the server side of an RFC 1928 SOCKS5 `NO AUTH` + `CONNECT` handshake.
pub async fn negotiate_socks5_connect<S>(stream: &mut S) -> Result<Socks5Target>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let mut greeting = [0u8; 2];
    stream.read_exact(&mut greeting).await.map_err(|e| {
        TermBaseError::new(ErrorCode::TransportError, format!("SOCKS5 greeting: {e}"))
    })?;
    if greeting[0] != 0x05 {
        return Err(TermBaseError::invalid_input("unsupported SOCKS version"));
    }
    let mut methods = vec![0u8; usize::from(greeting[1])];
    stream.read_exact(&mut methods).await.map_err(|e| {
        TermBaseError::new(ErrorCode::TransportError, format!("SOCKS5 methods: {e}"))
    })?;
    if !methods.contains(&0x00) {
        let _ = stream.write_all(&[0x05, 0xFF]).await;
        return Err(TermBaseError::invalid_input("SOCKS5 NO_AUTH not offered"));
    }
    stream
        .write_all(&[0x05, 0x00])
        .await
        .map_err(|e| TermBaseError::new(ErrorCode::TransportError, format!("SOCKS5 reply: {e}")))?;

    let mut req = [0u8; 4];
    stream.read_exact(&mut req).await.map_err(|e| {
        TermBaseError::new(ErrorCode::TransportError, format!("SOCKS5 request: {e}"))
    })?;
    if req[0] != 0x05 || req[1] != 0x01 {
        let _ = stream
            .write_all(&[0x05, 0x07, 0x00, 0x01, 0, 0, 0, 0, 0, 0])
            .await;
        return Err(TermBaseError::invalid_input(
            "only SOCKS5 CONNECT is supported",
        ));
    }

    let host = match req[3] {
        0x01 => {
            let mut ip = [0u8; 4];
            stream.read_exact(&mut ip).await.map_err(|e| {
                TermBaseError::new(ErrorCode::TransportError, format!("SOCKS5 IPv4: {e}"))
            })?;
            Ipv4Addr::from(ip).to_string()
        }
        0x03 => {
            let mut len = [0u8; 1];
            stream.read_exact(&mut len).await.map_err(|e| {
                TermBaseError::new(ErrorCode::TransportError, format!("SOCKS5 domain len: {e}"))
            })?;
            let mut dom = vec![0u8; usize::from(len[0])];
            stream.read_exact(&mut dom).await.map_err(|e| {
                TermBaseError::new(ErrorCode::TransportError, format!("SOCKS5 domain: {e}"))
            })?;
            String::from_utf8(dom)
                .map_err(|_| TermBaseError::invalid_input("invalid UTF-8 domain"))?
        }
        0x04 => {
            let mut ip = [0u8; 16];
            stream.read_exact(&mut ip).await.map_err(|e| {
                TermBaseError::new(ErrorCode::TransportError, format!("SOCKS5 IPv6: {e}"))
            })?;
            Ipv6Addr::from(ip).to_string()
        }
        _ => return Err(TermBaseError::invalid_input("unsupported SOCKS5 ATYP")),
    };
    let mut port_buf = [0u8; 2];
    stream
        .read_exact(&mut port_buf)
        .await
        .map_err(|e| TermBaseError::new(ErrorCode::TransportError, format!("SOCKS5 port: {e}")))?;
    let port = u16::from_be_bytes(port_buf);

    // Send success reply (`0.0.0.0:0`).
    stream
        .write_all(&[0x05, 0x00, 0x00, 0x01, 0, 0, 0, 0, 0, 0])
        .await
        .map_err(|e| {
            TermBaseError::new(ErrorCode::TransportError, format!("SOCKS5 ack failed: {e}"))
        })?;
    Ok(Socks5Target { host, port })
}

/// Runs a `-L` local TCP forwarding listener until `shutdown` fires, invoking `dial(target_host, target_port)`
/// for every accepted connection (e.g., `ssh.open_direct_tcpip(...).into_stream()`).
pub async fn run_local_forward<D, Fut, Rem>(
    bind_addr: &str,
    target_host: String,
    target_port: u16,
    telemetry: Arc<TunnelTelemetry>,
    mut shutdown: watch::Receiver<bool>,
    dial: D,
) -> Result<()>
where
    D: Fn(String, u16) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Result<Rem>> + Send + 'static,
    Rem: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let listener = TcpListener::bind(bind_addr).await.map_err(|e| {
        TermBaseError::new(
            ErrorCode::TransportError,
            format!("failed to bind local forward {bind_addr}: {e}"),
        )
    })?;
    let dial = Arc::new(dial);
    loop {
        tokio::select! {
            _ = shutdown.changed() => {
                if *shutdown.borrow() { break; }
            }
            accepted = listener.accept() => {
                let Ok((mut client, _)) = accepted else { break; };
                let dial_fn = Arc::clone(&dial);
                let host = target_host.clone();
                let tel = Arc::clone(&telemetry);
                tokio::spawn(async move {
                    tel.connection_opened();
                    if let Ok(mut remote) = dial_fn(host, target_port).await
                        && let Ok((tx, rx)) = tokio::io::copy_bidirectional(&mut client, &mut remote).await
                    {
                        tel.add_tx(tx);
                        tel.add_rx(rx);
                    }
                    tel.connection_closed();
                });
            }
        }
    }
    Ok(())
}

/// Runs a `-D` Dynamic SOCKS5 proxy listener until `shutdown` fires.
pub async fn run_dynamic_socks5<D, Fut, Rem>(
    bind_addr: &str,
    telemetry: Arc<TunnelTelemetry>,
    mut shutdown: watch::Receiver<bool>,
    dial: D,
) -> Result<()>
where
    D: Fn(String, u16) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Result<Rem>> + Send + 'static,
    Rem: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let listener = TcpListener::bind(bind_addr).await.map_err(|e| {
        TermBaseError::new(
            ErrorCode::TransportError,
            format!("failed to bind SOCKS5 listener {bind_addr}: {e}"),
        )
    })?;
    let dial = Arc::new(dial);
    loop {
        tokio::select! {
            _ = shutdown.changed() => {
                if *shutdown.borrow() { break; }
            }
            accepted = listener.accept() => {
                let Ok((mut client, _)) = accepted else { break; };
                let dial_fn = Arc::clone(&dial);
                let tel = Arc::clone(&telemetry);
                tokio::spawn(async move {
                    tel.connection_opened();
                    if let Ok(target) = negotiate_socks5_connect(&mut client).await
                        && let Ok(mut remote) = dial_fn(target.host, target.port).await
                        && let Ok((tx, rx)) = tokio::io::copy_bidirectional(&mut client, &mut remote).await
                    {
                        tel.add_tx(tx);
                        tel.add_rx(rx);
                    }
                    tel.connection_closed();
                });
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;

    #[tokio::test]
    async fn socks5_handshake_parses_domain_connect() {
        let (mut server, mut client) = tokio::io::duplex(256);
        let task = tokio::spawn(async move { negotiate_socks5_connect(&mut server).await });

        client.write_all(&[0x05, 0x01, 0x00]).await.unwrap();
        let mut resp = [0u8; 2];
        client.read_exact(&mut resp).await.unwrap();
        assert_eq!(resp, [0x05, 0x00]);

        let domain = b"internal.example";
        let mut req = vec![0x05, 0x01, 0x00, 0x03, u8::try_from(domain.len()).unwrap()];
        req.extend_from_slice(domain);
        req.extend_from_slice(&5432u16.to_be_bytes());
        client.write_all(&req).await.unwrap();

        let mut ack = [0u8; 10];
        client.read_exact(&mut ack).await.unwrap();
        assert_eq!(ack[1], 0x00);

        let target = task.await.unwrap().unwrap();
        assert_eq!(target.host, "internal.example");
        assert_eq!(target.port, 5432);
    }

    #[tokio::test]
    async fn local_forward_bridges_bytes_and_updates_telemetry() {
        let echo_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let echo_port = echo_listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            if let Ok((mut s, _)) = echo_listener.accept().await {
                let mut buf = [0u8; 32];
                if let Ok(n) = s.read(&mut buf).await {
                    let _ = s.write_all(&buf[..n]).await;
                }
            }
        });

        let tel = Arc::new(TunnelTelemetry::default());
        let (tx_stop, rx_stop) = watch::channel(false);
        let probe = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let bind_addr = probe.local_addr().unwrap().to_string();
        drop(probe);

        let tel_bg = Arc::clone(&tel);
        let bind_bg = bind_addr.clone();
        let fwd = tokio::spawn(async move {
            run_local_forward(
                &bind_bg,
                "127.0.0.1".to_owned(),
                echo_port,
                tel_bg,
                rx_stop,
                |h, p| async move {
                    TcpStream::connect(format!("{h}:{p}"))
                        .await
                        .map_err(|e| TermBaseError::new(ErrorCode::TransportError, e.to_string()))
                },
            )
            .await
        });

        tokio::time::sleep(std::time::Duration::from_millis(40)).await;
        let mut c = TcpStream::connect(&bind_addr).await.unwrap();
        c.write_all(b"ping-tb").await.unwrap();
        let mut out = [0u8; 7];
        c.read_exact(&mut out).await.unwrap();
        assert_eq!(&out, b"ping-tb");
        drop(c);

        let _ = tx_stop.send(true);
        let _ = fwd.await;
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(500);
        let mut snap = tel.snapshot();
        while (snap.bytes_tx < 7 || snap.bytes_rx < 7) && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            snap = tel.snapshot();
        }
        assert!(snap.bytes_tx >= 7 && snap.bytes_rx >= 7, "got {snap:?}");
    }
}
