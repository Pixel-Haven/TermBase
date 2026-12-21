//! Clean-room Mosh SSP/UDP roaming transport (Milestone 0 foundation stub).

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use tb_core::Protocol;

/// Protocol handled by this transport crate.
pub const PROTOCOL: Protocol = Protocol::Mosh;

/// Default start of the Mosh UDP port range (`60000..=61000`).
pub const DEFAULT_UDP_PORT_START: u16 = 60_000;

/// Default end of the Mosh UDP port range (`60000..=61000`).
pub const DEFAULT_UDP_PORT_END: u16 = 61_000;
