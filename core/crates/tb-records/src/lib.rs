//! Canonical synced record kinds and compile-time field security classifications.

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use serde::{Deserialize, Serialize};
use tb_core::VaultScope;

/// Canonical identifier addressing a single record inside a sync vault scope.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RecordKey {
    /// Owning E2EE sync scope (`personal`, `org:<id>`, or `team:<id>`).
    pub scope: VaultScope,
    /// Canonical record kind.
    pub kind: SyncRecordKind,
    /// Stable record identifier within `(scope, kind)`.
    pub record_id: String,
}

/// Security classification applied to every synced vault record field (`CLOUD_AND_SYNC_SPEC.md` §3.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldClass {
    /// Display-only metadata that cannot alter security posture (label, notes, tags, theme).
    Inert,
    /// Security-sensitive execution or routing field (`hostname`, `port`, `jump_chain`,
    /// hooks, startup snippets, `agent_forwarding`, weaker Safe Mode/AI policy) requiring
    /// explicit local confirmation when mutated by a remote sync peer.
    ApprovalRequired,
    /// Strictly local field never serialized into sync payloads (local OS paths, Keychain handles).
    DeviceOnly,
}

/// Canonical `/v2/sync` record kind identifiers matching `core/openapi/v2.openapi.json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncRecordKind {
    /// Saved host connection definition.
    Host,
    /// Hierarchical group with inherited defaults.
    Group,
    /// Keychain metadata + encrypted destination-bound secret envelope.
    KeychainItem,
    /// Port forwarding rule (`-L` / `-R` / `-D`).
    TunnelRule,
    /// Parameterized command snippet.
    Snippet,
    /// Multi-pane saved workspace layout.
    Workspace,
    /// Pinned SSH `known_hosts` fingerprint.
    KnownHost,
    /// HPKE-wrapped per-vault symmetric key (`VK`).
    VaultKeyWrap,
    /// Backward-chaining 36-byte Vault Key Ring entry.
    KeyRingEntry,
    /// Commit-then-reveal SAS device approval record.
    DeviceApproval,
    /// Recovery-key-sealed Account Key backup blob.
    RecoveryBlob,
    /// Optional session transcript metadata record.
    SessionLogMeta,
}
