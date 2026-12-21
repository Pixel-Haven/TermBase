//! Clean-room SSHv2 transport (Milestone 0 foundation stub).
//!
//! Full `russh` over `aws-lc-rs` transport, OpenSSH certificates, FIDO2/agent auth,
//! strict host-key pinning, and channel multiplexing land in Milestone 2.

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use tb_core::{Protocol, Result, TermBaseError};

/// Protocol handled by this transport crate.
pub const PROTOCOL: Protocol = Protocol::Ssh;

/// Placeholder descriptor confirming SSH transport registration for M0.
pub fn validate_target(host: &str, port: u16) -> Result<()> {
    if host.trim().is_empty() || port == 0 {
        return Err(TermBaseError::invalid_input(
            "SSH target requires non-empty host and non-zero port",
        ));
    }
    Ok(())
}
