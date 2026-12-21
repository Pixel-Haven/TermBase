//! Local authenticated JSON-RPC 2.0 MCP server (`termbase mcp`) gated by Production Safe Mode
//! (Milestone 0 foundation stub).

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use tb_core::CORE_VERSION;
use tb_safemode::RiskLevel;

/// MCP server implementation identifier advertised during `initialize`.
pub const MCP_SERVER_NAME: &str = "termbase-mcp";

/// Returns whether a command risk level requires interactive local user approval over MCP.
pub const fn requires_interactive_approval(risk: RiskLevel) -> bool {
    matches!(risk, RiskLevel::Mutating | RiskLevel::Destructive)
}

/// Returns the MCP server version string.
pub const fn mcp_server_version() -> &'static str {
    CORE_VERSION
}
