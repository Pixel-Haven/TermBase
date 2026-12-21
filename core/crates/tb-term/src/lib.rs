//! Clean-room VT100 / xterm-256color / 24-bit truecolor terminal state machine
//! and zero-copy packed cell grid.
//!
//! Architectural invariant: `tb-term` depends ONLY on `tb-core` (zero network,
//! zero filesystem, zero async runtime).

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use std::collections::VecDeque;

use tb_core::{ErrorCode, Result, TermBaseError};

/// Default scrollback ring capacity in lines (`docs/PRD.md` §5.2).
pub const DEFAULT_SCROLLBACK_LINES: usize = 50_000;

/// Color mode nibble values packed into [`TermCell::color_mode`].
pub mod color_mode {
    /// Use terminal theme default foreground/background color.
    pub const DEFAULT: u8 = 0;
    /// `fg_rgb`/`bg_rgb` holds a 256-color xterm palette index (`0..=255`).
    pub const INDEXED: u8 = 1;
    /// `fg_rgb`/`bg_rgb` holds a 24-bit RGB value (`0x00RRGGBB`).
    pub const TRUECOLOR: u8 = 2;

    /// Packs foreground mode (low nibble) and background mode (high nibble).
    pub const fn pack(fg: u8, bg: u8) -> u8 {
        (fg & 0x0F) | ((bg & 0x0F) << 4)
    }

    /// Extracts foreground mode nibble.
    pub const fn fg(packed: u8) -> u8 {
        packed & 0x0F
    }

    /// Extracts background mode nibble.
    pub const fn bg(packed: u8) -> u8 {
        (packed >> 4) & 0x0F
    }
}

/// Packed 16-byte terminal cell designed for zero-copy GPU atlas rendering across FFI.
///
/// Layout matches `TbTermCell` in `core/crates/tb-ffi/include/termbase_ffi.h`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TermCell {
    /// UTF-32 scalar codepoint, or grapheme-pool index when `cell_flags::GRAPHEME` is set.
    pub codepoint: u32,
    /// Packed foreground color (`0x00RRGGBB` when truecolor, or palette index).
    pub fg_rgb: u32,
    /// Packed background color (`0x00RRGGBB` when truecolor, or palette index).
    pub bg_rgb: u32,
    /// Attribute bitflags (bold, italic, underline, inverse, wide, grapheme, selected).
    pub flags: u16,
    /// Color mode bitfield (`fg_mode` in low nibble, `bg_mode` in high nibble).
    pub color_mode: u8,
    /// Reserved alignment byte (always 0).
    pub reserved: u8,
}

impl TermCell {
    /// Constructs a blank space cell with default attributes and colors.
    pub const fn blank() -> Self {
        Self {
            codepoint: ' ' as u32,
            fg_rgb: 0,
            bg_rgb: 0,
            flags: 0,
            color_mode: 0,
            reserved: 0,
        }
    }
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

/// Cursor coordinates and visibility state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CursorState {
    /// Zero-based column index.
    pub col: u16,
    /// Zero-based row index.
    pub row: u16,
    /// Whether the cursor is visible (`DECTCEM`).
    pub visible: bool,
}

/// Shell integration prompt mark emitted via `OSC 133`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellPromptMark {
    /// Prompt start (`OSC 133 ; A`).
    PromptStart,
    /// Command input start (`OSC 133 ; B`).
    CommandStart,
    /// Command execution start (`OSC 133 ; C`).
    CommandExecuted,
    /// Command finished (`OSC 133 ; D`).
    CommandFinished(Option<i32>),
}

/// Incremental scrollback or viewport search match coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchMatch {
    /// Zero-based line index across scrollback + active screen.
    pub line_index: usize,
    /// Zero-based starting column.
    pub col_start: usize,
    /// Match length in characters.
    pub len: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ParserState {
    Ground,
    Escape,
    Csi,
    Osc,
    OscEscape,
}

