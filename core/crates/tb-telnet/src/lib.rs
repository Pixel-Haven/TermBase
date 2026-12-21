//! Clean-room RFC 854/855/1073/1091 Telnet transport (Milestone 0 foundation stub).

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use tb_core::Protocol;

/// Protocol handled by this transport crate.
pub const PROTOCOL: Protocol = Protocol::Telnet;

/// Telnet Interpret As Command (IAC) escape byte (`0xFF`).
pub const TELNET_IAC: u8 = 0xFF;
