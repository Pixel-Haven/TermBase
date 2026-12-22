//! Atomic `0600` + `fsync` + `rename` local vault & configuration store.

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

/// Self-contained AES-256-GCM local secret vault (`secrets.tbvault`).
pub mod secrets;

use std::fs::{self, File};
use std::io::Write;
use std::path::Path;

pub use secrets::{
    copy_local_secret, delete_local_secret, load_local_secret, save_local_secret,
    secret_master_key_path, secret_vault_path,
};

use serde::{Deserialize, Serialize};
use tb_core::{
    CORE_VERSION, ErrorCode, Group, Host, KeychainItem, Result, Snippet, TermBaseError, TunnelRule,
    Vault, WorkspaceLayout,
};

/// Required POSIX file mode for local vault config, runtime ledgers, and temporary edited files.
pub const RESTRICTED_FILE_MODE: u32 = 0o600;

/// Schema metadata version emitted on fresh local store initialization.
pub const LOCAL_STORAGE_SCHEMA_VERSION: u32 = 1;

/// Returns the core version stamped into local store headers.
pub const fn storage_core_version() -> &'static str {
    CORE_VERSION
}

/// Complete offline-capable local TermBase vault snapshot persisted atomically (`0600`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalVaultDocument {
    /// Storage schema version.
    pub schema_version: u32,
    /// Core version that wrote this file.
    pub core_version: String,
    /// Configured vaults.
    pub vaults: Vec<Vault>,
    /// Nested groups.
    pub groups: Vec<Group>,
    /// Saved hosts.
    pub hosts: Vec<Host>,
    /// Non-secret keychain metadata entries.
    pub keychain_items: Vec<KeychainItem>,
    /// Saved port forwarding rules.
    pub tunnels: Vec<TunnelRule>,
    /// Parameterized snippets.
    pub snippets: Vec<Snippet>,
    /// Saved multi-pane workspaces.
    pub workspaces: Vec<WorkspaceLayout>,
}

impl Default for LocalVaultDocument {
    fn default() -> Self {
        Self {
            schema_version: LOCAL_STORAGE_SCHEMA_VERSION,
            core_version: CORE_VERSION.to_owned(),
            vaults: Vec::new(),
            groups: Vec::new(),
            hosts: Vec::new(),
            keychain_items: Vec::new(),
            tunnels: Vec::new(),
            snippets: Vec::new(),
            workspaces: Vec::new(),
        }
    }
}

/// Atomically writes `doc` to `path` with mode `0600`, `sync_all`, and atomic rename.
pub fn save_vault_atomic(path: &Path, doc: &LocalVaultDocument) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| {
            TermBaseError::new(
                ErrorCode::StorageError,
                format!("failed to create storage directory: {e}"),
            )
        })?;
    }
    let bytes = serde_json::to_vec_pretty(doc).map_err(|e| {
        TermBaseError::new(
            ErrorCode::StorageError,
            format!("failed to serialize vault store: {e}"),
        )
    })?;
    let tmp = path.with_extension("json.tmp");
    let mut file = File::create(&tmp).map_err(|e| {
        TermBaseError::new(
            ErrorCode::StorageError,
            format!("failed to create temporary vault file: {e}"),
        )
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(RESTRICTED_FILE_MODE))
            .map_err(|e| {
                TermBaseError::new(
                    ErrorCode::StorageError,
                    format!("failed to apply 0600 mode: {e}"),
                )
            })?;
    }
    file.write_all(&bytes).map_err(|e| {
        TermBaseError::new(
            ErrorCode::StorageError,
            format!("failed to write vault file: {e}"),
        )
    })?;
    file.sync_all().map_err(|e| {
        TermBaseError::new(
            ErrorCode::StorageError,
            format!("failed to fsync vault file: {e}"),
        )
    })?;
    drop(file);
    fs::rename(&tmp, path).map_err(|e| {
        TermBaseError::new(
            ErrorCode::StorageError,
            format!("failed to atomically replace vault file: {e}"),
        )
    })
}

/// Reads a `LocalVaultDocument` from `path`, returning an empty default if it does not yet exist.
pub fn load_vault(path: &Path) -> Result<LocalVaultDocument> {
    if !path.exists() {
        return Ok(LocalVaultDocument::default());
    }
    let raw = fs::read(path).map_err(|e| {
        TermBaseError::new(
            ErrorCode::StorageError,
            format!("failed to read vault file: {e}"),
        )
    })?;
    serde_json::from_slice(&raw).map_err(|e| {
        TermBaseError::new(
            ErrorCode::StorageError,
            format!("failed to parse vault JSON: {e}"),
        )
    })
}
