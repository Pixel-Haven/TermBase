//! Clean-room Mosh SSP/UDP roaming bootstrap parser and session launcher.

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use tb_core::{ErrorCode, Protocol, Result, TermBaseError};
use tokio::process::{Child, Command};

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

/// Builds the remote `mosh-server new` bootstrap command for SSH execution.
pub fn build_mosh_server_command(udp_start: u16, udp_end: u16) -> String {
    let start = udp_start.max(1024);
    let end = udp_end.max(start);
    format!("mosh-server new -s -c 256 -p {start}:{end}")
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

/// Spawns `mosh-client` connected to a bootstrapped `mosh-server` UDP endpoint.
/// Passes the ephemeral session key via `MOSH_KEY` environment variable (never argv).
pub fn spawn_mosh_client(server_ip: &str, bootstrap: &MoshConnectBootstrap) -> Result<Child> {
    Command::new("mosh-client")
        .arg(server_ip)
        .arg(bootstrap.udp_port.to_string())
        .env("MOSH_KEY", &bootstrap.session_key_b64)
        .spawn()
        .map_err(|e| {
            TermBaseError::new(
                ErrorCode::TransportError,
                format!("failed to spawn mosh-client (install mosh?): {e}"),
            )
        })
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
        assert!(build_mosh_server_command(60000, 61000).contains("60000:61000"));
    }
}
