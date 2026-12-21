//! Pre-connect and post-disconnect hook lifecycle runner with guaranteed crash-safe teardown
//! (Milestone 0 foundation stub).

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use tb_core::{HookSpec, Result, TermBaseError};

/// Relative path under `<app_data>` where active hook teardown entries are atomically recorded.
pub const ACTIVE_HOOKS_LEDGER_RELPATH: &str = "runtime/active-hooks.json";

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
