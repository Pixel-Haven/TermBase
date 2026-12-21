//! UniFFI structured bindings and Zero-Copy C Terminal Frame ABI definitions.
//!
//! Full UniFFI scaffolding and C ABI lease exports (`tb_term_lock_frame` /
//! `tb_term_unlock_frame`) land in Milestone 2.

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use tb_core::CORE_VERSION;
use tb_term::TermCell;

/// ABI version incremented on breaking changes to `include/termbase_ffi.h`.
pub const TERMINAL_FRAME_ABI_VERSION: u32 = 1;

/// Expected byte size of a packed zero-copy terminal cell across FFI.
pub const TERM_CELL_BYTE_SIZE: usize = std::mem::size_of::<TermCell>();

/// Returns the core version string exposed across FFI.
pub const fn core_version() -> &'static str {
    CORE_VERSION
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ffi_abi_cell_size_matches_header_contract() {
        assert_eq!(TERMINAL_FRAME_ABI_VERSION, 1);
        assert_eq!(TERM_CELL_BYTE_SIZE, 16);
        assert_ne!(core_version(), "");
    }
}
