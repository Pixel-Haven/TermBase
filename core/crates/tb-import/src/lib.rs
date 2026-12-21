//! Clean-room importers for `~/.ssh/config`, Termius JSON/CSV exports, and PuTTY sessions
//! (Milestone 0 foundation stub).

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use tb_core::Host;

/// Supported external import formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ImportSourceFormat {
    /// OpenSSH `~/.ssh/config` (with recursive `Include` glob resolution).
    OpenSshConfig,
    /// Termius JSON export.
    TermiusJson,
    /// Termius CSV export.
    TermiusCsv,
    /// PuTTY saved sessions (`.reg` / `~/.putty/sessions`).
    PuttySessions,
}

/// Summary of a dry-run or committed host import operation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportSummary {
    /// Parsed candidate hosts.
    pub hosts: Vec<Host>,
    /// Non-fatal warnings encountered during parsing.
    pub warnings: Vec<String>,
}
