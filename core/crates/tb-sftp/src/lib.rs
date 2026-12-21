//! Pipelined SFTP v3/v4 client supporting local↔remote and direct remote↔remote streaming
//! (Milestone 0 foundation stub; full engine lands in Milestone 2).

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use tb_core::{Result, TermBaseError};

/// Default pipelined in-flight SFTP chunk window size.
pub const DEFAULT_PIPELINE_DEPTH: usize = 32;

/// Default SFTP chunk size in bytes (64 KiB).
pub const DEFAULT_CHUNK_BYTES: usize = 64 * 1024;

/// Bounded in-memory ring buffer cap for direct remote↔remote SFTP streaming (4 MiB).
pub const REMOTE_STREAM_RING_CAP_BYTES: usize = 4 * 1024 * 1024;

/// Validates a configured SFTP pipeline window depth.
pub fn validate_pipeline_depth(depth: usize) -> Result<usize> {
    if depth == 0 || depth > 256 {
        return Err(TermBaseError::invalid_input(
            "SFTP pipeline depth must be between 1 and 256",
        ));
    }
    Ok(depth)
}