/// Clean-room VT100 / xterm-256color / 24-bit Truecolor terminal emulator state machine.
#[derive(Debug, Clone)]
pub struct TerminalEmulator {
    dims: TerminalDimensions,
    cells: Vec<TermCell>,
    alt_cells: Vec<TermCell>,
    in_alt_screen: bool,
    scrollback: VecDeque<Vec<TermCell>>,
    max_scrollback: usize,
    cursor: CursorState,
    saved_cursor: CursorState,
    pen_fg: u32,
    pen_bg: u32,
    pen_flags: u16,
    pen_color_mode: u8,
    dirty_gen: u64,
    row_dirty_gen: Vec<u64>,
    synchronized_output: bool,
    bracketed_paste: bool,
    title: String,
    cwd: Option<String>,
    active_hyperlink: Option<String>,
    last_clipboard_osc52: Option<String>,
    prompt_marks: Vec<(usize, ShellPromptMark)>,
    parser_state: ParserState,
    csi_buf: String,
    osc_buf: String,
    utf8_buf: Vec<u8>,
}

impl TerminalEmulator {
    /// Creates a new terminal emulator with the specified dimensions and default scrollback.
    pub fn new(dims: TerminalDimensions) -> Self {
        Self::with_scrollback(dims, DEFAULT_SCROLLBACK_LINES)
    }

    /// Creates a new terminal emulator with an explicit scrollback line limit.
    pub fn with_scrollback(dims: TerminalDimensions, max_scrollback: usize) -> Self {
        let total = usize::from(dims.cols) * usize::from(dims.rows);
        Self {
            dims,
            cells: vec![TermCell::blank(); total],
            alt_cells: vec![TermCell::blank(); total],
            in_alt_screen: false,
            scrollback: VecDeque::new(),
            max_scrollback,
            cursor: CursorState {
                col: 0,
                row: 0,
                visible: true,
            },
            saved_cursor: CursorState {
                col: 0,
                row: 0,
                visible: true,
            },
            pen_fg: 0,
            pen_bg: 0,
            pen_flags: 0,
            pen_color_mode: 0,
            dirty_gen: 1,
            row_dirty_gen: vec![1; usize::from(dims.rows)],
            synchronized_output: false,
            bracketed_paste: false,
            title: String::new(),
            cwd: None,
            active_hyperlink: None,
            last_clipboard_osc52: None,
            prompt_marks: Vec::new(),
            parser_state: ParserState::Ground,
            csi_buf: String::new(),
            osc_buf: String::new(),
            utf8_buf: Vec::with_capacity(4),
        }
    }

    /// Returns current viewport dimensions.
    pub const fn dimensions(&self) -> TerminalDimensions {
        self.dims
    }

    /// Returns current cursor coordinates and visibility.
    pub const fn cursor(&self) -> CursorState {
        self.cursor
    }

    /// Returns the window title set via `OSC 0` / `OSC 2`.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Returns the last current working directory reported via `OSC 7`.
    pub fn cwd(&self) -> Option<&str> {
        self.cwd.as_deref()
    }

    /// Returns the active `OSC 8` hyperlink URI, if any.
    pub fn active_hyperlink(&self) -> Option<&str> {
        self.active_hyperlink.as_deref()
    }

    /// Returns the most recent `OSC 52` clipboard payload, if any.
    pub fn last_clipboard_osc52(&self) -> Option<&str> {
        self.last_clipboard_osc52.as_deref()
    }

    /// Returns whether bracketed paste (`DEC ?2004`) is active.
    pub const fn bracketed_paste(&self) -> bool {
        self.bracketed_paste
    }

    /// Returns whether `DEC 2026` synchronized output frame batching is active.
    pub const fn synchronized_output(&self) -> bool {
        self.synchronized_output
    }

    /// Returns whether the alternate screen buffer (`DEC ?1049`) is active.
    pub const fn in_alt_screen(&self) -> bool {
        self.in_alt_screen
    }

    /// Returns the recorded `OSC 133` prompt marks.
    pub fn prompt_marks(&self) -> &[(usize, ShellPromptMark)] {
        &self.prompt_marks
    }

    /// Returns the contiguous slice of all packed cells in the active screen buffer.
    pub fn cells(&self) -> &[TermCell] {
        &self.cells
    }

    /// Returns the packed cells for a single zero-based screen row.
    pub fn row_cells(&self, row: u16) -> Option<&[TermCell]> {
        if row >= self.dims.rows {
            return None;
        }
        let cols = usize::from(self.dims.cols);
        let start = usize::from(row) * cols;
        self.cells.get(start..start + cols)
    }

    /// Returns the current frame generation counter (paused while `DEC 2026` is active).
    pub const fn dirty_generation(&self) -> u64 {
        self.dirty_gen
    }

