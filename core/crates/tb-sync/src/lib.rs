//! Offline-first Personal, Organization, and Team Vault Suite `v1` (`tb1`) E2EE Sync engine
//! (Milestone 0 foundation stub).

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use tb_cloud_api::SyncLimits;
use tb_core::VaultScope;
use tb_keys::CRYPTO_SUITE_ID;
use tb_records::SyncRecordKind;

/// Sync engine state snapshot surfaced to native UI pills.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncState {
    /// Local-only offline mode (not signed into any sync server).
    LocalOnly,
    /// Idle and synchronized up to the reported revision.
    Synced {
        /// Scope identifier.
        scope: VaultScope,
        /// Highest applied revision.
        horizon: u64,
    },
    /// Background pull/push in progress.
    Syncing {
        /// Scope identifier.
        scope: VaultScope,
    },
    /// Sync halted pending device SAS approval or key verification.
    Stopped {
        /// Scope identifier.
        scope: VaultScope,
        /// Reason reported by verifier.
        reason: String,
    },
}

/// Returns the default sync limits and crypto suite verified by this engine.
pub fn engine_contract() -> (&'static str, SyncLimits, SyncRecordKind) {
    (CRYPTO_SUITE_ID, SyncLimits::default(), SyncRecordKind::Host)
}
