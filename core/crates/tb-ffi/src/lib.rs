//! Zero-Copy C Terminal Frame ABI + Safe Mode + Live Local PTY FFI bridge
//! consumed directly by Swift 6 (`apple/` Metal/CoreText) and C# WinUI 3 (`windows/`).

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use std::ffi::{CStr, CString, c_char};
use std::ptr;
use std::sync::{Mutex, MutexGuard};

use tb_core::{CORE_VERSION, EnvironmentTier, SafeModeLevel};
use tb_safemode::SafeModeGuard;
use tb_term::{TermCell, TerminalDimensions, TerminalEmulator};

/// ABI version incremented on breaking changes to `include/termbase_ffi.h`.
pub const TERMINAL_FRAME_ABI_VERSION: u32 = 1;

/// Expected byte size of a packed zero-copy terminal cell across FFI.
pub const TERM_CELL_BYTE_SIZE: usize = std::mem::size_of::<TermCell>();

/// Returns the core version string exposed across FFI.
pub const fn core_version() -> &'static str {
    CORE_VERSION
}

/// Opaque handle to a lock-protected [`TerminalEmulator`].
pub struct TbTermHandle {
    inner: Mutex<TerminalEmulator>,
}

/// Zero-copy frame snapshot descriptor returned by [`tb_term_lock_frame`].
#[repr(C)]
pub struct TbTermFrameLease {
    /// Contiguous pointer to `cols * rows` packed 16-byte [`TermCell`] entries.
    pub cells: *const TermCell,
    /// Number of columns.
    pub cols: u16,
    /// Number of rows.
    pub rows: u16,
    /// Zero-based cursor column.
    pub cursor_col: u16,
    /// Zero-based cursor row.
    pub cursor_row: u16,
    /// Non-zero when cursor is visible.
    pub cursor_visible: u8,
    /// Non-zero when alternate screen is active.
    pub in_alt_screen: u8,
    /// Current dirty generation counter.
    pub dirty_gen: u64,
    guard_ptr: *mut MutexGuard<'static, TerminalEmulator>,
}

/// Returns the C ABI version number (`1`).
#[unsafe(no_mangle)]
pub extern "C" fn tb_abi_version() -> u32 {
    TERMINAL_FRAME_ABI_VERSION
}

/// Creates a new `tb-term` terminal emulator instance.
#[unsafe(no_mangle)]
pub extern "C" fn tb_term_new(cols: u16, rows: u16) -> *mut TbTermHandle {
    let Ok(dims) = TerminalDimensions::new(cols.max(1), rows.max(1)) else {
        return ptr::null_mut();
    };
    let handle = Box::new(TbTermHandle {
        inner: Mutex::new(TerminalEmulator::new(dims)),
    });
    Box::into_raw(handle)
}

/// Frees a `TbTermHandle` created by [`tb_term_new`].
///
/// # Safety
/// `handle` must be null or a pointer previously returned by [`tb_term_new`] and not yet freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_term_free(handle: *mut TbTermHandle) {
    if !handle.is_null() {
        unsafe {
            drop(Box::from_raw(handle));
        }
    }
}

/// Feeds raw UTF-8 + VT100/xterm/OSC bytes into the terminal emulator.
///
/// # Safety
/// `handle` must be valid; `data` must point to at least `len` readable bytes when non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_term_feed(handle: *mut TbTermHandle, data: *const u8, len: usize) {
    if handle.is_null() || data.is_null() || len == 0 {
        return;
    }
    let h = unsafe { &*handle };
    let slice = unsafe { std::slice::from_raw_parts(data, len) };
    if let Ok(mut term) = h.inner.lock() {
        term.feed(slice);
    }
}

/// Resizes the terminal viewport dimensions.
///
/// # Safety
/// `handle` must be null or a valid pointer returned by [`tb_term_new`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_term_resize(handle: *mut TbTermHandle, cols: u16, rows: u16) {
    if handle.is_null() {
        return;
    }
    let h = unsafe { &*handle };
    if let Ok(dims) = TerminalDimensions::new(cols.max(1), rows.max(1))
        && let Ok(mut term) = h.inner.lock()
    {
        term.resize(dims);
    }
}

