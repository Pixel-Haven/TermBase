//! Local PTY transport (Unix `openpty` and Windows ConPTY — Milestone 0 foundation stub).

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use tb_core::Protocol;

/// Protocol handled by this transport crate.
pub const PROTOCOL: Protocol = Protocol::LocalPty;