    /// Returns row indices mutated since `since_gen`.
    pub fn dirty_rows_since(&self, since_gen: u64) -> Vec<u16> {
        if self.synchronized_output {
            return Vec::new();
        }
        self.row_dirty_gen
            .iter()
            .enumerate()
            .filter_map(|(idx, &gen_val)| {
                if gen_val > since_gen {
                    u16::try_from(idx).ok()
                } else {
                    None
                }
            })
            .collect()
    }

    /// Returns the number of historical scrollback lines currently stored.
    pub fn scrollback_len(&self) -> usize {
        self.scrollback.len()
    }

    /// Resizes the terminal viewport cleanly, preserving visible content.
    pub fn resize(&mut self, next: TerminalDimensions) {
        if next == self.dims {
            return;
        }
        let old_cols = usize::from(self.dims.cols);
        let old_rows = usize::from(self.dims.rows);
        let new_cols = usize::from(next.cols);
        let new_rows = usize::from(next.rows);

        let mut resized = vec![TermCell::blank(); new_cols * new_rows];
        let copy_rows = old_rows.min(new_rows);
        let copy_cols = old_cols.min(new_cols);
        for r in 0..copy_rows {
            let src_start = r * old_cols;
            let dst_start = r * new_cols;
            resized[dst_start..dst_start + copy_cols]
                .copy_from_slice(&self.cells[src_start..src_start + copy_cols]);
        }

        self.dims = next;
        self.cells = resized;
        self.alt_cells = vec![TermCell::blank(); new_cols * new_rows];
        self.cursor.col = self.cursor.col.min(next.cols.saturating_sub(1));
        self.cursor.row = self.cursor.row.min(next.rows.saturating_sub(1));
        self.row_dirty_gen = vec![0; new_rows];
        self.mark_all_dirty();
    }