/// Acquires a zero-copy read lease over the contiguous packed [`TermCell`] grid.
/// Callers MUST release the lease with [`tb_term_unlock_frame`].
///
/// # Safety
/// `handle` must remain alive until the returned lease is passed to [`tb_term_unlock_frame`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_term_lock_frame(handle: *mut TbTermHandle) -> TbTermFrameLease {
    if handle.is_null() {
        return empty_lease();
    }
    // Extend lifetime to 'static purely while held across FFI until tb_term_unlock_frame drops it.
    let h: &'static TbTermHandle = unsafe { &*handle };
    let Ok(guard) = h.inner.lock() else {
        return empty_lease();
    };
    let dims = guard.dimensions();
    let cur = guard.cursor();
    let cells = guard.cells().as_ptr();
    let dirty_gen = guard.dirty_generation();
    let in_alt = u8::from(guard.in_alt_screen());
    let boxed_guard = Box::new(guard);
    TbTermFrameLease {
        cells,
        cols: dims.cols,
        rows: dims.rows,
        cursor_col: cur.col,
        cursor_row: cur.row,
        cursor_visible: u8::from(cur.visible),
        in_alt_screen: in_alt,
        dirty_gen,
        guard_ptr: Box::into_raw(boxed_guard),
    }
}

/// Releases a frame lease acquired via [`tb_term_lock_frame`].
///
/// # Safety
/// `lease` must have been returned by [`tb_term_lock_frame`] and must only be unlocked once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_term_unlock_frame(lease: TbTermFrameLease) {
    if !lease.guard_ptr.is_null() {
        unsafe {
            drop(Box::from_raw(lease.guard_ptr));
        }
    }
}

fn empty_lease() -> TbTermFrameLease {
    TbTermFrameLease {
        cells: ptr::null(),
        cols: 0,
        rows: 0,
        cursor_col: 0,
        cursor_row: 0,
        cursor_visible: 0,
        in_alt_screen: 0,
        dirty_gen: 0,
        guard_ptr: ptr::null_mut(),
    }
}

/// Evaluates a shell command through `tb-safemode` and returns a heap-allocated JSON string
/// (must be freed with [`tb_string_free`]).
///
/// `env_tier`: `0 = default`, `1 = local`, `2 = staging`, `3 = production`.
/// `safe_mode_level`: `0 = off`, `1 = alert`, `2 = guarded`.
///
/// # Safety
/// `command_utf8` must be null or a valid NUL-terminated UTF-8 C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_safemode_evaluate_json(
    command_utf8: *const c_char,
    env_tier: u8,
    safe_mode_level: u8,
    biometric_policy: u8,
) -> *mut c_char {
    if command_utf8.is_null() {
        return ptr::null_mut();
    }
    let Ok(cmd) = unsafe { CStr::from_ptr(command_utf8) }.to_str() else {
        return ptr::null_mut();
    };
    let env = match env_tier {
        1 => EnvironmentTier::Local,
        2 => EnvironmentTier::Staging,
        3 => EnvironmentTier::Production,
        _ => EnvironmentTier::Default,
    };
    let level = match safe_mode_level {
        1 => SafeModeLevel::Alert,
        2 => SafeModeLevel::Guarded,
        _ => SafeModeLevel::Off,
    };
    let Ok(guard) = SafeModeGuard::builtin() else {
        return ptr::null_mut();
    };
    let verdict = guard.evaluate(cmd, env, level, biometric_policy != 0);
    let Ok(json) = serde_json::to_string(&verdict) else {
        return ptr::null_mut();
    };
    CString::new(json).map_or(ptr::null_mut(), CString::into_raw)
}

/// Frees a C string previously returned by TermBase FFI functions.
///
/// # Safety
/// `ptr` must be null or a pointer previously returned by [`tb_safemode_evaluate_json`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_string_free(ptr: *mut c_char) {
    if !ptr.is_null() {
        unsafe {
            drop(CString::from_raw(ptr));
        }
    }
}

/// Opaque handle to a live local Unix PTY session.
#[cfg(unix)]
pub struct TbPtyHandle {
    inner: tb_pty::LocalPtySession,
}

