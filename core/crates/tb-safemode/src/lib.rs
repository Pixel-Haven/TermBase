//! Production Safe Mode destructive command parser and challenge verdicts.
//!
//! Full tokenization and built-in/custom regex rule evaluation land in Milestone 2.

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use serde::{Deserialize, Serialize};
use tb_core::{EnvironmentTier, SafeModeLevel};

/// Risk classification assigned to a shell command before transmission to a remote PTY.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RiskLevel {
    /// Read-only diagnostic command.
    ReadOnly,
    /// State-mutating but non-destructive command.
    Mutating,
    /// High-risk destructive command requiring confirmation on protected hosts.
    Destructive,
}

/// Interactive confirmation challenge emitted to the native UI shell when Safe Mode triggers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SafeModeChallenge {
    /// Human-readable name of the matched rule.
    pub rule_name: String,
    /// Exact intercepted command text.
    pub command: String,
    /// Target host environment classification.
    pub environment: EnvironmentTier,
    /// Guard level active on the target host.
    pub level: SafeModeLevel,
    /// Whether OS biometric authentication (Touch ID / Face ID / Windows Hello / Polkit) is required.
    pub requires_biometric: bool,
}