    /// Feeds raw UTF-8 + ANSI/VT100/xterm/OSC bytes from a PTY or remote transport into the emulator.
    pub fn feed(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.process_byte(b);
        }
    }

    /// Extracts visible screen text lines (right-trimmed) for diagnostics and accessibility.
    pub fn visible_lines(&self) -> Vec<String> {
        let cols = usize::from(self.dims.cols);
        let rows = usize::from(self.dims.rows);
        let mut out = Vec::with_capacity(rows);
        for r in 0..rows {
            let start = r * cols;
            out.push(cells_to_trimmed_string(&self.cells[start..start + cols]));
        }
        out
    }

    /// Performs literal search across scrollback and active screen rows.
    pub fn search(&self, needle: &str, case_sensitive: bool) -> Vec<SearchMatch> {
        if needle.is_empty() {
            return Vec::new();
        }
        let query = if case_sensitive {
            needle.to_owned()
        } else {
            needle.to_lowercase()
        };
        let mut matches = Vec::new();

        for (line_idx, row) in self.scrollback.iter().enumerate() {
            collect_line_matches(
                line_idx,
                &cells_to_trimmed_string(row),
                &query,
                case_sensitive,
                &mut matches,
            );
        }
        let base = self.scrollback.len();
        for (idx, line) in self.visible_lines().iter().enumerate() {
            collect_line_matches(base + idx, line, &query, case_sensitive, &mut matches);
        }
        matches
    }

    fn process_byte(&mut self, b: u8) {
        match self.parser_state {
            ParserState::Ground => self.process_ground_byte(b),
            ParserState::Escape => self.process_escape_byte(b),
            ParserState::Csi => self.process_csi_byte(b),
            ParserState::Osc => self.process_osc_byte(b),
            ParserState::OscEscape => {
                if b == b'\\' {
                    let osc = std::mem::take(&mut self.osc_buf);
                    self.dispatch_osc(&osc);
                    self.parser_state = ParserState::Ground;
                } else {
                    self.parser_state = ParserState::Ground;
                }
            }
        }
    }

    fn process_ground_byte(&mut self, b: u8) {
        if !self.utf8_buf.is_empty() {
            self.utf8_buf.push(b);
            if let Ok(s) = std::str::from_utf8(&self.utf8_buf) {
                let chars: Vec<char> = s.chars().collect();
                self.utf8_buf.clear();
                for ch in chars {
                    self.put_char(ch);
                }
            } else if self.utf8_buf.len() >= 4 {
                self.utf8_buf.clear();
                self.put_char('\u{FFFD}');
            }
            return;
        }

        match b {
            0x1B => self.parser_state = ParserState::Escape,
            b'\r' => self.cursor.col = 0,
            b'\n' | 0x0B | 0x0C => self.line_feed(),
            0x08 => self.cursor.col = self.cursor.col.saturating_sub(1),
            b'\t' => {
                let next_tab = ((self.cursor.col / 8) + 1) * 8;
                self.cursor.col = next_tab.min(self.dims.cols.saturating_sub(1));
            }
            0x07 | 0x00..=0x1F | 0x7F => {}
            0x20..=0x7E => self.put_char(char::from(b)),
            0x80..=0xFF => self.utf8_buf.push(b),
        }
    }

    fn process_escape_byte(&mut self, b: u8) {
        match b {
            b'[' => {
                self.csi_buf.clear();
                self.parser_state = ParserState::Csi;
            }
            b']' => {
                self.osc_buf.clear();
                self.parser_state = ParserState::Osc;
            }
            b'7' => {
                self.saved_cursor = self.cursor;
                self.parser_state = ParserState::Ground;
            }
            b'8' => {
                self.cursor = self.saved_cursor;
                self.parser_state = ParserState::Ground;
            }
            b'c' => {
                self.reset_state();
                self.parser_state = ParserState::Ground;
            }
            _ => self.parser_state = ParserState::Ground,
        }
    }

    fn process_csi_byte(&mut self, b: u8) {
        if (0x40..=0x7E).contains(&b) {
            let params = std::mem::take(&mut self.csi_buf);
            self.dispatch_csi(&params, char::from(b));
            self.parser_state = ParserState::Ground;
        } else if self.csi_buf.len() < 128 {
            self.csi_buf.push(char::from(b));
        } else {
            self.csi_buf.clear();
            self.parser_state = ParserState::Ground;
        }
    }

    fn process_osc_byte(&mut self, b: u8) {
        match b {
            0x07 => {
                let osc = std::mem::take(&mut self.osc_buf);
                self.dispatch_osc(&osc);
                self.parser_state = ParserState::Ground;
            }
            0x1B => self.parser_state = ParserState::OscEscape,
            _ => {
                if self.osc_buf.len() < 4096 {
                    self.osc_buf.push(char::from(b));
                }
            }
        }
    }

    fn put_char(&mut self, ch: char) {
        let cols = self.dims.cols;
        if self.cursor.col >= cols {
            self.cursor.col = 0;
            self.line_feed();
        }
        let idx = usize::from(self.cursor.row) * usize::from(cols) + usize::from(self.cursor.col);
        if let Some(cell) = self.cells.get_mut(idx) {
            *cell = TermCell {
                codepoint: u32::from(ch),
                fg_rgb: self.pen_fg,
                bg_rgb: self.pen_bg,
                flags: self.pen_flags,
                color_mode: self.pen_color_mode,
                reserved: 0,
            };
            self.mark_row_dirty(self.cursor.row);
        }
        self.cursor.col = self.cursor.col.saturating_add(1);
    }

    fn line_feed(&mut self) {
        if self.cursor.row + 1 >= self.dims.rows {
            self.scroll_up_one();
        } else {
            self.cursor.row += 1;
        }
    }

    fn scroll_up_one(&mut self) {
        let cols = usize::from(self.dims.cols);
        let rows = usize::from(self.dims.rows);
        if rows == 0 || cols == 0 {
            return;
        }
        if !self.in_alt_screen && self.max_scrollback > 0 {
            let evicted = self.cells[..cols].to_vec();
            if self.scrollback.len() >= self.max_scrollback {
                self.scrollback.pop_front();
            }
            self.scrollback.push_back(evicted);
        }
        self.cells.copy_within(cols.., 0);
        let last_start = (rows - 1) * cols;
        self.cells[last_start..].fill(TermCell::blank());
        self.mark_all_dirty();
    }

    fn dispatch_csi(&mut self, raw_params: &str, final_char: char) {
        if let Some(private_params) = raw_params.strip_prefix('?') {
            self.dispatch_dec_private(private_params, final_char);
            return;
        }
        let params: Vec<u16> = if raw_params.is_empty() {
            Vec::new()
        } else {
            raw_params
                .split(';')
                .map(|p| p.parse::<u16>().unwrap_or(0))
                .collect()
        };
        let p0 = params.first().copied().unwrap_or(0);
        let p1 = params.get(1).copied().unwrap_or(0);

        match final_char {
            'A' => self.cursor.row = self.cursor.row.saturating_sub(p0.max(1)),
            'B' => {
                self.cursor.row = self
                    .cursor
                    .row
                    .saturating_add(p0.max(1))
                    .min(self.dims.rows.saturating_sub(1));
            }
            'C' => {
                self.cursor.col = self
                    .cursor
                    .col
                    .saturating_add(p0.max(1))
                    .min(self.dims.cols.saturating_sub(1));
            }
            'D' => self.cursor.col = self.cursor.col.saturating_sub(p0.max(1)),
            'G' => {
                self.cursor.col = p0.saturating_sub(1).min(self.dims.cols.saturating_sub(1));
            }
            'd' => {
                self.cursor.row = p0.saturating_sub(1).min(self.dims.rows.saturating_sub(1));
            }
            'H' | 'f' => {
                let row = p0.max(1).saturating_sub(1);
                let col = p1.max(1).saturating_sub(1);
                self.cursor.row = row.min(self.dims.rows.saturating_sub(1));
                self.cursor.col = col.min(self.dims.cols.saturating_sub(1));
            }
            'J' => self.erase_in_display(p0),
            'K' => self.erase_in_line(p0),
            'm' => self.apply_sgr(&params),
            's' => self.saved_cursor = self.cursor,
            'u' => self.cursor = self.saved_cursor,
            _ => {}
        }
    }

    fn dispatch_dec_private(&mut self, raw_params: &str, final_char: char) {
        let enable = match final_char {
            'h' => true,
            'l' => false,
            _ => return,
        };
        for mode in raw_params.split(';').filter_map(|p| p.parse::<u16>().ok()) {
            match mode {
                25 => self.cursor.visible = enable,
                1049 => self.switch_alt_screen(enable),
                2004 => self.bracketed_paste = enable,
                2026 => {
                    let was_synced = self.synchronized_output;
                    self.synchronized_output = enable;
                    if was_synced && !enable {
                        self.bump_generation();
                    }
                }
                _ => {}
            }
        }
    }

    fn switch_alt_screen(&mut self, enable: bool) {
        if enable == self.in_alt_screen {
            return;
        }
        std::mem::swap(&mut self.cells, &mut self.alt_cells);
        self.in_alt_screen = enable;
        if enable {
            self.cells.fill(TermCell::blank());
            self.cursor.col = 0;
            self.cursor.row = 0;
        }
        self.mark_all_dirty();
    }

    fn erase_in_display(&mut self, mode: u16) {
        let cols = usize::from(self.dims.cols);
        let cur_idx = usize::from(self.cursor.row) * cols + usize::from(self.cursor.col);
        match mode {
            0 => {
                if cur_idx < self.cells.len() {
                    self.cells[cur_idx..].fill(TermCell::blank());
                }
            }
            1 => {
                let end = (cur_idx + 1).min(self.cells.len());
                self.cells[..end].fill(TermCell::blank());
            }
            2 | 3 => {
                self.cells.fill(TermCell::blank());
                if mode == 3 {
                    self.scrollback.clear();
                }
            }
            _ => {}
        }
        self.mark_all_dirty();
    }

    fn erase_in_line(&mut self, mode: u16) {
        let cols = usize::from(self.dims.cols);
        let row_start = usize::from(self.cursor.row) * cols;
        let row_end = row_start + cols;
        let cur_idx = (row_start + usize::from(self.cursor.col)).min(row_end);
        match mode {
            0 => self.cells[cur_idx..row_end].fill(TermCell::blank()),
            1 => self.cells[row_start..cur_idx].fill(TermCell::blank()),
            2 => self.cells[row_start..row_end].fill(TermCell::blank()),
            _ => {}
        }
        self.mark_row_dirty(self.cursor.row);
    }

    fn apply_sgr(&mut self, params: &[u16]) {
        if params.is_empty() {
            self.reset_pen();
            return;
        }
        let mut i = 0;
        while i < params.len() {
            match params[i] {
                0 => self.reset_pen(),
                1 => self.pen_flags |= cell_flags::BOLD,
                2 => self.pen_flags |= cell_flags::DIM,
                3 => self.pen_flags |= cell_flags::ITALIC,
                4 => self.pen_flags |= cell_flags::UNDERLINE,
                7 => self.pen_flags |= cell_flags::INVERSE,
                9 => self.pen_flags |= cell_flags::STRIKETHROUGH,
                22 => self.pen_flags &= !(cell_flags::BOLD | cell_flags::DIM),
                23 => self.pen_flags &= !cell_flags::ITALIC,
                24 => self.pen_flags &= !cell_flags::UNDERLINE,
                27 => self.pen_flags &= !cell_flags::INVERSE,
                29 => self.pen_flags &= !cell_flags::STRIKETHROUGH,
                30..=37 => {
                    self.pen_fg = u32::from(params[i] - 30);
                    self.pen_color_mode =
                        color_mode::pack(color_mode::INDEXED, color_mode::bg(self.pen_color_mode));
                }
                38 => {
                    if let Some((val, mode, consumed)) = parse_extended_sgr_color(&params[i + 1..])
                    {
                        self.pen_fg = val;
                        self.pen_color_mode =
                            color_mode::pack(mode, color_mode::bg(self.pen_color_mode));
                        i += consumed;
                    }
                }
                39 => {
                    self.pen_fg = 0;
                    self.pen_color_mode =
                        color_mode::pack(color_mode::DEFAULT, color_mode::bg(self.pen_color_mode));
                }
                40..=47 => {
                    self.pen_bg = u32::from(params[i] - 40);
                    self.pen_color_mode =
                        color_mode::pack(color_mode::fg(self.pen_color_mode), color_mode::INDEXED);
                }
                48 => {
                    if let Some((val, mode, consumed)) = parse_extended_sgr_color(&params[i + 1..])
                    {
                        self.pen_bg = val;
                        self.pen_color_mode =
                            color_mode::pack(color_mode::fg(self.pen_color_mode), mode);
                        i += consumed;
                    }
                }
                49 => {
                    self.pen_bg = 0;
                    self.pen_color_mode =
                        color_mode::pack(color_mode::fg(self.pen_color_mode), color_mode::DEFAULT);
                }
                90..=97 => {
                    self.pen_fg = u32::from(params[i] - 90 + 8);
                    self.pen_color_mode =
                        color_mode::pack(color_mode::INDEXED, color_mode::bg(self.pen_color_mode));
                }
                100..=107 => {
                    self.pen_bg = u32::from(params[i] - 100 + 8);
                    self.pen_color_mode =
                        color_mode::pack(color_mode::fg(self.pen_color_mode), color_mode::INDEXED);
                }
                _ => {}
            }
            i += 1;
        }
    }

    fn dispatch_osc(&mut self, osc: &str) {
        let Some((code, body)) = osc.split_once(';') else {
            return;
        };
        match code {
            "0" | "2" => body.clone_into(&mut self.title),
            "7" => self.cwd = Some(body.to_owned()),
            "8" => {
                if let Some((_params, uri)) = body.split_once(';') {
                    self.active_hyperlink = if uri.is_empty() {
                        None
                    } else {
                        Some(uri.to_owned())
                    };
                }
            }
            "52" => self.last_clipboard_osc52 = Some(body.to_owned()),
            "133" => {
                let abs_line = self.scrollback.len() + usize::from(self.cursor.row);
                let mark = match body.chars().next() {
                    Some('A') => Some(ShellPromptMark::PromptStart),
                    Some('B') => Some(ShellPromptMark::CommandStart),
                    Some('C') => Some(ShellPromptMark::CommandExecuted),
                    Some('D') => {
                        let code = body
                            .strip_prefix("D;")
                            .and_then(|s| s.split(';').next())
                            .and_then(|s| s.parse::<i32>().ok());
                        Some(ShellPromptMark::CommandFinished(code))
                    }
                    _ => None,
                };
                if let Some(m) = mark {
                    self.prompt_marks.push((abs_line, m));
                }
            }
            _ => {}
        }
    }

    fn reset_pen(&mut self) {
        self.pen_fg = 0;
        self.pen_bg = 0;
        self.pen_flags = 0;
        self.pen_color_mode = 0;
    }

    fn reset_state(&mut self) {
        self.cells.fill(TermCell::blank());
        self.cursor = CursorState {
            col: 0,
            row: 0,
            visible: true,
        };
        self.reset_pen();
        self.mark_all_dirty();
    }

    fn bump_generation(&mut self) {
        self.dirty_gen = self.dirty_gen.saturating_add(1);
    }

    fn mark_row_dirty(&mut self, row: u16) {
        if !self.synchronized_output {
            self.bump_generation();
        }
        if let Some(slot) = self.row_dirty_gen.get_mut(usize::from(row)) {
            *slot = self
                .dirty_gen
                .saturating_add(u64::from(self.synchronized_output));
        }
    }

    fn mark_all_dirty(&mut self) {
        if !self.synchronized_output {
            self.bump_generation();
        }
        let target_gen = self
            .dirty_gen
            .saturating_add(u64::from(self.synchronized_output));
        self.row_dirty_gen.fill(target_gen);
    }
}

