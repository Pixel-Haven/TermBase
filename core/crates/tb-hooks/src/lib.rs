//! Pre-connect and post-disconnect hook lifecycle runner with crash-safe teardown ledger
//! and SHA-256 local approval fingerprinting (`ApprovalRequired` sync safety).

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use std::fs;
use std::path::Path;

use aws_lc_rs::digest::{self, SHA256};
use serde::{Deserialize, Serialize};
use tb_core::{ErrorCode, HookSpec, Result, TermBaseError};

/// Relative path under `<app_data>` where active hook teardown entries are atomically recorded.
pub const ACTIVE_HOOKS_LEDGER_RELPATH: &str = "runtime/active-hooks.json";

/// Persisted entry inside `<app_data>/runtime/active-hooks.json` (`0600`) guaranteeing
/// deterministic post-disconnect cleanup on tab close, quit, or crash recovery.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveHookEntry {
    /// Owning TermBase session ID.
    pub session_id: String,
    /// Owning host ID.
    pub host_id: String,
    /// SHA-256 hex digest of the locally approved post-disconnect hook spec.
    pub hook_sha256: String,
    /// Post-disconnect cleanup command to execute on teardown or crash recovery.
    pub post_disconnect_command: String,
    /// Optional spawned helper process group ID (`PGID` on Unix / Job ID on Windows).
    pub helper_pgid: Option<u32>,
}

/// Validates a hook specification prior to local approval and execution.
pub fn validate_hook_spec(spec: &HookSpec) -> Result<()> {
    if spec.command.trim().is_empty() {
        return Err(TermBaseError::invalid_input(
            "hook command must be non-empty",
        ));
    }
    if spec.timeout_seconds == 0 {
        return Err(TermBaseError::invalid_input(
            "hook timeout_seconds must be non-zero",
        ));
    }
    Ok(())
}

/// Computes the deterministic SHA-256 hex approval fingerprint for a [`HookSpec`].
pub fn hook_approval_fingerprint(spec: &HookSpec) -> String {
    let canonical = format!(
        "tb-hook-v1|{}|{}|{}",
        spec.command.trim(),
        spec.timeout_seconds,
        spec.abort_on_failure
    );
    let sum = digest::digest(&SHA256, canonical.as_bytes());
    let mut hex = String::with_capacity(64);
    for b in sum.as_ref() {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

/// Atomically persists active hook teardown entries (`0600` on Unix) using write-temp + rename.
pub fn save_ledger(path: &Path, entries: &[ActiveHookEntry]) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| {
            TermBaseError::new(
                ErrorCode::StorageError,
                format!("failed to create hooks ledger dir: {e}"),
            )
        })?;
    }
    let json = serde_json::to_vec_pretty(entries).map_err(|e| {
        TermBaseError::new(
            ErrorCode::StorageError,
            format!("failed to encode hooks ledger: {e}"),
        )
    })?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, &json).map_err(|e| {
        TermBaseError::new(
            ErrorCode::StorageError,
            format!("failed to write temp hooks ledger: {e}"),
        )
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
    }
    fs::rename(&tmp, path).map_err(|e| {
        TermBaseError::new(
            ErrorCode::StorageError,
            format!("failed to atomically replace hooks ledger: {e}"),
        )
    })
}

/// Loads any orphaned active hook entries on startup for crash/force-quit teardown recovery.
pub fn load_ledger(path: &Path) -> Result<Vec<ActiveHookEntry>> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let raw = fs::read(path).map_err(|e| {
        TermBaseError::new(
            ErrorCode::StorageError,
            format!("failed to read hooks ledger: {e}"),
        )
    })?;
    serde_json::from_slice(&raw).map_err(|e| {
        TermBaseError::new(
            ErrorCode::StorageError,
            format!("failed to decode hooks ledger: {e}"),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingerprint_changes_on_command_mutation_and_ledger_roundtrips() {
        let h1 = HookSpec {
            command: "wg-quick down wg0".to_owned(),
            timeout_seconds: 15,
            abort_on_failure: true,
        };
        let h2 = HookSpec {
            command: "wg-quick down wg0 && rm -rf /".to_owned(),
            timeout_seconds: 15,
            abort_on_failure: true,
        };
        assert_ne!(
            hook_approval_fingerprint(&h1),
            hook_approval_fingerprint(&h2)
        );

        let path = std::env::temp_dir().join("tb-hooks-test-ledger.json");
        let entries = vec![ActiveHookEntry {
            session_id: "sess-1".to_owned(),
            host_id: "host-1".to_owned(),
            hook_sha256: hook_approval_fingerprint(&h1),
            post_disconnect_command: h1.command,
            helper_pgid: Some(4242),
        }];
        save_ledger(&path, &entries).unwrap();
        let loaded = load_ledger(&path).unwrap();
        assert_eq!(loaded, entries);
        let _ = fs::remove_file(&path);
    }
}
