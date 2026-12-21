//! Multi-hop ProxyJump, proxy traversal, AWS SSM, and `kubectl exec` adapters
//! (Milestone 0 foundation stub).

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use tb_core::{JumpHop, Result, TermBaseError};

/// Maximum supported jump hops to prevent circular bastion chains.
pub const MAX_JUMP_HOPS: usize = 8;

/// Validates a jump chain length and hop endpoints.
pub fn validate_jump_chain(hops: &[JumpHop]) -> Result<()> {
    if hops.len() > MAX_JUMP_HOPS {
        return Err(TermBaseError::invalid_input(
            "jump chain exceeds maximum supported hop count",
        ));
    }
    for hop in hops {
        if hop.hostname.trim().is_empty() || hop.port == 0 {
            return Err(TermBaseError::invalid_input(
                "every jump hop requires a non-empty hostname and non-zero port",
            ));
        }
    }
    Ok(())
}