fn parse_extended_sgr_color(rest: &[u16]) -> Option<(u32, u8, usize)> {
    match rest.first().copied()? {
        5 => {
            let idx = rest.get(1).copied()?;
            Some((u32::from(idx & 0xFF), color_mode::INDEXED, 2))
        }
        2 => {
            let r = u32::from(rest.get(1).copied()? & 0xFF);
            let g = u32::from(rest.get(2).copied()? & 0xFF);
            let b = u32::from(rest.get(3).copied()? & 0xFF);
            Some(((r << 16) | (g << 8) | b, color_mode::TRUECOLOR, 4))
        }
        _ => None,
    }
}

fn cells_to_trimmed_string(row: &[TermCell]) -> String {
    let mut s = String::with_capacity(row.len());
    for c in row {
        let ch = char::from_u32(c.codepoint).unwrap_or(' ');
        s.push(ch);
    }
    s.trim_end().to_owned()
}

fn collect_line_matches(
    line_idx: usize,
    line: &str,
    query: &str,
    case_sensitive: bool,
    out: &mut Vec<SearchMatch>,
) {
    let hay = if case_sensitive {
        line.to_owned()
    } else {
        line.to_lowercase()
    };
    let mut offset = 0;
    while let Some(pos) = hay[offset..].find(query) {
        let byte_start = offset + pos;
        let col_start = hay[..byte_start].chars().count();
        out.push(SearchMatch {
            line_index: line_idx,
            col_start,
            len: query.chars().count(),
        });
        offset = byte_start + query.len();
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

    #[test]
    fn sgr_truecolor_osc_and_dec2026_synchronized_output() {
        let mut term = TerminalEmulator::new(TerminalDimensions::new(80, 24).unwrap());
        let g0 = term.dirty_generation();

        // Begin DEC 2026 synchronized update: dirty rows held until end-of-frame.
        term.feed(b"\x1b[?2026h\x1b[1;38;2;34;197;94mTermBase\x1b[0m");
        assert!(term.synchronized_output());
        assert_eq!(term.dirty_rows_since(g0), Vec::<u16>::new());

        // End DEC 2026 synchronized update: publishes dirty row cleanly.
        term.feed(b"\x1b[?2026l");
        assert!(!term.synchronized_output());
        assert_eq!(term.dirty_rows_since(g0), vec![0]);

        let row0 = term.row_cells(0).unwrap();
        assert_eq!(row0[0].codepoint, 'T' as u32);
        assert_eq!(row0[0].fg_rgb, 0x0022_C55E);
        assert_eq!(color_mode::fg(row0[0].color_mode), color_mode::TRUECOLOR);
        assert_ne!(row0[0].flags & cell_flags::BOLD, 0);

        // OSC 0 title, OSC 7 CWD, OSC 8 hyperlink, OSC 133 shell prompt mark.
        term.feed(b"\x1b]0;prod-api-01\x07\x1b]7;file://prod-api-01/srv/termbase\x07");
        term.feed(b"\x1b]8;;https://termbase.app\x07link\x1b]8;;\x07\x1b]133;D;0\x07");
        assert_eq!(term.title(), "prod-api-01");
        assert_eq!(term.cwd(), Some("file://prod-api-01/srv/termbase"));
        assert_eq!(term.active_hyperlink(), None);
        assert_eq!(
            term.prompt_marks(),
            &[(0, ShellPromptMark::CommandFinished(Some(0)))]
        );
    }

    #[test]
    fn scrollback_ring_and_search() {
        let mut term =
            TerminalEmulator::with_scrollback(TerminalDimensions::new(40, 3).unwrap(), 10);
        term.feed(b"line-one\r\nline-two\r\nline-three\r\nline-four\r\nline-five");
        assert_eq!(term.scrollback_len(), 2);
        let hits = term.search("LINE-ONE", false);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].line_index, 0);
        assert_eq!(hits[0].col_start, 0);
    }
}
