//! Visual Port Forwarding engine (`-L`, `-R`, `-D` SOCKS5) with live throughput telemetry
//! (Milestone 0 foundation stub).

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use tb_core::{Result, TermBaseError, TunnelDirection, TunnelRule};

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