/// Spawns a live local PTY shell on Unix (`shell_utf8` may be null to use `$SHELL`).
///
/// # Safety
/// `shell_utf8` must be null or a valid NUL-terminated UTF-8 C string.
#[cfg(unix)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_pty_spawn(
    shell_utf8: *const c_char,
    cols: u16,
    rows: u16,
) -> *mut TbPtyHandle {
    let shell_opt = if shell_utf8.is_null() {
        None
    } else {
        unsafe { CStr::from_ptr(shell_utf8) }.to_str().ok()
    };
    match tb_pty::LocalPtySession::spawn(shell_opt, cols.max(1), rows.max(1)) {
        Ok(session) => Box::into_raw(Box::new(TbPtyHandle { inner: session })),
        Err(_) => ptr::null_mut(),
    }
}

/// Reads available output bytes from the local PTY without blocking. Returns bytes read or `-1` on error.
///
/// # Safety
/// `handle` must be valid and `out_buf` must point to at least `cap` writable bytes.
#[cfg(unix)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_pty_read(
    handle: *mut TbPtyHandle,
    out_buf: *mut u8,
    cap: usize,
) -> isize {
    if handle.is_null() || out_buf.is_null() || cap == 0 {
        return -1;
    }
    let h = unsafe { &*handle };
    let buf = unsafe { std::slice::from_raw_parts_mut(out_buf, cap) };
    match h.inner.read_nonblocking(buf) {
        Ok(n) => isize::try_from(n).unwrap_or(0),
        Err(_) => -1,
    }
}

/// Writes input bytes to the local PTY. Returns `0` on success, `-1` on error.
///
/// # Safety
/// `handle` must be valid and `data` must point to at least `len` readable bytes.
#[cfg(unix)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_pty_write(
    handle: *mut TbPtyHandle,
    data: *const u8,
    len: usize,
) -> i32 {
    if handle.is_null() || data.is_null() {
        return -1;
    }
    let h = unsafe { &*handle };
    let slice = unsafe { std::slice::from_raw_parts(data, len) };
    if h.inner.write_all(slice).is_ok() {
        0
    } else {
        -1
    }
}

/// Resizes the local PTY window (`TIOCSWINSZ`).
///
/// # Safety
/// `handle` must be null or a valid pointer returned by [`tb_pty_spawn`].
#[cfg(unix)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_pty_resize(handle: *mut TbPtyHandle, cols: u16, rows: u16) -> i32 {
    if handle.is_null() {
        return -1;
    }
    let h = unsafe { &*handle };
    if h.inner.resize(cols.max(1), rows.max(1)).is_ok() {
        0
    } else {
        -1
    }
}

/// Closes and frees a local PTY handle cleanly.
///
/// # Safety
/// `handle` must be null or a pointer previously returned by [`tb_pty_spawn`] and not yet freed.
#[cfg(unix)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_pty_free(handle: *mut TbPtyHandle) {
    if !handle.is_null() {
        unsafe {
            drop(Box::from_raw(handle));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ffi_abi_cell_size_and_zero_copy_frame_lease_roundtrip() {
        assert_eq!(tb_abi_version(), 1);
        assert_eq!(TERM_CELL_BYTE_SIZE, 16);
        assert_ne!(core_version(), "");

        let term = tb_term_new(80, 24);
        assert!(!term.is_null());
        let msg = b"Hello TermBase";
        unsafe {
            tb_term_feed(term, msg.as_ptr(), msg.len());
            let lease = tb_term_lock_frame(term);
            assert_eq!(lease.cols, 80);
            assert_eq!(lease.rows, 24);
            assert_eq!((*lease.cells).codepoint, 'H' as u32);
            tb_term_unlock_frame(lease);
            tb_term_free(term);
        }

        let cmd = CString::new("rm -rf /var/lib/postgresql").unwrap();
        unsafe {
            let raw_ptr = tb_safemode_evaluate_json(cmd.as_ptr(), 3, 2, 1);
            assert!(!raw_ptr.is_null());
            let verdict_json = CStr::from_ptr(raw_ptr).to_str().unwrap().to_owned();
            tb_string_free(raw_ptr);
            assert!(verdict_json.contains("Recursive Force Delete"));
        }
    }
}
