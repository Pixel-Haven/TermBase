//! Cross-platform RS-232 / USB-UART serial transport (Milestone 0 foundation stub).

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use tb_core::{Protocol, Result, SerialConfig, TermBaseError};

/// Protocol handled by this transport crate.
pub const PROTOCOL: Protocol = Protocol::Serial;

/// Validates serial port parameters before opening an OS serial handle.
pub fn validate_serial_config(config: &SerialConfig) -> Result<()> {
    if config.device_path.trim().is_empty() {
        return Err(TermBaseError::invalid_input("serial device path is empty"));
    }
    if !(5..=8).contains(&config.data_bits) {
        return Err(TermBaseError::invalid_input(
            "serial data_bits must be between 5 and 8",
        ));
    }
    if config.baud_rate == 0 {
        return Err(TermBaseError::invalid_input(
            "serial baud_rate must be non-zero",
        ));
    }
    Ok(())
}
