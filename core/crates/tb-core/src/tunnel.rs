//! Visual Port Forwarding (`-L`, `-R`, `-D` SOCKS5) domain models.

use serde::{Deserialize, Serialize};

/// SSH port forwarding direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TunnelDirection {
    /// Local port forward (`ssh -L bind_host:bind_port:target_host:target_port`).
    Local,
    /// Remote port forward (`ssh -R bind_host:bind_port:target_host:target_port`).
    Remote,
    /// Dynamic SOCKS5 proxy (`ssh -D bind_host:bind_port`).
    DynamicSocks5,
}

/// Saved Port Forwarding rule associated with a Host and Vault.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TunnelRule {
    /// Stable rule identifier.
    pub id: String,
    /// Owning vault identifier.
    pub vault_id: String,
    /// Host used as the SSH transport endpoint.
    pub host_id: String,
    /// Display label in the Port Forwarding dashboard.
    pub label: String,
    /// Local (`-L`), Remote (`-R`), or Dynamic SOCKS5 (`-D`).
    pub direction: TunnelDirection,
    /// Bind interface address (defaults to `127.0.0.1`).
    pub bind_address: String,
    /// Bind port number.
    pub bind_port: u16,
    /// Remote destination host (unused for `DynamicSocks5`).
    pub target_host: Option<String>,
    /// Remote destination port (unused for `DynamicSocks5`).
    pub target_port: Option<u16>,
    /// Automatically start this tunnel whenever its parent host connects.
    pub auto_start: bool,
}
