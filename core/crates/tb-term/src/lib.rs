//! Clean-room VT100 / xterm-256color / 24-bit truecolor terminal state machine
//! and zero-copy packed cell grid.
//!
//! Architectural invariant: `tb-term` depends ONLY on `tb-core` (zero network,
//! zero filesystem, zero async runtime).

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use tb_core::{ErrorCode, Result, TermBaseError};

/// Packed 16-byte terminal cell designed for zero-copy GPU atlas rendering across FFI.
///
/// Layout matches `TbTermCell` in `core/crates/tb-ffi/include/termbase_ffi.h`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TermCell {
    /// UTF-32 scalar codepoint, or grapheme-pool index when `CELL_FLAG_GRAPHEME` is set.
    pub codepoint: u32,
    /// Packed foreground color (`0x00RRGGBB` when truecolor, or palette index).
    pub fg_rgb: u32,
    /// Packed background color (`0x00RRGGBB` when truecolor, or palette index).
    pub bg_rgb: u32,
    /// Attribute bitflags (bold, italic, underline, inverse, wide, grapheme, selected, dirty).
    pub flags: u16,
    /// Color mode bitfield (`fg_mode` in low nibble, `bg_mode` in high nibble).
    pub color_mode: u8,
    /// Reserved alignment byte (always 0).
    pub reserved: u8,
}

/// Cell attribute bitflags for [`TermCell::flags`].
pub mod cell_flags {
    /// Bold / bright weight.
    pub const BOLD: u16 = 1 << 0;
    /// Dim / faint intensity.
    pub const DIM: u16 = 1 << 1;
    /// Italic slant.
    pub const ITALIC: u16 = 1 << 2;
    /// Single underline.
    pub const UNDERLINE: u16 = 1 << 3;
    /// Inverse video (swap foreground and background).
    pub const INVERSE: u16 = 1 << 4;
    /// Strikethrough decoration.
    pub const STRIKETHROUGH: u16 = 1 << 5;
    /// East Asian wide character leading cell.
    pub const WIDE_CHAR: u16 = 1 << 6;
    /// Trailing spacer cell for a wide character.
    pub const WIDE_SPACER: u16 = 1 << 7;
    /// `codepoint` references an external multi-codepoint grapheme cluster pool entry.
    pub const GRAPHEME: u16 = 1 << 8;
    /// Cell is within the active user selection span.
    pub const SELECTED: u16 = 1 << 9;
}

/// Terminal viewport dimensions in character cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerminalDimensions {
    /// Columns (must be >= 1).
    pub cols: u16,
    /// Rows (must be >= 1).
    pub rows: u16,
}

impl TerminalDimensions {
    /// Validates and constructs terminal dimensions.
    pub fn new(cols: u16, rows: u16) -> Result<Self> {
        if cols == 0 || rows == 0 {
            return Err(TermBaseError::new(
                ErrorCode::InvalidInput,
                "terminal dimensions must be non-zero",
            ));
        }
        Ok(Self { cols, rows })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::{align_of, size_of};

    #[test]
    fn term_cell_is_exact_16_bytes_for_zero_copy_ffi() {
        assert_eq!(size_of::<TermCell>(), 16);
        assert_eq!(align_of::<TermCell>(), 4);
    }

    #[test]
    fn terminal_dimensions_reject_zero() {
        assert!(TerminalDimensions::new(0, 24).is_err());
        assert!(TerminalDimensions::new(80, 0).is_err());
        let dims = TerminalDimensions::new(120, 40).unwrap();
        assert_eq!(dims.cols, 120);
        assert_eq!(dims.rows, 40);
    }
}
