//! Atomic `0600` local configuration store and SQLite WAL session log / FTS5 history store
//! (Milestone 0 foundation stub).

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use tb_core::CORE_VERSION;

/// Required POSIX file mode for local vault config, runtime ledgers, and temporary edited files.
pub const RESTRICTED_FILE_MODE: u32 = 0o600;

/// Schema metadata version emitted on fresh local store initialization.
pub const LOCAL_STORAGE_SCHEMA_VERSION: u32 = 1;

/// Returns the core version stamped into local store headers.
pub const fn storage_core_version() -> &'static str {
    CORE_VERSION
}
