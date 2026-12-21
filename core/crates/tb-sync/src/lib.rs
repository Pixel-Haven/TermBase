//! Offline-first Personal, Organization, and Team Vault Suite `v1` (`tb1`) E2EE Sync engine.

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use serde_json::{Value, json};
use tb_cloud_api::{CloudApiClient, SyncLimits};
use tb_core::{ErrorCode, Result, TermBaseError, VaultScope};
use tb_keys::{CRYPTO_SUITE_ID, CredentialDestination, EnvelopeAadContext, seal_secret_envelope};
use tb_records::SyncRecordKind;
use uuid::Uuid;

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

/// Active DPoP-authenticated sync engine bound to a `termbase-cloud` origin.
pub struct SyncEngine {
    client: CloudApiClient,
}

impl SyncEngine {
    /// Creates a new sync engine for `api_origin`.
    pub fn new(api_origin: &str) -> Result<Self> {
        Ok(Self {
            client: CloudApiClient::new(api_origin)?,
        })
    }

    /// Lists authorized personal, org, and nested team sync scopes (`GET /v2/sync/scopes`).
    pub async fn list_scopes(&self, access_token: &str) -> Result<Value> {
        self.client.list_sync_scopes(access_token).await
    }

    /// Pulls delta changes for `scope` (optionally from `cursor`).
    pub async fn pull(
        &self,
        access_token: &str,
        scope: &str,
        cursor: Option<&str>,
    ) -> Result<Value> {
        self.client
            .pull_sync_changes(access_token, scope, cursor)
            .await
    }

    /// Encrypts a host secret field into a Suite `tb1` destination-bound envelope and pushes it
    /// to `scope` with an Ed25519 DPoP proof and unique `Idempotency-Key`.
    #[allow(clippy::too_many_arguments)]
    pub async fn push_sealed_host_secret(
        &self,
        access_token: &str,
        dsk_seed: &[u8; 32],
        vault_key: &[u8; 32],
        kv: u32,
        scope: &str,
        record_id: &str,
        base_version: u64,
        epoch: u64,
        label: &str,
        secret: &str,
        dest: CredentialDestination,
        now_unix: i64,
    ) -> Result<Value> {
        if scope.trim().is_empty() || record_id.trim().is_empty() {
            return Err(TermBaseError::new(
                ErrorCode::InvalidInput,
                "scope and record_id must be non-empty",
            ));
        }
        let aad = EnvelopeAadContext {
            origin: self.client.origin(),
            scope,
            parent_kind: "host",
            record_id,
            secret_kind: "ssh_private_key",
            kv,
        };
        let env = seal_secret_envelope(vault_key, aad, secret, dest)?;
        let payload = json!({
            "epoch": epoch,
            "changes": [{
                "kind": "host",
                "record_id": record_id,
                "base_version": base_version,
                "op": "merge_patch",
                "patch": {
                    "label": label,
                    "secret_envelope": env
                }
            }]
        });
        let idem_key = format!("tb-sync-{}", Uuid::now_v7());
        self.client
            .push_sync_changes(access_token, dsk_seed, scope, &payload, &idem_key, now_unix)
            .await
    }
}
