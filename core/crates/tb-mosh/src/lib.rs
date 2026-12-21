//! Clean-room Mosh SSP/UDP roaming bootstrap parser and transport definitions.

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use tb_core::{Protocol, Result, TermBaseError};

/// Protocol handled by this transport crate.
pub const PROTOCOL: Protocol = Protocol::Mosh;

/// Default start of the Mosh UDP port range (`60000..=61000`).
pub const DEFAULT_UDP_PORT_START: u16 = 60_000;

/// Default end of the Mosh UDP port range (`60000..=61000`).
pub const DEFAULT_UDP_PORT_END: u16 = 61_000;

/// Parsed `MOSH CONNECT <udp_port> <base64_session_key>` bootstrap handshake output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MoshConnectBootstrap {
    /// Remote UDP port allocated by `mosh-server`.
    pub udp_port: u16,
    /// Ephemeral AES-128-OCB base64 session key emitted over SSH.
    pub session_key_b64: String,
}

/// Parses `mosh-server` stdout for the `MOSH CONNECT <port> <key>` handshake line.
pub fn parse_mosh_connect(stdout: &str) -> Result<MoshConnectBootstrap> {
    for line in stdout.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("MOSH CONNECT ") {
            let mut parts = rest.split_whitespace();
            let port_str = parts.next().unwrap_or("");
            let key = parts.next().unwrap_or("");
            if let Ok(udp_port) = port_str.parse::<u16>()
                && udp_port > 0
                && key.len() >= 22
            {
                return Ok(MoshConnectBootstrap {
                    udp_port,
                    session_key_b64: key.to_owned(),
                });
            }
        }
    }
    Err(TermBaseError::invalid_input(
        "missing valid MOSH CONNECT <port> <key> bootstrap line",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_mosh_connect_banner() {
        let out = "Welcome\nMOSH CONNECT 60002 4NeW3y6qW7kL9xP2mR8tVw\n";
        let b = parse_mosh_connect(out).unwrap();
        assert_eq!(b.udp_port, 60002);
        assert_eq!(b.session_key_b64, "4NeW3y6qW7kL9xP2mR8tVw");
    }
}
