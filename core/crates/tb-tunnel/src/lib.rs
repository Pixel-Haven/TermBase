//! Visual Port Forwarding engine (`-L`, `-R`, `-D` SOCKS5) with lock-free live throughput telemetry.

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use tb_core::{Result, TermBaseError, TunnelDirection, TunnelRule};

/// Live lock-free telemetry counters for an active SSH tunnel.
#[derive(Debug, Default)]
pub struct TunnelTelemetry {
    bytes_rx: AtomicU64,
    bytes_tx: AtomicU64,
    active_connections: AtomicUsize,
}

/// Snapshot of live tunnel throughput metrics rendered in the Port Forwarding UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
