//! Zero-Copy C Terminal Frame ABI + Safe Mode + Live Local PTY + Storage + SSH/SFTP +
//! AI + Cloud/Orgs/Invitations/Sync/OTA FFI bridge for native Apple & Windows shells.

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use std::collections::VecDeque;
use std::ffi::{CStr, CString, c_char};
use std::path::PathBuf;
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use serde_json::json;
use tb_account::{PkceRequest, exchange_code};
use tb_ai::{AiProvider, AiRequestConfig, ShellComposeRequest, compose_shell_command};
use tb_cloud_api::CloudApiClient;
use tb_core::{AiPolicy, CORE_VERSION, EnvironmentTier, RdpConfig, SafeModeLevel};
use tb_import::{ImportSourceFormat, discover_local_sources, parse_import, supported_importers};
use tb_rdp::{RdpConnectParams, RdpFramebuffer, RdpInputEvent, RdpMouseButton, RdpSession};
use tb_safemode::SafeModeGuard;
use tb_serial::list_ports;
use tb_sftp::SftpClient;
use tb_ssh::{KnownHostsStore, SshAuth, SshClient, SshConnectParams};
use tb_storage::{
    LocalVaultDocument, delete_local_secret, load_local_secret, load_vault, save_local_secret,
    save_vault_atomic,
};
use tb_term::{TermCell, TerminalDimensions, TerminalEmulator};
use tb_tunnel::{TunnelTelemetry, run_dynamic_socks5, run_local_forward};
use zeroize::Zeroizing;

/// ABI version incremented on breaking changes to `include/termbase_ffi.h`.
pub const TERMINAL_FRAME_ABI_VERSION: u32 = 2;

/// Expected byte size of a packed zero-copy terminal cell across FFI.
pub const TERM_CELL_BYTE_SIZE: usize = std::mem::size_of::<TermCell>();

fn shared_runtime() -> Option<&'static tokio::runtime::Runtime> {
    static RT: OnceLock<Option<tokio::runtime::Runtime>> = OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .thread_stack_size(8 * 1024 * 1024)
            .build()
            .ok()
    })
    .as_ref()
}

fn c_str_to_rust(ptr: *const c_char) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    unsafe { CStr::from_ptr(ptr) }
        .to_str()
        .ok()
        .map(ToOwned::to_owned)
}

fn rust_to_c_string(s: String) -> *mut c_char {
    CString::new(s).map_or(ptr::null_mut(), CString::into_raw)
}

fn err_json(msg: impl std::fmt::Display) -> *mut c_char {
    rust_to_c_string(json!({ "ok": false, "error": msg.to_string() }).to_string())
}

fn default_vault_path() -> PathBuf {
    if let Ok(p) = std::env::var("TERMBASE_VAULT_PATH")
        && !p.trim().is_empty()
    {
        return PathBuf::from(p);
    }
    let home = std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .unwrap_or_else(|_| ".".to_owned());
    PathBuf::from(home)
        .join(".config")
        .join("termbase")
        .join("vault.json")
}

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

/// Returns the C ABI version number (`2`).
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
    Box::into_raw(Box::new(TbTermHandle {
        inner: Mutex::new(TerminalEmulator::new(dims)),
    }))
}

/// Frees a `TbTermHandle` created by [`tb_term_new`].
///
/// # Safety
/// `handle` must be null or previously returned by [`tb_term_new`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_term_free(handle: *mut TbTermHandle) {
    if !handle.is_null() {
        unsafe { drop(Box::from_raw(handle)) };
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
///
/// # Safety
/// `handle` must remain alive until [`tb_term_unlock_frame`] is called.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_term_lock_frame(handle: *mut TbTermHandle) -> TbTermFrameLease {
    if handle.is_null() {
        return empty_lease();
    }
    let h: &'static TbTermHandle = unsafe { &*handle };
    let Ok(guard) = h.inner.lock() else {
        return empty_lease();
    };
    let dims = guard.dimensions();
    let cur = guard.cursor();
    let cells = guard.cells().as_ptr();
    let dirty_gen = guard.dirty_generation();
    let in_alt = u8::from(guard.in_alt_screen());
    TbTermFrameLease {
        cells,
        cols: dims.cols,
        rows: dims.rows,
        cursor_col: cur.col,
        cursor_row: cur.row,
        cursor_visible: u8::from(cur.visible),
        in_alt_screen: in_alt,
        dirty_gen,
        guard_ptr: Box::into_raw(Box::new(guard)),
    }
}

/// Releases a frame lease acquired via [`tb_term_lock_frame`].
///
/// # Safety
/// `lease` must only be unlocked once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_term_unlock_frame(lease: TbTermFrameLease) {
    if !lease.guard_ptr.is_null() {
        unsafe { drop(Box::from_raw(lease.guard_ptr)) };
    }
}

/// Pointer-out variant of [`tb_term_lock_frame`] avoiding struct-by-value ABI edge cases on Windows.
///
/// # Safety
/// `handle` must remain alive until [`tb_term_unlock_frame_ptr`] is called; `out_lease` must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_term_lock_frame_out(
    handle: *mut TbTermHandle,
    out_lease: *mut TbTermFrameLease,
) -> i32 {
    if out_lease.is_null() {
        return -1;
    }
    let lease = unsafe { tb_term_lock_frame(handle) };
    let ok = !lease.cells.is_null() && lease.cols > 0 && lease.rows > 0;
    unsafe { out_lease.write(lease) };
    if ok { 0 } else { -1 }
}

/// Pointer variant of [`tb_term_unlock_frame`] zeroing `guard_ptr` to prevent double-free.
///
/// # Safety
/// `lease` must point to a [`TbTermFrameLease`] acquired from [`tb_term_lock_frame_out`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_term_unlock_frame_ptr(lease: *mut TbTermFrameLease) {
    if lease.is_null() {
        return;
    }
    let guard_ptr = unsafe { (*lease).guard_ptr };
    if !guard_ptr.is_null() {
        unsafe {
            (*lease).guard_ptr = ptr::null_mut();
            drop(Box::from_raw(guard_ptr));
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

/// Evaluates a shell command through `tb-safemode` and returns JSON.
///
/// # Safety
/// `command_utf8` must be null or valid UTF-8 C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_safemode_evaluate_json(
    command_utf8: *const c_char,
    env_tier: u8,
    safe_mode_level: u8,
    biometric_policy: u8,
) -> *mut c_char {
    let Some(cmd) = c_str_to_rust(command_utf8) else {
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
    let verdict = guard.evaluate(&cmd, env, level, biometric_policy != 0);
    serde_json::to_string(&verdict).map_or(ptr::null_mut(), rust_to_c_string)
}

/// Returns the default local `0600` vault file path.
#[unsafe(no_mangle)]
pub extern "C" fn tb_storage_default_path() -> *mut c_char {
    rust_to_c_string(default_vault_path().to_string_lossy().into_owned())
}

/// Loads `LocalVaultDocument` JSON from `path_utf8` (or default path if null).
///
/// # Safety
/// `path_utf8` must be null or valid UTF-8 C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_storage_load_json(path_utf8: *const c_char) -> *mut c_char {
    let path = c_str_to_rust(path_utf8).map_or_else(default_vault_path, PathBuf::from);
    match load_vault(&path) {
        Ok(doc) => serde_json::to_string(&doc).map_or_else(err_json, rust_to_c_string),
        Err(e) => err_json(e),
    }
}

/// Atomically persists a `LocalVaultDocument` JSON string with `0600` permissions.
///
/// # Safety
/// `path_utf8` may be null; `json_utf8` must be valid UTF-8 JSON.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_storage_save_json(
    path_utf8: *const c_char,
    json_utf8: *const c_char,
) -> *mut c_char {
    let Some(raw) = c_str_to_rust(json_utf8) else {
        return err_json("missing json payload");
    };
    let doc: LocalVaultDocument = match serde_json::from_str(&raw) {
        Ok(d) => d,
        Err(e) => return err_json(e),
    };
    let path = c_str_to_rust(path_utf8).map_or_else(default_vault_path, PathBuf::from);
    match save_vault_atomic(&path, &doc) {
        Ok(()) => {
            rust_to_c_string(json!({ "ok": true, "path": path.to_string_lossy() }).to_string())
        }
        Err(e) => err_json(e),
    }
}

/// Encrypts and saves a secret in TermBase's self-contained AES-256-GCM `secrets.tbvault`.
///
/// # Safety
/// `vault_path_utf8` may be null; `namespace_utf8`, `account_utf8`, and `value_utf8` must be valid UTF-8.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_secret_set_json(
    vault_path_utf8: *const c_char,
    namespace_utf8: *const c_char,
    account_utf8: *const c_char,
    value_utf8: *const c_char,
) -> *mut c_char {
    let (Some(ns), Some(acct), Some(val)) = (
        c_str_to_rust(namespace_utf8),
        c_str_to_rust(account_utf8),
        c_str_to_rust(value_utf8),
    ) else {
        return err_json("namespace, account, and value are required");
    };
    let path = c_str_to_rust(vault_path_utf8).map_or_else(default_vault_path, PathBuf::from);
    let secret = Zeroizing::new(val);
    match save_local_secret(&path, &ns, &acct, &secret) {
        Ok(()) => rust_to_c_string(json!({ "ok": true }).to_string()),
        Err(e) => err_json(e),
    }
}

/// Decrypts and retrieves a secret from TermBase's self-contained AES-256-GCM `secrets.tbvault`.
///
/// # Safety
/// `vault_path_utf8` may be null; `namespace_utf8` and `account_utf8` must be valid UTF-8.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_secret_get_json(
    vault_path_utf8: *const c_char,
    namespace_utf8: *const c_char,
    account_utf8: *const c_char,
) -> *mut c_char {
    let (Some(ns), Some(acct)) = (c_str_to_rust(namespace_utf8), c_str_to_rust(account_utf8))
    else {
        return err_json("namespace and account are required");
    };
    let path = c_str_to_rust(vault_path_utf8).map_or_else(default_vault_path, PathBuf::from);
    match load_local_secret(&path, &ns, &acct) {
        Ok(Some(val)) => rust_to_c_string(json!({ "ok": true, "value": val.as_str() }).to_string()),
        Ok(None) => {
            rust_to_c_string(json!({ "ok": true, "value": serde_json::Value::Null }).to_string())
        }
        Err(e) => err_json(e),
    }
}

/// Deletes a secret entry from TermBase's self-contained AES-256-GCM `secrets.tbvault`.
///
/// # Safety
/// `vault_path_utf8` may be null; `namespace_utf8` and `account_utf8` must be valid UTF-8.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_secret_delete_json(
    vault_path_utf8: *const c_char,
    namespace_utf8: *const c_char,
    account_utf8: *const c_char,
) -> *mut c_char {
    let (Some(ns), Some(acct)) = (c_str_to_rust(namespace_utf8), c_str_to_rust(account_utf8))
    else {
        return err_json("namespace and account are required");
    };
    let path = c_str_to_rust(vault_path_utf8).map_or_else(default_vault_path, PathBuf::from);
    match delete_local_secret(&path, &ns, &acct) {
        Ok(()) => rust_to_c_string(json!({ "ok": true }).to_string()),
        Err(e) => err_json(e),
    }
}

/// Returns the catalog of all supported competitor importers (Termius, PuTTY, MobaXterm, OpenSSH, Tabby, SecureCRT, Royal TSX, mRemoteNG, Electerm, iTerm2, RDP).
#[unsafe(no_mangle)]
pub extern "C" fn tb_import_formats_json() -> *mut c_char {
    serde_json::to_string(&json!({ "ok": true, "formats": supported_importers() }))
        .map_or_else(err_json, rust_to_c_string)
}

/// Discovers well-known local config files (`~/.ssh/config`, Tabby, PuTTY, iTerm2) for one-click import.
#[unsafe(no_mangle)]
pub extern "C" fn tb_import_discover_local_json() -> *mut c_char {
    serde_json::to_string(&json!({ "ok": true, "sources": discover_local_sources() }))
        .map_or_else(err_json, rust_to_c_string)
}

/// Parses a competitor connection export payload into clean-room TermBase `Host` and `TunnelRule` JSON.
///
/// # Safety
/// `content_utf8` must be a valid NUL-terminated UTF-8 C string. `format_utf8`, `filename_utf8`, and `vault_id_utf8` may be null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_import_parse_json(
    format_utf8: *const c_char,
    content_utf8: *const c_char,
    filename_utf8: *const c_char,
    vault_id_utf8: *const c_char,
) -> *mut c_char {
    let Some(content) = c_str_to_rust(content_utf8) else {
        return err_json("content is required");
    };
    let fmt_slug = c_str_to_rust(format_utf8).unwrap_or_else(|| "auto".to_owned());
    let Some(fmt) = ImportSourceFormat::from_slug(&fmt_slug) else {
        return err_json(format!("unsupported import format `{fmt_slug}`"));
    };
    let filename = c_str_to_rust(filename_utf8).filter(|s| !s.trim().is_empty());
    let vault_id = c_str_to_rust(vault_id_utf8)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "personal".to_owned());

    match parse_import(fmt, &content, filename.as_deref(), &vault_id) {
        Ok(summary) => {
            let detected = summary.detected_format.unwrap_or(fmt);
            serde_json::to_string(&json!({
                "ok": true,
                "detected_format": detected.id(),
                "detected_format_name": detected.display_name(),
                "hosts": summary.hosts,
                "tunnels": summary.tunnels,
                "warnings": summary.warnings
            }))
            .map_or_else(err_json, rust_to_c_string)
        }
        Err(e) => err_json(e),
    }
}

/// Enumerates OS serial ports as JSON.
#[unsafe(no_mangle)]
pub extern "C" fn tb_serial_list_ports_json() -> *mut c_char {
    match list_ports() {
        Ok(ports) => serde_json::to_string(&json!({ "ok": true, "ports": ports }))
            .map_or_else(err_json, rust_to_c_string),
        Err(e) => err_json(e),
    }
}

/// Runs a non-interactive SSH command via `tb-ssh` and returns JSON `{ok, stdout, stderr, exit_code, fingerprint}`.
///
/// # Safety
/// All non-null pointers must be valid NUL-terminated UTF-8 C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_ssh_exec_json(
    host_utf8: *const c_char,
    port: u16,
    user_utf8: *const c_char,
    password_utf8: *const c_char,
    key_pem_utf8: *const c_char,
    command_utf8: *const c_char,
) -> *mut c_char {
    let (Some(host), Some(user), Some(cmd)) = (
        c_str_to_rust(host_utf8),
        c_str_to_rust(user_utf8),
        c_str_to_rust(command_utf8),
    ) else {
        return err_json("host, user, and command are required");
    };
    let auth = if let Some(pem) = c_str_to_rust(key_pem_utf8)
        && !pem.is_empty()
    {
        SshAuth::PrivateKey {
            pem: Zeroizing::new(pem),
            passphrase: None,
        }
    } else if let Some(pw) = c_str_to_rust(password_utf8)
        && !pw.is_empty()
    {
        SshAuth::Password(Zeroizing::new(pw))
    } else {
        SshAuth::None
    };
    let Some(rt) = shared_runtime() else {
        return err_json("tokio runtime unavailable");
    };
    let kh_path = default_vault_path().with_file_name("known_hosts.json");
    let store = Arc::new(tokio::sync::Mutex::new(
        KnownHostsStore::load(&kh_path).unwrap_or_default(),
    ));
    let res = rt.block_on(async {
        let ssh = SshClient::connect(
            SshConnectParams {
                host,
                port: if port == 0 { 22 } else { port },
                username: user,
                auth,
                accept_new_host_key: true,
                timeout: Duration::from_secs(20),
            },
            Arc::clone(&store),
        )
        .await?;
        let fp = ssh.host_key_fingerprint().map(ToOwned::to_owned);
        let out = ssh.exec(&cmd).await?;
        let _ = ssh.disconnect().await;
        Ok::<_, tb_core::TermBaseError>((out, fp))
    });
    if let Ok(guard) = store.try_lock() {
        let _ = guard.save(&kh_path);
    }
    match res {
        Ok((out, fp)) => rust_to_c_string(
            json!({
                "ok": true,
                "stdout": out.stdout,
                "stderr": out.stderr,
                "exit_code": out.exit_code,
                "fingerprint": fp
            })
            .to_string(),
        ),
        Err(e) => err_json(e),
    }
}

/// Lists a remote directory over real SFTP (`tb-sftp`) using password or SSH private key auth.
///
/// # Safety
/// All non-null pointers must be valid NUL-terminated UTF-8 C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_sftp_list_auth_json(
    host_utf8: *const c_char,
    port: u16,
    user_utf8: *const c_char,
    password_utf8: *const c_char,
    key_pem_utf8: *const c_char,
    remote_path_utf8: *const c_char,
) -> *mut c_char {
    let (Some(host), Some(user), Some(path)) = (
        c_str_to_rust(host_utf8),
        c_str_to_rust(user_utf8),
        c_str_to_rust(remote_path_utf8),
    ) else {
        return err_json("host, user, and path are required");
    };
    let auth = build_ssh_auth(password_utf8, key_pem_utf8);
    let Some(rt) = shared_runtime() else {
        return err_json("tokio runtime unavailable");
    };
    let kh_path = default_vault_path().with_file_name("known_hosts.json");
    let store = Arc::new(tokio::sync::Mutex::new(
        KnownHostsStore::load(&kh_path).unwrap_or_default(),
    ));
    let res = rt.block_on(async {
        let ssh = SshClient::connect(
            SshConnectParams {
                host,
                port: if port == 0 { 22 } else { port },
                username: user,
                auth,
                accept_new_host_key: true,
                timeout: Duration::from_secs(20),
            },
            Arc::clone(&store),
        )
        .await?;
        let sftp = SftpClient::open(&ssh).await?;
        let entries = sftp.list_dir(&path).await?;
        let _ = sftp.close().await;
        let _ = ssh.disconnect().await;
        Ok::<_, tb_core::TermBaseError>(entries)
    });
    if let Ok(guard) = store.try_lock() {
        let _ = guard.save(&kh_path);
    }
    match res {
        Ok(entries) => rust_to_c_string(json!({ "ok": true, "entries": entries }).to_string()),
        Err(e) => err_json(e),
    }
}

/// Lists a remote directory over real SFTP (`tb-sftp`) and returns JSON entries.
///
/// # Safety
/// All non-null pointers must be valid NUL-terminated UTF-8 C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_sftp_list_json(
    host_utf8: *const c_char,
    port: u16,
    user_utf8: *const c_char,
    password_utf8: *const c_char,
    remote_path_utf8: *const c_char,
) -> *mut c_char {
    unsafe {
        tb_sftp_list_auth_json(
            host_utf8,
            port,
            user_utf8,
            password_utf8,
            ptr::null(),
            remote_path_utf8,
        )
    }
}

/// Generates a fresh OpenSSH Ed25519 keypair in pure Rust for TermBase's Keychain vault.
///
/// # Safety
/// `comment_utf8` may be null or a valid NUL-terminated UTF-8 C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_ssh_keygen_ed25519_json(comment_utf8: *const c_char) -> *mut c_char {
    let comment = c_str_to_rust(comment_utf8).unwrap_or_default();
    match tb_ssh::generate_ed25519_keypair(&comment) {
        Ok(kp) => rust_to_c_string(
            json!({
                "ok": true,
                "private_key_pem": kp.private_key_pem.as_str(),
                "public_key_openssh": kp.public_key_openssh,
                "fingerprint": kp.fingerprint_sha256,
            })
            .to_string(),
        ),
        Err(e) => err_json(e),
    }
}

/// Synthesizes a shell command via `tb-ai` (and checks it with `tb-safemode`).
///
/// # Safety
/// All non-null pointers must be valid NUL-terminated UTF-8 C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_ai_complete_json(
    provider_utf8: *const c_char,
    api_key_utf8: *const c_char,
    base_url_utf8: *const c_char,
    prompt_utf8: *const c_char,
    env_tier: u8,
) -> *mut c_char {
    let Some(prompt) = c_str_to_rust(prompt_utf8) else {
        return err_json("prompt is required");
    };
    let provider = match c_str_to_rust(provider_utf8).as_deref() {
        Some("openai") => AiProvider::OpenAi,
        Some("gemini") => AiProvider::Gemini,
        Some("claude") => AiProvider::Claude,
        Some("ollama") => AiProvider::Ollama,
        _ => AiProvider::CloudflareFreeRelay,
    };
    let env = match env_tier {
        1 => EnvironmentTier::Local,
        2 => EnvironmentTier::Staging,
        3 => EnvironmentTier::Production,
        _ => EnvironmentTier::Default,
    };
    let Some(rt) = shared_runtime() else {
        return err_json("tokio runtime unavailable");
    };
    let cfg = AiRequestConfig {
        provider,
        api_key: c_str_to_rust(api_key_utf8)
            .filter(|s| !s.is_empty())
            .map(Zeroizing::new),
        base_url: c_str_to_rust(base_url_utf8).filter(|s| !s.is_empty()),
        model: None,
    };
    let req = ShellComposeRequest {
        prompt,
        target_os: std::env::consts::OS.to_owned(),
        target_shell: "zsh".to_owned(),
        environment: env,
        safe_mode_level: if env == EnvironmentTier::Production {
            SafeModeLevel::Guarded
        } else {
            SafeModeLevel::Alert
        },
        ai_policy: AiPolicy::Always,
        user_approved_context: true,
    };
    match rt.block_on(compose_shell_command(&cfg, &req)) {
        Ok(res) => serde_json::to_string(&res).map_or_else(err_json, rust_to_c_string),
        Err(e) => err_json(e),
    }
}

/// Generates an OAuth2 PKCE S256 transaction JSON (`authorize_url`, `state`, `code_verifier`).
///
/// # Safety
/// All non-null pointers must be valid NUL-terminated UTF-8 C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_pkce_generate_json(
    api_origin_utf8: *const c_char,
    client_id_utf8: *const c_char,
    redirect_uri_utf8: *const c_char,
    provider_utf8: *const c_char,
) -> *mut c_char {
    let (Some(origin), Some(client_id), Some(redirect_uri)) = (
        c_str_to_rust(api_origin_utf8),
        c_str_to_rust(client_id_utf8),
        c_str_to_rust(redirect_uri_utf8),
    ) else {
        return err_json("origin, client_id, and redirect_uri are required");
    };
    let provider = c_str_to_rust(provider_utf8);
    match PkceRequest::generate(&origin, &client_id, &redirect_uri, provider.as_deref()) {
        Ok(req) => serde_json::to_string(&req).map_or_else(err_json, rust_to_c_string),
        Err(e) => err_json(e),
    }
}

/// Exchanges an OAuth2 PKCE authorization code via `POST /oauth/token`.
///
/// # Safety
/// All non-null pointers must be valid NUL-terminated UTF-8 C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_pkce_exchange_json(
    api_origin_utf8: *const c_char,
    client_id_utf8: *const c_char,
    code_utf8: *const c_char,
    redirect_uri_utf8: *const c_char,
    verifier_utf8: *const c_char,
) -> *mut c_char {
    let (Some(origin), Some(cid), Some(code), Some(redir), Some(ver)) = (
        c_str_to_rust(api_origin_utf8),
        c_str_to_rust(client_id_utf8),
        c_str_to_rust(code_utf8),
        c_str_to_rust(redirect_uri_utf8),
        c_str_to_rust(verifier_utf8),
    ) else {
        return err_json("missing PKCE exchange parameter");
    };
    let Some(rt) = shared_runtime() else {
        return err_json("tokio runtime unavailable");
    };
    match rt.block_on(exchange_code(&origin, &cid, &code, &redir, &ver)) {
        Ok(tok) => serde_json::to_string(&tok).map_or_else(err_json, rust_to_c_string),
        Err(e) => err_json(e),
    }
}

/// Rotates a single-use OAuth2 refresh token via `POST /oauth/token` (`grant_type=refresh_token`).
///
/// # Safety
/// All non-null pointers must be valid NUL-terminated UTF-8 C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_oauth_refresh_json(
    api_origin_utf8: *const c_char,
    client_id_utf8: *const c_char,
    refresh_token_utf8: *const c_char,
) -> *mut c_char {
    let (Some(origin), Some(cid), Some(refresh_tok)) = (
        c_str_to_rust(api_origin_utf8),
        c_str_to_rust(client_id_utf8),
        c_str_to_rust(refresh_token_utf8),
    ) else {
        return err_json("origin, client_id, and refresh_token are required");
    };
    let Some(rt) = shared_runtime() else {
        return err_json("tokio runtime unavailable");
    };
    let res = rt.block_on(async {
        let client = CloudApiClient::new(&origin)?;
        client.refresh_token(&cid, &refresh_tok).await
    });
    match res {
        Ok(tok) => serde_json::to_string(&tok).map_or_else(err_json, rust_to_c_string),
        Err(e) => err_json(e),
    }
}

/// Checks for signed Ed25519 OTA updates via `GET /v2/updates/check`.
///
/// # Safety
/// All non-null pointers must be valid NUL-terminated UTF-8 C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_updates_check_json(
    api_origin_utf8: *const c_char,
    platform_utf8: *const c_char,
    arch_utf8: *const c_char,
    current_version_utf8: *const c_char,
) -> *mut c_char {
    let (Some(origin), Some(platform), Some(arch), Some(ver)) = (
        c_str_to_rust(api_origin_utf8),
        c_str_to_rust(platform_utf8),
        c_str_to_rust(arch_utf8),
        c_str_to_rust(current_version_utf8),
    ) else {
        return err_json("origin, platform, arch, and current_version are required");
    };
    let Some(rt) = shared_runtime() else {
        return err_json("tokio runtime unavailable");
    };
    let res = rt.block_on(async {
        let client = CloudApiClient::new(&origin)?;
        client.check_updates(&platform, &arch, &ver).await
    });
    match res {
        Ok(resp) => serde_json::to_string(&resp).map_or_else(err_json, rust_to_c_string),
        Err(e) => err_json(e),
    }
}

/// Checks `/v2/updates/latest` with monotonic build number and optional preferred artifact format,
/// cryptographically verifying the Ed25519 signature against `/v2/entitlement-keys` JWKS.
/// Returns JSON `{ "response": OtaUpdateCheckResponse, "signature_verified": bool }`.
///
/// # Safety
/// All non-null pointers must be valid NUL-terminated UTF-8 C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_updates_check_verified_json(
    api_origin_utf8: *const c_char,
    platform_utf8: *const c_char,
    arch_utf8: *const c_char,
    current_version_utf8: *const c_char,
    current_build: u64,
    preferred_format_utf8: *const c_char,
) -> *mut c_char {
    let (Some(origin), Some(platform), Some(arch), Some(ver)) = (
        c_str_to_rust(api_origin_utf8),
        c_str_to_rust(platform_utf8),
        c_str_to_rust(arch_utf8),
        c_str_to_rust(current_version_utf8),
    ) else {
        return err_json("origin, platform, arch, and current_version are required");
    };
    let preferred_format = c_str_to_rust(preferred_format_utf8).filter(|s| !s.trim().is_empty());
    let Some(rt) = shared_runtime() else {
        return err_json("tokio runtime unavailable");
    };
    let build_opt = if current_build > 0 {
        Some(current_build)
    } else {
        None
    };
    let res = rt.block_on(async {
        let client = CloudApiClient::new(&origin)?;
        client
            .check_and_verify_updates_with_format(
                &platform,
                &arch,
                &ver,
                build_opt,
                preferred_format.as_deref(),
            )
            .await
    });
    match res {
        Ok((resp, verified)) => serde_json::to_string(&serde_json::json!({
            "response": resp,
            "signature_verified": verified,
        }))
        .map_or_else(err_json, rust_to_c_string),
        Err(e) => err_json(e),
    }
}

/// Fetches `/v2/me` for the signed-in bearer token.
///
/// # Safety
/// All non-null pointers must be valid NUL-terminated UTF-8 C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_cloud_get_me_json(
    api_origin_utf8: *const c_char,
    bearer_utf8: *const c_char,
) -> *mut c_char {
    cloud_get_helper(api_origin_utf8, bearer_utf8, |c, t| {
        Box::pin(async move { c.get_me(&t).await })
    })
}

/// Fetches `/v2/orgs` for the signed-in bearer token.
///
/// # Safety
/// All non-null pointers must be valid NUL-terminated UTF-8 C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_cloud_list_orgs_json(
    api_origin_utf8: *const c_char,
    bearer_utf8: *const c_char,
) -> *mut c_char {
    cloud_get_helper(api_origin_utf8, bearer_utf8, |c, t| {
        Box::pin(async move { c.list_orgs(&t).await })
    })
}

/// Probes `GET /healthz` on any primary or self-hosted server to classify online vs
/// private/unreachable (e.g. corporate VPN or LAN only) without hanging the UI thread.
///
/// # Safety
/// `api_origin_utf8` must be a valid NUL-terminated UTF-8 C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_cloud_probe_server_json(api_origin_utf8: *const c_char) -> *mut c_char {
    let Some(origin) = c_str_to_rust(api_origin_utf8) else {
        return err_json("origin is required");
    };
    let Some(rt) = shared_runtime() else {
        return err_json("tokio runtime unavailable");
    };
    let report = rt.block_on(async {
        match CloudApiClient::new(&origin) {
            Ok(client) => client.probe_reachability().await,
            Err(e) => tb_cloud_api::ServerReachabilityReport {
                reachable: false,
                origin: origin.clone(),
                profile: None,
                version: None,
                latency_ms: 0,
                is_private_or_unreachable: true,
                status_label: "Invalid URL".to_owned(),
                detail: Some(e.to_string()),
            },
        }
    });
    serde_json::to_string(&report).map_or_else(err_json, rust_to_c_string)
}

/// Fetches `/v2/account/linked-servers` (self-hosted servers saved to the user's primary account).
///
/// # Safety
/// All non-null pointers must be valid NUL-terminated UTF-8 C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_cloud_list_linked_servers_json(
    api_origin_utf8: *const c_char,
    bearer_utf8: *const c_char,
) -> *mut c_char {
    cloud_get_helper(api_origin_utf8, bearer_utf8, |c, t| {
        Box::pin(async move { c.list_linked_servers(&t).await })
    })
}

/// Saves or updates a self-hosted server bookmark on the primary account via `POST /v2/account/linked-servers`.
///
/// # Safety
/// All non-null pointers must be valid NUL-terminated UTF-8 C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_cloud_add_linked_server_json(
    api_origin_utf8: *const c_char,
    bearer_utf8: *const c_char,
    server_origin_utf8: *const c_char,
    label_utf8: *const c_char,
    include_personal_vault: u8,
) -> *mut c_char {
    let (Some(origin), Some(tok), Some(srv_origin)) = (
        c_str_to_rust(api_origin_utf8),
        c_str_to_rust(bearer_utf8),
        c_str_to_rust(server_origin_utf8),
    ) else {
        return err_json("origin, bearer token, and server_origin required");
    };
    let label = c_str_to_rust(label_utf8).unwrap_or_default();
    let Some(rt) = shared_runtime() else {
        return err_json("tokio runtime unavailable");
    };
    let res = rt.block_on(async {
        let client = CloudApiClient::new(&origin)?;
        client
            .add_linked_server(&tok, &srv_origin, &label, include_personal_vault != 0)
            .await
    });
    match res {
        Ok(v) => rust_to_c_string(v.to_string()),
        Err(e) => err_json(e),
    }
}

/// Updates a saved linked server via `PATCH /v2/account/linked-servers/{server_id}`.
/// Pass `include_personal_vault = -1` to leave unchanged, `0` for false, `1` for true.
///
/// # Safety
/// All non-null pointers must be valid NUL-terminated UTF-8 C strings (`label_utf8` may be null/empty).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_cloud_update_linked_server_json(
    api_origin_utf8: *const c_char,
    bearer_utf8: *const c_char,
    server_id_utf8: *const c_char,
    label_utf8: *const c_char,
    include_personal_vault: i8,
) -> *mut c_char {
    let (Some(origin), Some(tok), Some(server_id)) = (
        c_str_to_rust(api_origin_utf8),
        c_str_to_rust(bearer_utf8),
        c_str_to_rust(server_id_utf8),
    ) else {
        return err_json("origin, bearer token, and server_id required");
    };
    let label = c_str_to_rust(label_utf8).filter(|s| !s.trim().is_empty());
    let inc = match include_personal_vault {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    };
    let Some(rt) = shared_runtime() else {
        return err_json("tokio runtime unavailable");
    };
    let res = rt.block_on(async {
        let client = CloudApiClient::new(&origin)?;
        client
            .update_linked_server(&tok, &server_id, label.as_deref(), inc)
            .await
    });
    match res {
        Ok(v) => rust_to_c_string(v.to_string()),
        Err(e) => err_json(e),
    }
}

/// Removes a linked server bookmark via `DELETE /v2/account/linked-servers/{server_id}`.
///
/// # Safety
/// All non-null pointers must be valid NUL-terminated UTF-8 C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_cloud_delete_linked_server_json(
    api_origin_utf8: *const c_char,
    bearer_utf8: *const c_char,
    server_id_utf8: *const c_char,
) -> *mut c_char {
    let (Some(origin), Some(tok), Some(server_id)) = (
        c_str_to_rust(api_origin_utf8),
        c_str_to_rust(bearer_utf8),
        c_str_to_rust(server_id_utf8),
    ) else {
        return err_json("origin, bearer token, and server_id required");
    };
    let Some(rt) = shared_runtime() else {
        return err_json("tokio runtime unavailable");
    };
    let res = rt.block_on(async {
        let client = CloudApiClient::new(&origin)?;
        client.delete_linked_server(&tok, &server_id).await
    });
    match res {
        Ok(()) => rust_to_c_string(json!({ "ok": true }).to_string()),
        Err(e) => err_json(e),
    }
}

/// Fetches `/v2/invitations` (unified incoming org/team invitations).
///
/// # Safety
/// All non-null pointers must be valid NUL-terminated UTF-8 C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_cloud_list_invitations_json(
    api_origin_utf8: *const c_char,
    bearer_utf8: *const c_char,
) -> *mut c_char {
    cloud_get_helper(api_origin_utf8, bearer_utf8, |c, t| {
        Box::pin(async move { c.list_incoming_invitations(&t).await })
    })
}

/// Accepts an incoming org or team invitation (`kind` = `"org"` or `"team"`).
///
/// # Safety
/// All non-null pointers must be valid NUL-terminated UTF-8 C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_cloud_accept_invitation_json(
    api_origin_utf8: *const c_char,
    bearer_utf8: *const c_char,
    kind_utf8: *const c_char,
    invitation_id_utf8: *const c_char,
) -> *mut c_char {
    let (Some(origin), Some(tok), Some(kind), Some(id)) = (
        c_str_to_rust(api_origin_utf8),
        c_str_to_rust(bearer_utf8),
        c_str_to_rust(kind_utf8),
        c_str_to_rust(invitation_id_utf8),
    ) else {
        return err_json("missing invitation parameters");
    };
    let Some(rt) = shared_runtime() else {
        return err_json("tokio runtime unavailable");
    };
    let res = rt.block_on(async {
        let client = CloudApiClient::new(&origin)?;
        client.accept_incoming_invitation(&tok, &kind, &id).await
    });
    match res {
        Ok(v) => rust_to_c_string(v.to_string()),
        Err(e) => err_json(e),
    }
}

/// Fetches `/v2/auth/providers` (unauthenticated capability discovery: `google`, `password`).
///
/// # Safety
/// `api_origin_utf8` must be a valid NUL-terminated UTF-8 C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_cloud_auth_providers_json(
    api_origin_utf8: *const c_char,
) -> *mut c_char {
    let Some(origin) = c_str_to_rust(api_origin_utf8) else {
        return err_json("origin is required");
    };
    let Some(rt) = shared_runtime() else {
        return err_json("tokio runtime unavailable");
    };
    let res = rt.block_on(async {
        let client = CloudApiClient::new(&origin)?;
        client.auth_providers().await
    });
    match res {
        Ok(v) => serde_json::to_string(&v).map_or_else(err_json, rust_to_c_string),
        Err(e) => err_json(e),
    }
}

/// Fetches `/v2/orgs/{org_id}` (members, nested teams, pending invitations).
///
/// # Safety
/// All non-null pointers must be valid NUL-terminated UTF-8 C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_cloud_get_org_json(
    api_origin_utf8: *const c_char,
    bearer_utf8: *const c_char,
    org_id_utf8: *const c_char,
) -> *mut c_char {
    let Some(org_id) = c_str_to_rust(org_id_utf8) else {
        return err_json("org_id is required");
    };
    cloud_get_helper(api_origin_utf8, bearer_utf8, move |c, t| {
        Box::pin(async move { c.get_org_detail(&t, &org_id).await })
    })
}

/// Declines an incoming org or team invitation (`kind` = `"org"` or `"team"`).
///
/// # Safety
/// All non-null pointers must be valid NUL-terminated UTF-8 C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_cloud_decline_invitation_json(
    api_origin_utf8: *const c_char,
    bearer_utf8: *const c_char,
    kind_utf8: *const c_char,
    invitation_id_utf8: *const c_char,
) -> *mut c_char {
    let (Some(origin), Some(tok), Some(kind), Some(id)) = (
        c_str_to_rust(api_origin_utf8),
        c_str_to_rust(bearer_utf8),
        c_str_to_rust(kind_utf8),
        c_str_to_rust(invitation_id_utf8),
    ) else {
        return err_json("missing invitation parameters");
    };
    let Some(rt) = shared_runtime() else {
        return err_json("tokio runtime unavailable");
    };
    let res = rt.block_on(async {
        let client = CloudApiClient::new(&origin)?;
        client.decline_incoming_invitation(&tok, &kind, &id).await
    });
    match res {
        Ok(()) => rust_to_c_string(json!({ "ok": true }).to_string()),
        Err(e) => err_json(e),
    }
}

/// Ensures an existing (or null) device identity JSON has a persistent X25519 `dek_seed_b64`.
///
/// # Safety
/// `existing_json_utf8` may be null or a valid NUL-terminated UTF-8 JSON object string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_cloud_ensure_device_identity_json(
    existing_json_utf8: *const c_char,
) -> *mut c_char {
    let existing = c_str_to_rust(existing_json_utf8)
        .filter(|s| !s.trim().is_empty())
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok());
    match CloudApiClient::ensure_device_identity_with_dek(existing.as_ref()) {
        Ok((identity, upgraded)) => rust_to_c_string(
            json!({ "ok": true, "identity": identity, "upgraded": upgraded }).to_string(),
        ),
        Err(e) => err_json(e),
    }
}

/// Lists active registered devices (`key_device_id`, `dsk_public_key_b64`, `dek_public_key_b64`)
/// authorized for `scope` via `GET /v2/sync/scopes/{scope}/recipients` (with `/v2/devices` fallback).
///
/// # Safety
/// All non-null pointers must be valid NUL-terminated UTF-8 C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_cloud_list_scope_recipients_json(
    api_origin_utf8: *const c_char,
    bearer_utf8: *const c_char,
    scope_utf8: *const c_char,
) -> *mut c_char {
    let (Some(origin), Some(tok), Some(scope)) = (
        c_str_to_rust(api_origin_utf8),
        c_str_to_rust(bearer_utf8),
        c_str_to_rust(scope_utf8),
    ) else {
        return err_json("origin, bearer token, and scope required");
    };
    let Some(rt) = shared_runtime() else {
        return err_json("tokio runtime unavailable");
    };
    let res = rt.block_on(async {
        let client = CloudApiClient::new(&origin)?;
        client.list_scope_recipients(&tok, &scope).await
    });
    match res {
        Ok(v) => rust_to_c_string(v.to_string()),
        Err(e) => err_json(e),
    }
}

/// Generates a fresh CSPRNG 256-bit Suite `tb1` Vault Key (`vk_b64`, `kv = 1`).
#[unsafe(no_mangle)]
pub extern "C" fn tb_crypto_generate_vault_key_json() -> *mut c_char {
    match tb_keys::generate_random_key_32() {
        Ok(vk) => rust_to_c_string(
            json!({ "ok": true, "vk_b64": tb_keys::encode_key_32_b64(&vk), "kv": 1u32 })
                .to_string(),
        ),
        Err(e) => err_json(e),
    }
}

/// Wraps a 256-bit Vault Key (`vk_b64`) to a recipient device's X25519 `dek_public_key_b64`,
/// signing the wrap with the sender's Ed25519 `dsk_seed_b64`.
///
/// # Safety
/// All non-null pointers must be valid NUL-terminated UTF-8 C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_crypto_wrap_vault_key_json(
    vk_b64_utf8: *const c_char,
    kv: u32,
    recipient_dek_pub_b64_utf8: *const c_char,
    sender_dsk_seed_b64_utf8: *const c_char,
    scope_utf8: *const c_char,
    origin_utf8: *const c_char,
) -> *mut c_char {
    let (Some(vk_b64), Some(recip_b64), Some(dsk_b64), Some(scope), Some(origin)) = (
        c_str_to_rust(vk_b64_utf8),
        c_str_to_rust(recipient_dek_pub_b64_utf8),
        c_str_to_rust(sender_dsk_seed_b64_utf8),
        c_str_to_rust(scope_utf8),
        c_str_to_rust(origin_utf8),
    ) else {
        return err_json("missing vault key wrap parameters");
    };
    let res = (|| -> tb_core::Result<tb_keys::VaultKeyWrap> {
        let vk = tb_keys::decode_key_32_b64(&vk_b64)?;
        let recip_pub = tb_keys::decode_key_32_b64(&recip_b64)?;
        let dsk_seed = tb_keys::decode_key_32_b64(&dsk_b64)?;
        tb_keys::wrap_vault_key_for_member(&vk, kv.max(1), &recip_pub, &dsk_seed, &scope, &origin)
    })();
    match res {
        Ok(wrap) => rust_to_c_string(json!({ "ok": true, "wrap": wrap }).to_string()),
        Err(e) => err_json(e),
    }
}

/// Verifies the Ed25519 sender signature and unwraps a Suite `tb1` Vault Key wrap using
/// this device's persistent X25519 `dek_seed_b64`.
///
/// # Safety
/// All non-null pointers must be valid NUL-terminated UTF-8 C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_crypto_unwrap_vault_key_json(
    wrap_json_utf8: *const c_char,
    recipient_dek_seed_b64_utf8: *const c_char,
    sender_dsk_pub_b64_utf8: *const c_char,
    scope_utf8: *const c_char,
    origin_utf8: *const c_char,
) -> *mut c_char {
    let (Some(wrap_json), Some(dek_seed_b64), Some(sender_pub_b64), Some(scope), Some(origin)) = (
        c_str_to_rust(wrap_json_utf8),
        c_str_to_rust(recipient_dek_seed_b64_utf8),
        c_str_to_rust(sender_dsk_pub_b64_utf8),
        c_str_to_rust(scope_utf8),
        c_str_to_rust(origin_utf8),
    ) else {
        return err_json("missing vault key unwrap parameters");
    };
    let res = (|| -> tb_core::Result<(u32, String)> {
        let wrap: tb_keys::VaultKeyWrap = serde_json::from_str(&wrap_json).map_err(|e| {
            tb_core::TermBaseError::new(tb_core::ErrorCode::InvalidInput, e.to_string())
        })?;
        let dek_seed = tb_keys::decode_key_32_b64(&dek_seed_b64)?;
        let sender_pub = tb_keys::decode_key_32_b64(&sender_pub_b64)?;
        let vk =
            tb_keys::unwrap_vault_key_for_member(&wrap, &dek_seed, &sender_pub, &scope, &origin)?;
        Ok((wrap.kv, tb_keys::encode_key_32_b64(&vk)))
    })();
    match res {
        Ok((kv, vk_b64)) => {
            rust_to_c_string(json!({ "ok": true, "kv": kv, "vk_b64": vk_b64 }).to_string())
        }
        Err(e) => err_json(e),
    }
}

/// Seals a Keychain password or SSH private key into a Suite `tb1` AES-256-GCM `secret_envelope`.
///
/// # Safety
/// All non-null pointers must be valid NUL-terminated UTF-8 C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_crypto_seal_keychain_secret_json(
    vk_b64_utf8: *const c_char,
    kv: u32,
    origin_utf8: *const c_char,
    scope_utf8: *const c_char,
    record_id_utf8: *const c_char,
    kind_utf8: *const c_char,
    secret_utf8: *const c_char,
) -> *mut c_char {
    let (Some(vk_b64), Some(origin), Some(scope), Some(record_id), Some(kind), Some(secret)) = (
        c_str_to_rust(vk_b64_utf8),
        c_str_to_rust(origin_utf8),
        c_str_to_rust(scope_utf8),
        c_str_to_rust(record_id_utf8),
        c_str_to_rust(kind_utf8),
        c_str_to_rust(secret_utf8),
    ) else {
        return err_json("missing seal parameters");
    };
    let res = (|| -> tb_core::Result<tb_keys::SecretEnvelope> {
        let vk = tb_keys::decode_key_32_b64(&vk_b64)?;
        tb_keys::seal_keychain_secret_envelope(
            &vk,
            kv.max(1),
            &origin,
            &scope,
            &record_id,
            &kind,
            &secret,
        )
    })();
    match res {
        Ok(env) => rust_to_c_string(json!({ "ok": true, "secret_envelope": env }).to_string()),
        Err(e) => err_json(e),
    }
}

/// Decrypts a Suite `tb1` Keychain `secret_envelope` using the scope's 256-bit Vault Key.
///
/// # Safety
/// All non-null pointers must be valid NUL-terminated UTF-8 C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_crypto_open_keychain_secret_json(
    vk_b64_utf8: *const c_char,
    origin_utf8: *const c_char,
    scope_utf8: *const c_char,
    record_id_utf8: *const c_char,
    kind_utf8: *const c_char,
    envelope_json_utf8: *const c_char,
) -> *mut c_char {
    let (Some(vk_b64), Some(origin), Some(scope), Some(record_id), Some(kind), Some(env_json)) = (
        c_str_to_rust(vk_b64_utf8),
        c_str_to_rust(origin_utf8),
        c_str_to_rust(scope_utf8),
        c_str_to_rust(record_id_utf8),
        c_str_to_rust(kind_utf8),
        c_str_to_rust(envelope_json_utf8),
    ) else {
        return err_json("missing open parameters");
    };
    let res = (|| -> tb_core::Result<zeroize::Zeroizing<String>> {
        let vk = tb_keys::decode_key_32_b64(&vk_b64)?;
        let env: tb_keys::SecretEnvelope = serde_json::from_str(&env_json).map_err(|e| {
            tb_core::TermBaseError::new(tb_core::ErrorCode::InvalidInput, e.to_string())
        })?;
        tb_keys::open_keychain_secret_envelope(&vk, &origin, &scope, &record_id, &kind, &env)
    })();
    match res {
        Ok(secret) => {
            rust_to_c_string(json!({ "ok": true, "secret": secret.as_str() }).to_string())
        }
        Err(e) => err_json(e),
    }
}

/// Creates a remote directory over real SFTP (`tb-sftp`).
///
/// # Safety
/// All non-null pointers must be valid NUL-terminated UTF-8 C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_sftp_mkdir_json(
    host_utf8: *const c_char,
    port: u16,
    user_utf8: *const c_char,
    password_utf8: *const c_char,
    key_pem_utf8: *const c_char,
    remote_path_utf8: *const c_char,
) -> *mut c_char {
    sftp_op_helper(
        host_utf8,
        port,
        user_utf8,
        password_utf8,
        key_pem_utf8,
        remote_path_utf8,
        true,
    )
}

/// Removes a remote file over real SFTP (`tb-sftp`).
///
/// # Safety
/// All non-null pointers must be valid NUL-terminated UTF-8 C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_sftp_remove_json(
    host_utf8: *const c_char,
    port: u16,
    user_utf8: *const c_char,
    password_utf8: *const c_char,
    key_pem_utf8: *const c_char,
    remote_path_utf8: *const c_char,
) -> *mut c_char {
    sftp_op_helper(
        host_utf8,
        port,
        user_utf8,
        password_utf8,
        key_pem_utf8,
        remote_path_utf8,
        false,
    )
}

/// Uploads a local file to a remote path over real SFTP (`tb-sftp`).
///
/// # Safety
/// All non-null pointers must be valid NUL-terminated UTF-8 C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_sftp_upload_file_json(
    host_utf8: *const c_char,
    port: u16,
    user_utf8: *const c_char,
    password_utf8: *const c_char,
    key_pem_utf8: *const c_char,
    local_path_utf8: *const c_char,
    remote_path_utf8: *const c_char,
) -> *mut c_char {
    let (Some(host), Some(user), Some(local_path), Some(remote_path)) = (
        c_str_to_rust(host_utf8),
        c_str_to_rust(user_utf8),
        c_str_to_rust(local_path_utf8),
        c_str_to_rust(remote_path_utf8),
    ) else {
        return err_json("host, user, local_path, and remote_path are required");
    };
    let data = match std::fs::read(&local_path) {
        Ok(b) => b,
        Err(e) => return err_json(format!("failed to read local file '{local_path}': {e}")),
    };
    let byte_len = data.len();
    let auth = build_ssh_auth(password_utf8, key_pem_utf8);
    let Some(rt) = shared_runtime() else {
        return err_json("tokio runtime unavailable");
    };
    let kh_path = default_vault_path().with_file_name("known_hosts.json");
    let store = Arc::new(tokio::sync::Mutex::new(
        KnownHostsStore::load(&kh_path).unwrap_or_default(),
    ));
    let res = rt.block_on(async {
        let ssh = SshClient::connect(
            SshConnectParams {
                host,
                port: if port == 0 { 22 } else { port },
                username: user,
                auth,
                accept_new_host_key: true,
                timeout: Duration::from_secs(20),
            },
            store,
        )
        .await?;
        let sftp = SftpClient::open(&ssh).await?;
        sftp.upload_bytes(&remote_path, &data).await?;
        let _ = sftp.close().await;
        let _ = ssh.disconnect().await;
        Ok::<_, tb_core::TermBaseError>(())
    });
    match res {
        Ok(()) => rust_to_c_string(json!({ "ok": true, "bytes": byte_len }).to_string()),
        Err(e) => err_json(e),
    }
}

/// Downloads a remote file to a local path over real SFTP (`tb-sftp`).
///
/// # Safety
/// All non-null pointers must be valid NUL-terminated UTF-8 C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_sftp_download_file_json(
    host_utf8: *const c_char,
    port: u16,
    user_utf8: *const c_char,
    password_utf8: *const c_char,
    key_pem_utf8: *const c_char,
    remote_path_utf8: *const c_char,
    local_path_utf8: *const c_char,
) -> *mut c_char {
    let (Some(host), Some(user), Some(remote_path), Some(local_path)) = (
        c_str_to_rust(host_utf8),
        c_str_to_rust(user_utf8),
        c_str_to_rust(remote_path_utf8),
        c_str_to_rust(local_path_utf8),
    ) else {
        return err_json("host, user, remote_path, and local_path are required");
    };
    let auth = build_ssh_auth(password_utf8, key_pem_utf8);
    let Some(rt) = shared_runtime() else {
        return err_json("tokio runtime unavailable");
    };
    let kh_path = default_vault_path().with_file_name("known_hosts.json");
    let store = Arc::new(tokio::sync::Mutex::new(
        KnownHostsStore::load(&kh_path).unwrap_or_default(),
    ));
    let res = rt.block_on(async {
        let ssh = SshClient::connect(
            SshConnectParams {
                host,
                port: if port == 0 { 22 } else { port },
                username: user,
                auth,
                accept_new_host_key: true,
                timeout: Duration::from_secs(20),
            },
            store,
        )
        .await?;
        let sftp = SftpClient::open(&ssh).await?;
        let bytes = sftp.download_bytes(&remote_path).await?;
        let _ = sftp.close().await;
        let _ = ssh.disconnect().await;
        Ok::<_, tb_core::TermBaseError>(bytes)
    });
    match res {
        Ok(bytes) => {
            if let Err(e) = std::fs::write(&local_path, &bytes) {
                return err_json(format!("failed to write local file '{local_path}': {e}"));
            }
            rust_to_c_string(json!({ "ok": true, "bytes": bytes.len() }).to_string())
        }
        Err(e) => err_json(e),
    }
}

fn build_ssh_auth(password_utf8: *const c_char, key_pem_utf8: *const c_char) -> SshAuth {
    if let Some(pem) = c_str_to_rust(key_pem_utf8)
        && !pem.is_empty()
    {
        SshAuth::PrivateKey {
            pem: Zeroizing::new(pem),
            passphrase: None,
        }
    } else if let Some(pw) = c_str_to_rust(password_utf8)
        && !pw.is_empty()
    {
        SshAuth::Password(Zeroizing::new(pw))
    } else {
        SshAuth::None
    }
}

fn sftp_op_helper(
    host_utf8: *const c_char,
    port: u16,
    user_utf8: *const c_char,
    password_utf8: *const c_char,
    key_pem_utf8: *const c_char,
    remote_path_utf8: *const c_char,
    is_mkdir: bool,
) -> *mut c_char {
    let (Some(host), Some(user), Some(path)) = (
        c_str_to_rust(host_utf8),
        c_str_to_rust(user_utf8),
        c_str_to_rust(remote_path_utf8),
    ) else {
        return err_json("host, user, and path are required");
    };
    let auth = build_ssh_auth(password_utf8, key_pem_utf8);
    let Some(rt) = shared_runtime() else {
        return err_json("tokio runtime unavailable");
    };
    let kh_path = default_vault_path().with_file_name("known_hosts.json");
    let store = Arc::new(tokio::sync::Mutex::new(
        KnownHostsStore::load(&kh_path).unwrap_or_default(),
    ));
    let res = rt.block_on(async {
        let ssh = SshClient::connect(
            SshConnectParams {
                host,
                port: if port == 0 { 22 } else { port },
                username: user,
                auth,
                accept_new_host_key: true,
                timeout: Duration::from_secs(20),
            },
            store,
        )
        .await?;
        let sftp = SftpClient::open(&ssh).await?;
        if is_mkdir {
            sftp.mkdir(&path).await?;
        } else {
            sftp.remove_file(&path).await?;
        }
        let _ = sftp.close().await;
        let _ = ssh.disconnect().await;
        Ok::<_, tb_core::TermBaseError>(())
    });
    match res {
        Ok(()) => rust_to_c_string(json!({ "ok": true }).to_string()),
        Err(e) => err_json(e),
    }
}

enum SshSessionCmd {
    Write(Vec<u8>),
    Resize(u32, u32),
    Close,
}

/// Opaque handle to a live interactive SSHv2 PTY shell pumped on the shared `tokio` runtime.
pub struct TbSshSessionHandle {
    tx: tokio::sync::mpsc::UnboundedSender<SshSessionCmd>,
    rx_buf: Arc<Mutex<VecDeque<u8>>>,
    closed: Arc<AtomicBool>,
    fingerprint: Arc<Mutex<Option<String>>>,
    last_error: Arc<Mutex<Option<String>>>,
}

/// Opens an interactive SSHv2 PTY shell session in the background.
/// Returns null only if inputs or runtime are invalid; check `tb_ssh_session_error` when closed.
///
/// # Safety
/// All non-null pointers must be valid NUL-terminated UTF-8 C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_ssh_session_open(
    host_utf8: *const c_char,
    port: u16,
    user_utf8: *const c_char,
    password_utf8: *const c_char,
    key_pem_utf8: *const c_char,
    cols: u16,
    rows: u16,
) -> *mut TbSshSessionHandle {
    let (Some(host), Some(user)) = (c_str_to_rust(host_utf8), c_str_to_rust(user_utf8)) else {
        return ptr::null_mut();
    };
    let Some(rt) = shared_runtime() else {
        return ptr::null_mut();
    };
    let auth = build_ssh_auth(password_utf8, key_pem_utf8);
    let (tx, cmd_rx) = tokio::sync::mpsc::unbounded_channel::<SshSessionCmd>();
    let rx_buf = Arc::new(Mutex::new(VecDeque::<u8>::with_capacity(16_384)));
    let closed = Arc::new(AtomicBool::new(false));
    let fingerprint = Arc::new(Mutex::new(None));
    let last_error = Arc::new(Mutex::new(None));

    let rx_buf_bg = Arc::clone(&rx_buf);
    let closed_bg = Arc::clone(&closed);
    let fp_bg = Arc::clone(&fingerprint);
    let err_bg = Arc::clone(&last_error);
    let closed_mon = Arc::clone(&closed);
    let err_mon = Arc::clone(&last_error);
    let kh_path = default_vault_path().with_file_name("known_hosts.json");
    let c_cols = u32::from(cols.max(1));
    let c_rows = u32::from(rows.max(1));

    let jh = rt.spawn(Box::pin(run_ssh_session_loop(
        host,
        if port == 0 { 22 } else { port },
        user,
        auth,
        c_cols,
        c_rows,
        kh_path,
        cmd_rx,
        rx_buf_bg,
        closed_bg,
        fp_bg,
        err_bg,
    )));
    rt.spawn(async move {
        if let Err(join_err) = jh.await {
            if let Ok(mut g) = err_mon.lock()
                && g.is_none()
            {
                *g = Some(format!("SSH session worker terminated: {join_err}"));
            }
            closed_mon.store(true, Ordering::Release);
        }
    });

    Box::into_raw(Box::new(TbSshSessionHandle {
        tx,
        rx_buf,
        closed,
        fingerprint,
        last_error,
    }))
}

#[allow(clippy::too_many_arguments)]
async fn run_ssh_session_loop(
    host: String,
    port: u16,
    user: String,
    auth: SshAuth,
    cols: u32,
    rows: u32,
    kh_path: PathBuf,
    mut cmd_rx: tokio::sync::mpsc::UnboundedReceiver<SshSessionCmd>,
    rx_buf_bg: Arc<Mutex<VecDeque<u8>>>,
    closed_bg: Arc<AtomicBool>,
    fp_bg: Arc<Mutex<Option<String>>>,
    err_bg: Arc<Mutex<Option<String>>>,
) {
    let store = Arc::new(tokio::sync::Mutex::new(
        KnownHostsStore::load(&kh_path).unwrap_or_default(),
    ));
    let ssh = match SshClient::connect(
        SshConnectParams {
            host,
            port,
            username: user,
            auth,
            accept_new_host_key: true,
            timeout: Duration::from_secs(20),
        },
        Arc::clone(&store),
    )
    .await
    {
        Ok(s) => s,
        Err(e) => {
            if let Ok(mut g) = err_bg.lock() {
                *g = Some(e.to_string());
            }
            closed_bg.store(true, Ordering::Release);
            return;
        }
    };
    if let Ok(guard) = store.try_lock() {
        let _ = guard.save(&kh_path);
    }
    if let Ok(mut g) = fp_bg.lock() {
        *g = ssh.host_key_fingerprint().map(ToOwned::to_owned);
    }
    let mut channel = match ssh.open_pty_shell("xterm-256color", cols, rows).await {
        Ok(c) => c,
        Err(e) => {
            if let Ok(mut g) = err_bg.lock() {
                *g = Some(e.to_string());
            }
            let _ = ssh.disconnect().await;
            closed_bg.store(true, Ordering::Release);
            return;
        }
    };
    loop {
        tokio::select! {
            cmd = cmd_rx.recv() => {
                match cmd {
                    Some(SshSessionCmd::Write(bytes)) => {
                        if channel.data(&bytes[..]).await.is_err() {
                            break;
                        }
                    }
                    Some(SshSessionCmd::Resize(nc, nr)) => {
                        let _ = channel.window_change(nc.max(1), nr.max(1), 0, 0).await;
                    }
                    Some(SshSessionCmd::Close) | None => {
                        let _ = channel.eof().await;
                        break;
                    }
                }
            }
            msg = channel.wait() => {
                match msg {
                    Some(
                        tb_ssh::ChannelMsg::Data { data }
                        | tb_ssh::ChannelMsg::ExtendedData { data, .. },
                    ) => {
                        if let Ok(mut buf) = rx_buf_bg.lock() {
                            buf.extend(data.iter().copied());
                        }
                    }
                    Some(tb_ssh::ChannelMsg::Eof | tb_ssh::ChannelMsg::Close) | None => break,
                    _ => {}
                }
            }
        }
    }
    let _ = ssh.disconnect().await;
    closed_bg.store(true, Ordering::Release);
}

/// Non-blocking drain of received SSH PTY bytes into `out_buf`.
///
/// # Safety
/// `handle` must be valid and `out_buf` must point to at least `cap` writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_ssh_session_read(
    handle: *mut TbSshSessionHandle,
    out_buf: *mut u8,
    cap: usize,
) -> isize {
    if handle.is_null() || out_buf.is_null() || cap == 0 {
        return -1;
    }
    let h = unsafe { &*handle };
    let dst = unsafe { std::slice::from_raw_parts_mut(out_buf, cap) };
    let Ok(mut buf) = h.rx_buf.lock() else {
        return -1;
    };
    let n = buf.len().min(cap);
    for slot in dst.iter_mut().take(n) {
        if let Some(b) = buf.pop_front() {
            *slot = b;
        }
    }
    isize::try_from(n).unwrap_or(0)
}

/// Writes UTF-8 / raw terminal input bytes into the SSH PTY session.
///
/// # Safety
/// `handle` must be valid and `data` must point to at least `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_ssh_session_write(
    handle: *mut TbSshSessionHandle,
    data: *const u8,
    len: usize,
) -> i32 {
    if handle.is_null() || data.is_null() {
        return -1;
    }
    let h = unsafe { &*handle };
    let slice = unsafe { std::slice::from_raw_parts(data, len) };
    if h.tx.send(SshSessionCmd::Write(slice.to_vec())).is_ok() {
        0
    } else {
        -1
    }
}

/// Sends an SSH `window-change` resize request.
///
/// # Safety
/// `handle` must be null or valid pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_ssh_session_resize(
    handle: *mut TbSshSessionHandle,
    cols: u16,
    rows: u16,
) -> i32 {
    if handle.is_null() {
        return -1;
    }
    let h = unsafe { &*handle };
    if h.tx
        .send(SshSessionCmd::Resize(
            u32::from(cols.max(1)),
            u32::from(rows.max(1)),
        ))
        .is_ok()
    {
        0
    } else {
        -1
    }
}

/// Returns 1 when the SSH session has closed or failed, 0 while active.
///
/// # Safety
/// `handle` must be null or valid pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_ssh_session_is_closed(handle: *mut TbSshSessionHandle) -> u8 {
    if handle.is_null() {
        return 1;
    }
    u8::from(unsafe { &*handle }.closed.load(Ordering::Acquire))
}

/// Returns JSON `{fingerprint, error}` for an SSH session (free via `tb_string_free`).
///
/// # Safety
/// `handle` must be null or valid pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_ssh_session_status_json(
    handle: *mut TbSshSessionHandle,
) -> *mut c_char {
    if handle.is_null() {
        return err_json("null handle");
    }
    let h = unsafe { &*handle };
    let fp = h.fingerprint.lock().ok().and_then(|g| g.clone());
    let err = h.last_error.lock().ok().and_then(|g| g.clone());
    let closed = h.closed.load(Ordering::Acquire);
    rust_to_c_string(
        json!({
            "closed": closed,
            "fingerprint": fp,
            "error": err,
        })
        .to_string(),
    )
}

/// Closes and frees an interactive SSH session handle.
///
/// # Safety
/// `handle` must be null or valid pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_ssh_session_free(handle: *mut TbSshSessionHandle) {
    if !handle.is_null() {
        let h = unsafe { Box::from_raw(handle) };
        let _ = h.tx.send(SshSessionCmd::Close);
    }
}

/// Opaque handle to a live background `-L` or `-D` SSH port-forward tunnel.
pub struct TbTunnelHandle {
    shutdown: tokio::sync::watch::Sender<bool>,
    telemetry: Arc<TunnelTelemetry>,
    last_error: Arc<Mutex<Option<String>>>,
}

/// Starts a live `-L` local forward or `-D` SOCKS5 dynamic proxy (`target_host` empty/null for `-D`).
///
/// # Safety
/// All non-null pointers must be valid NUL-terminated UTF-8 C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_tunnel_start(
    host_utf8: *const c_char,
    port: u16,
    user_utf8: *const c_char,
    password_utf8: *const c_char,
    key_pem_utf8: *const c_char,
    bind_addr_utf8: *const c_char,
    target_host_utf8: *const c_char,
    target_port: u16,
) -> *mut TbTunnelHandle {
    let (Some(host), Some(user), Some(bind_addr)) = (
        c_str_to_rust(host_utf8),
        c_str_to_rust(user_utf8),
        c_str_to_rust(bind_addr_utf8),
    ) else {
        return ptr::null_mut();
    };
    let Some(rt) = shared_runtime() else {
        return ptr::null_mut();
    };
    let auth = build_ssh_auth(password_utf8, key_pem_utf8);
    let target_host = c_str_to_rust(target_host_utf8).filter(|s| !s.trim().is_empty());
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let telemetry = Arc::new(TunnelTelemetry::default());
    let last_error = Arc::new(Mutex::new(None));
    let tel_bg = Arc::clone(&telemetry);
    let err_bg = Arc::clone(&last_error);
    let kh_path = default_vault_path().with_file_name("known_hosts.json");

    rt.spawn(async move {
        let store = Arc::new(tokio::sync::Mutex::new(
            KnownHostsStore::load(&kh_path).unwrap_or_default(),
        ));
        let ssh = match SshClient::connect(
            SshConnectParams {
                host,
                port: if port == 0 { 22 } else { port },
                username: user,
                auth,
                accept_new_host_key: true,
                timeout: Duration::from_secs(20),
            },
            store,
        )
        .await
        {
            Ok(s) => Arc::new(s),
            Err(e) => {
                if let Ok(mut g) = err_bg.lock() {
                    *g = Some(e.to_string());
                }
                return;
            }
        };
        let res = if let Some(th) = target_host {
            let ssh_c = Arc::clone(&ssh);
            run_local_forward(
                &bind_addr,
                th,
                target_port,
                tel_bg,
                shutdown_rx,
                move |dh, dp| {
                    let s = Arc::clone(&ssh_c);
                    async move {
                        let ch = s.open_direct_tcpip(&dh, dp, "127.0.0.1", 0).await?;
                        Ok(ch.into_stream())
                    }
                },
            )
            .await
        } else {
            let ssh_c = Arc::clone(&ssh);
            run_dynamic_socks5(&bind_addr, tel_bg, shutdown_rx, move |dh, dp| {
                let s = Arc::clone(&ssh_c);
                async move {
                    let ch = s.open_direct_tcpip(&dh, dp, "127.0.0.1", 0).await?;
                    Ok(ch.into_stream())
                }
            })
            .await
        };
        if let Err(e) = res
            && let Ok(mut g) = err_bg.lock()
        {
            *g = Some(e.to_string());
        }
        let _ = ssh.disconnect().await;
    });

    Box::into_raw(Box::new(TbTunnelHandle {
        shutdown: shutdown_tx,
        telemetry,
        last_error,
    }))
}

/// Returns JSON telemetry snapshot `{bytes_rx, bytes_tx, active_connections, error}` for a tunnel.
///
/// # Safety
/// `handle` must be null or valid pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_tunnel_stats_json(handle: *mut TbTunnelHandle) -> *mut c_char {
    if handle.is_null() {
        return err_json("null handle");
    }
    let h = unsafe { &*handle };
    let snap = h.telemetry.snapshot();
    let err = h.last_error.lock().ok().and_then(|g| g.clone());
    rust_to_c_string(
        json!({
            "bytes_rx": snap.bytes_rx,
            "bytes_tx": snap.bytes_tx,
            "active_connections": snap.active_connections,
            "error": err,
        })
        .to_string(),
    )
}

/// Stops and frees a background SSH tunnel handle.
///
/// # Safety
/// `handle` must be null or valid pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_tunnel_free(handle: *mut TbTunnelHandle) {
    if !handle.is_null() {
        let h = unsafe { Box::from_raw(handle) };
        let _ = h.shutdown.send(true);
    }
}

/// Fetches `/v2/sync/scopes` for personal, org, and nested team E2EE vaults.
///
/// # Safety
/// All non-null pointers must be valid NUL-terminated UTF-8 C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_cloud_list_sync_scopes_json(
    api_origin_utf8: *const c_char,
    bearer_utf8: *const c_char,
) -> *mut c_char {
    cloud_get_helper(api_origin_utf8, bearer_utf8, |c, t| {
        Box::pin(async move { c.list_sync_scopes(&t).await })
    })
}

/// Generates a fresh Ed25519 DSK + X25519 DEK device registration bundle for `POST /v2/devices`.
///
/// # Safety
/// Returned C string must be freed with `tb_string_free`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_cloud_generate_device_keys_json() -> *mut c_char {
    match CloudApiClient::generate_device_identity() {
        Ok(v) => rust_to_c_string(v.to_string()),
        Err(e) => err_json(e),
    }
}

/// Registers or refreshes this desktop device via `POST /v2/devices`.
///
/// # Safety
/// All non-null pointers must be valid NUL-terminated UTF-8 C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_cloud_register_device_json(
    api_origin_utf8: *const c_char,
    bearer_utf8: *const c_char,
    payload_json_utf8: *const c_char,
) -> *mut c_char {
    let (Some(origin), Some(tok), Some(body_str)) = (
        c_str_to_rust(api_origin_utf8),
        c_str_to_rust(bearer_utf8),
        c_str_to_rust(payload_json_utf8),
    ) else {
        return err_json("origin, bearer token, and device payload JSON required");
    };
    let body: serde_json::Value = match serde_json::from_str(&body_str) {
        Ok(v) => v,
        Err(e) => return err_json(format!("invalid device JSON: {e}")),
    };
    let Some(rt) = shared_runtime() else {
        return err_json("tokio runtime unavailable");
    };
    let res = rt.block_on(async {
        let client = CloudApiClient::new(&origin)?;
        client.register_device(&tok, &body).await
    });
    match res {
        Ok(v) => rust_to_c_string(v.to_string()),
        Err(e) => err_json(e),
    }
}

/// Creates a new organization via `POST /v2/orgs`.
///
/// # Safety
/// All non-null pointers must be valid NUL-terminated UTF-8 C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_cloud_create_org_json(
    api_origin_utf8: *const c_char,
    bearer_utf8: *const c_char,
    name_utf8: *const c_char,
    slug_utf8: *const c_char,
) -> *mut c_char {
    let (Some(origin), Some(tok), Some(name), Some(slug)) = (
        c_str_to_rust(api_origin_utf8),
        c_str_to_rust(bearer_utf8),
        c_str_to_rust(name_utf8),
        c_str_to_rust(slug_utf8),
    ) else {
        return err_json("origin, bearer token, name, and slug required");
    };
    let Some(rt) = shared_runtime() else {
        return err_json("tokio runtime unavailable");
    };
    let body = json!({ "name": name, "slug": slug });
    let res = rt.block_on(async {
        let client = CloudApiClient::new(&origin)?;
        client.create_org(&tok, &body).await
    });
    match res {
        Ok(v) => rust_to_c_string(v.to_string()),
        Err(e) => err_json(e),
    }
}

/// Creates a new (optionally nested) team inside an organization via `POST /v2/orgs/{org_id}/teams`.
///
/// # Safety
/// All non-null pointers must be valid NUL-terminated UTF-8 C strings (`parent_team_id_utf8` may be null/empty).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_cloud_create_team_json(
    api_origin_utf8: *const c_char,
    bearer_utf8: *const c_char,
    org_id_utf8: *const c_char,
    name_utf8: *const c_char,
    slug_utf8: *const c_char,
    parent_team_id_utf8: *const c_char,
) -> *mut c_char {
    let (Some(origin), Some(tok), Some(org_id), Some(name), Some(slug)) = (
        c_str_to_rust(api_origin_utf8),
        c_str_to_rust(bearer_utf8),
        c_str_to_rust(org_id_utf8),
        c_str_to_rust(name_utf8),
        c_str_to_rust(slug_utf8),
    ) else {
        return err_json("origin, bearer token, org_id, name, and slug required");
    };
    let parent_team_id = c_str_to_rust(parent_team_id_utf8).filter(|s| !s.trim().is_empty());
    let Some(rt) = shared_runtime() else {
        return err_json("tokio runtime unavailable");
    };
    let mut body = serde_json::Map::new();
    body.insert("name".to_owned(), json!(name));
    body.insert("slug".to_owned(), json!(slug));
    if let Some(pid) = parent_team_id {
        body.insert("parent_team_id".to_owned(), json!(pid));
    }
    let body_val = serde_json::Value::Object(body);
    let res = rt.block_on(async {
        let client = CloudApiClient::new(&origin)?;
        client.create_team(&tok, &org_id, &body_val).await
    });
    match res {
        Ok(v) => rust_to_c_string(v.to_string()),
        Err(e) => err_json(e),
    }
}

/// Pulls vault sync changes from `GET /v2/sync/scopes/{scope}/changes`.
///
/// # Safety
/// All non-null pointers must be valid NUL-terminated UTF-8 C strings (`cursor_utf8` may be null/empty).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_cloud_sync_pull_json(
    api_origin_utf8: *const c_char,
    bearer_utf8: *const c_char,
    scope_utf8: *const c_char,
    cursor_utf8: *const c_char,
) -> *mut c_char {
    let (Some(origin), Some(tok), Some(scope)) = (
        c_str_to_rust(api_origin_utf8),
        c_str_to_rust(bearer_utf8),
        c_str_to_rust(scope_utf8),
    ) else {
        return err_json("origin, bearer token, and scope required");
    };
    let cursor = c_str_to_rust(cursor_utf8).filter(|s| !s.trim().is_empty());
    let Some(rt) = shared_runtime() else {
        return err_json("tokio runtime unavailable");
    };
    let res = rt.block_on(async {
        let client = CloudApiClient::new(&origin)?;
        client
            .pull_sync_changes(&tok, &scope, cursor.as_deref())
            .await
    });
    match res {
        Ok(v) => rust_to_c_string(v.to_string()),
        Err(e) => err_json(e),
    }
}

/// Pushes a DPoP-signed sync batch to `POST /v2/sync/scopes/{scope}/changes`.
///
/// # Safety
/// All non-null pointers must be valid NUL-terminated UTF-8 C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_cloud_sync_push_json(
    api_origin_utf8: *const c_char,
    bearer_utf8: *const c_char,
    dsk_seed_b64_utf8: *const c_char,
    scope_utf8: *const c_char,
    payload_json_utf8: *const c_char,
) -> *mut c_char {
    let (Some(origin), Some(tok), Some(seed_b64), Some(scope), Some(payload_str)) = (
        c_str_to_rust(api_origin_utf8),
        c_str_to_rust(bearer_utf8),
        c_str_to_rust(dsk_seed_b64_utf8),
        c_str_to_rust(scope_utf8),
        c_str_to_rust(payload_json_utf8),
    ) else {
        return err_json("origin, bearer, dsk_seed_b64, scope, and payload JSON required");
    };
    let payload: serde_json::Value = match serde_json::from_str(&payload_str) {
        Ok(v) => v,
        Err(e) => return err_json(format!("invalid sync push JSON: {e}")),
    };
    let Some(rt) = shared_runtime() else {
        return err_json("tokio runtime unavailable");
    };
    let res = rt.block_on(async {
        let client = CloudApiClient::new(&origin)?;
        client
            .push_sync_changes_with_seed_b64(&tok, &seed_b64, &scope, &payload)
            .await
    });
    match res {
        Ok(v) => rust_to_c_string(v.to_string()),
        Err(e) => err_json(e),
    }
}

fn cloud_get_helper<F>(
    api_origin_utf8: *const c_char,
    bearer_utf8: *const c_char,
    f: F,
) -> *mut c_char
where
    F: FnOnce(
        CloudApiClient,
        String,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = tb_core::Result<serde_json::Value>> + Send>,
    >,
{
    let (Some(origin), Some(tok)) = (c_str_to_rust(api_origin_utf8), c_str_to_rust(bearer_utf8))
    else {
        return err_json("origin and bearer token required");
    };
    let Some(rt) = shared_runtime() else {
        return err_json("tokio runtime unavailable");
    };
    let res = rt.block_on(async {
        let client = CloudApiClient::new(&origin)?;
        f(client, tok).await
    });
    match res {
        Ok(v) => rust_to_c_string(v.to_string()),
        Err(e) => err_json(e),
    }
}

/// Frees a C string previously returned by TermBase FFI functions.
///
/// # Safety
/// `ptr` must be null or returned by a TermBase FFI function.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_string_free(ptr: *mut c_char) {
    if !ptr.is_null() {
        unsafe { drop(CString::from_raw(ptr)) };
    }
}

/// Opaque handle to a live pure-Rust RDP session (`tb-rdp`).
pub struct TbRdpSessionHandle {
    session: RdpSession,
    framebuffer: Arc<Mutex<RdpFramebuffer>>,
}

/// Zero-copy RGBA32 framebuffer lease descriptor returned by [`tb_rdp_session_lock_frame`].
#[repr(C)]
pub struct TbRdpFrameLease {
    /// Contiguous pointer to packed `RGBA8888` pixel bytes (`height * stride`).
    pub pixels: *const u8,
    /// Desktop width in pixels.
    pub width: u32,
    /// Desktop height in pixels.
    pub height: u32,
    /// Row stride in bytes (`width * 4`).
    pub stride: u32,
    /// Monotonically increasing update generation counter.
    pub dirty_gen: u64,
    guard_ptr: *mut MutexGuard<'static, RdpFramebuffer>,
}

fn empty_rdp_lease() -> TbRdpFrameLease {
    TbRdpFrameLease {
        pixels: ptr::null(),
        width: 0,
        height: 0,
        stride: 0,
        dirty_gen: 0,
        guard_ptr: ptr::null_mut(),
    }
}

/// Opens a live pure-Rust RDP session on the shared `tokio` runtime.
///
/// # Safety
/// All non-null string pointers must be valid NUL-terminated UTF-8 C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_rdp_session_open(
    host_utf8: *const c_char,
    port: u16,
    domain_utf8: *const c_char,
    user_utf8: *const c_char,
    password_utf8: *const c_char,
    width: u16,
    height: u16,
    enable_tls: u8,
    enable_nla: u8,
) -> *mut TbRdpSessionHandle {
    let (Some(host), Some(user)) = (c_str_to_rust(host_utf8), c_str_to_rust(user_utf8)) else {
        return ptr::null_mut();
    };
    let domain = c_str_to_rust(domain_utf8).filter(|s| !s.trim().is_empty());
    let password = Zeroizing::new(c_str_to_rust(password_utf8).unwrap_or_default());
    let kh_path = default_vault_path().with_file_name("rdp_known_hosts.json");
    let cfg = RdpConfig {
        domain: domain.clone(),
        width: if width == 0 { 1280 } else { width },
        height: if height == 0 { 800 } else { height },
        enable_tls: enable_tls != 0,
        enable_nla: enable_nla != 0,
        allow_standard_security: enable_tls == 0 && enable_nla == 0,
        clipboard_enabled: true,
        dynamic_resize: true,
    };
    let session = RdpSession::spawn(
        RdpConnectParams {
            host,
            port: if port == 0 { 3389 } else { port },
            domain,
            username: user,
            password,
            config: cfg,
            accept_new_cert: true,
            timeout: Duration::from_secs(20),
        },
        kh_path,
    );
    let framebuffer = session.framebuffer_arc();
    Box::into_raw(Box::new(TbRdpSessionHandle {
        session,
        framebuffer,
    }))
}

/// Acquires a zero-copy read lease over the active RDP RGBA32 framebuffer.
///
/// # Safety
/// `handle` must remain alive until [`tb_rdp_session_unlock_frame`] is called.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_rdp_session_lock_frame(
    handle: *mut TbRdpSessionHandle,
) -> TbRdpFrameLease {
    if handle.is_null() {
        return empty_rdp_lease();
    }
    let h: &'static TbRdpSessionHandle = unsafe { &*handle };
    let Ok(guard) = h.framebuffer.lock() else {
        return empty_rdp_lease();
    };
    TbRdpFrameLease {
        pixels: guard.pixels.as_ptr(),
        width: guard.width,
        height: guard.height,
        stride: guard.stride,
        dirty_gen: guard.dirty_gen,
        guard_ptr: Box::into_raw(Box::new(guard)),
    }
}

/// Releases an RDP framebuffer lease acquired via [`tb_rdp_session_lock_frame`].
///
/// # Safety
/// `lease` must only be unlocked once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_rdp_session_unlock_frame(lease: TbRdpFrameLease) {
    if !lease.guard_ptr.is_null() {
        unsafe { drop(Box::from_raw(lease.guard_ptr)) };
    }
}

/// Sends mouse events (`kind`: 0=move, 1=down, 2=up, 3=vertical wheel, 4=horizontal wheel).
///
/// # Safety
/// `handle` must be null or valid pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_rdp_session_send_mouse(
    handle: *mut TbRdpSessionHandle,
    kind: u8,
    x: u16,
    y: u16,
    button: u8,
    wheel_delta: i16,
) -> i32 {
    if handle.is_null() {
        return -1;
    }
    let h = unsafe { &*handle };
    let mb = match button {
        1 => RdpMouseButton::Middle,
        2 => RdpMouseButton::Right,
        3 => RdpMouseButton::X1,
        4 => RdpMouseButton::X2,
        _ => RdpMouseButton::Left,
    };
    let ev = match kind {
        0 => RdpInputEvent::MouseMove { x, y },
        1 => RdpInputEvent::MouseButton {
            button: mb,
            x,
            y,
            pressed: true,
        },
        2 => RdpInputEvent::MouseButton {
            button: mb,
            x,
            y,
            pressed: false,
        },
        3 => RdpInputEvent::Wheel {
            vertical: true,
            delta: wheel_delta,
            x,
            y,
        },
        4 => RdpInputEvent::Wheel {
            vertical: false,
            delta: wheel_delta,
            x,
            y,
        },
        _ => return -1,
    };
    if h.session.send(ev) { 0 } else { -1 }
}

/// Sends an XT Set 1 keyboard scancode event to the RDP session.
///
/// # Safety
/// `handle` must be null or valid pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_rdp_session_send_key(
    handle: *mut TbRdpSessionHandle,
    scancode: u8,
    extended: u8,
    pressed: u8,
) -> i32 {
    if handle.is_null() {
        return -1;
    }
    let h = unsafe { &*handle };
    if h.session.send(RdpInputEvent::KeyScancode {
        scancode,
        extended: extended != 0,
        pressed: pressed != 0,
    }) {
        0
    } else {
        -1
    }
}

/// Sends a UTF-16 Unicode keyboard event to the RDP session.
///
/// # Safety
/// `handle` must be null or valid pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_rdp_session_send_unicode(
    handle: *mut TbRdpSessionHandle,
    code_unit: u16,
    pressed: u8,
) -> i32 {
    if handle.is_null() {
        return -1;
    }
    let h = unsafe { &*handle };
    if h.session.send(RdpInputEvent::KeyUnicode {
        code_unit,
        pressed: pressed != 0,
    }) {
        0
    } else {
        -1
    }
}

/// Requests a dynamic desktop resize over the RDP `DISP` virtual channel.
///
/// # Safety
/// `handle` must be null or valid pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_rdp_session_resize(
    handle: *mut TbRdpSessionHandle,
    width: u16,
    height: u16,
) -> i32 {
    if handle.is_null() {
        return -1;
    }
    let h = unsafe { &*handle };
    if h.session.send(RdpInputEvent::Resize { width, height }) {
        0
    } else {
        -1
    }
}

/// Advertises local UTF-8 text on the remote RDP clipboard (`CLIPRDR`).
///
/// # Safety
/// `handle` and `text_utf8` must be valid pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_rdp_session_set_clipboard(
    handle: *mut TbRdpSessionHandle,
    text_utf8: *const c_char,
) -> i32 {
    if handle.is_null() {
        return -1;
    }
    let Some(text) = c_str_to_rust(text_utf8) else {
        return -1;
    };
    let h = unsafe { &*handle };
    if h.session.send(RdpInputEvent::SetClipboardText(text)) {
        0
    } else {
        -1
    }
}

/// Pops the latest text received from the remote RDP clipboard, or returns NULL if none pending.
///
/// # Safety
/// `handle` must be null or valid pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_rdp_session_take_clipboard(
    handle: *mut TbRdpSessionHandle,
) -> *mut c_char {
    if handle.is_null() {
        return ptr::null_mut();
    }
    let h = unsafe { &*handle };
    h.session
        .take_remote_clipboard()
        .map_or(ptr::null_mut(), rust_to_c_string)
}

/// Returns non-zero when the RDP session task has terminated.
///
/// # Safety
/// `handle` must be null or valid pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_rdp_session_is_closed(handle: *mut TbRdpSessionHandle) -> u8 {
    if handle.is_null() {
        return 1;
    }
    let h = unsafe { &*handle };
    u8::from(h.session.is_closed())
}

/// Returns JSON status `{connected, closed, width, height, cert_fingerprint, error}` for an RDP session.
///
/// # Safety
/// `handle` must be null or valid pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_rdp_session_status_json(
    handle: *mut TbRdpSessionHandle,
) -> *mut c_char {
    if handle.is_null() {
        return err_json("null handle");
    }
    let h = unsafe { &*handle };
    serde_json::to_string(&h.session.status()).map_or_else(err_json, rust_to_c_string)
}

/// Gracefully closes and frees an RDP session handle.
///
/// # Safety
/// `handle` must be null or valid pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_rdp_session_free(handle: *mut TbRdpSessionHandle) {
    if !handle.is_null() {
        let h = unsafe { Box::from_raw(handle) };
        h.session.close();
    }
}

/// Opaque handle to a live local PTY session (Unix `openpty` or Windows ConPTY).
pub struct TbPtyHandle {
    inner: tb_pty::LocalPtySession,
}

/// Spawns a live local PTY shell (Unix `openpty` or Windows ConPTY).
///
/// # Safety
/// `shell_utf8` must be null or valid UTF-8 C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_pty_spawn(
    shell_utf8: *const c_char,
    cols: u16,
    rows: u16,
) -> *mut TbPtyHandle {
    let shell_opt = c_str_to_rust(shell_utf8);
    match tb_pty::LocalPtySession::spawn(shell_opt.as_deref(), cols.max(1), rows.max(1)) {
        Ok(session) => Box::into_raw(Box::new(TbPtyHandle { inner: session })),
        Err(_) => ptr::null_mut(),
    }
}

/// Reads available output bytes from the local PTY without blocking.
///
/// # Safety
/// `handle` must be valid and `out_buf` must point to at least `cap` writable bytes.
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

/// Writes input bytes to the local PTY.
///
/// # Safety
/// `handle` must be valid and `data` must point to at least `len` readable bytes.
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

/// Resizes the local PTY window.
///
/// # Safety
/// `handle` must be null or valid pointer.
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

/// Returns non-zero once the local PTY shell has exited or reached EOF.
///
/// # Safety
/// `handle` must be null or a valid pointer returned by [`tb_pty_spawn`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_pty_is_closed(handle: *mut TbPtyHandle) -> u8 {
    if handle.is_null() {
        return 1;
    }
    let h = unsafe { &*handle };
    u8::from(h.inner.is_closed())
}

/// Closes and frees a local PTY handle cleanly.
///
/// # Safety
/// `handle` must be null or valid pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tb_pty_free(handle: *mut TbPtyHandle) {
    if !handle.is_null() {
        unsafe { drop(Box::from_raw(handle)) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ffi_abi_v2_cell_size_and_safe_mode_roundtrip() {
        assert_eq!(tb_abi_version(), 2);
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

            let mut out_lease = empty_lease();
            assert_eq!(tb_term_lock_frame_out(term, &raw mut out_lease), 0);
            assert_eq!(out_lease.cols, 80);
            assert_eq!(out_lease.rows, 24);
            assert_eq!((*out_lease.cells).codepoint, 'H' as u32);
            tb_term_unlock_frame_ptr(&raw mut out_lease);
            assert!(out_lease.guard_ptr.is_null());

            tb_term_free(term);
        }

        // Verify tb_ssh_session_open handles closed/unreachable local port cleanly without crashing
        let host = CString::new("127.0.0.1").unwrap();
        let user = CString::new("termbase-test").unwrap();
        let ssh_handle = unsafe {
            tb_ssh_session_open(
                host.as_ptr(),
                1,
                user.as_ptr(),
                ptr::null(),
                ptr::null(),
                80,
                24,
            )
        };
        assert!(!ssh_handle.is_null());
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while unsafe { tb_ssh_session_is_closed(ssh_handle) } == 0
            && std::time::Instant::now() < deadline
        {
            std::thread::sleep(Duration::from_millis(25));
        }
        let status_ptr = unsafe { tb_ssh_session_status_json(ssh_handle) };
        assert!(!status_ptr.is_null());
        let status_json = unsafe { CStr::from_ptr(status_ptr).to_str().unwrap().to_owned() };
        unsafe { tb_string_free(status_ptr) };
        assert!(status_json.contains("\"closed\":true"));
        unsafe { tb_ssh_session_free(ssh_handle) };

        let cmd = CString::new("rm -rf /var/lib/postgresql").unwrap();
        unsafe {
            let raw_ptr = tb_safemode_evaluate_json(cmd.as_ptr(), 3, 2, 1);
            assert!(!raw_ptr.is_null());
            let verdict_json = CStr::from_ptr(raw_ptr).to_str().unwrap().to_owned();
            tb_string_free(raw_ptr);
            assert!(verdict_json.contains("Recursive Force Delete"));
        }
    }

    #[test]
    fn ffi_import_competitors_roundtrip() {
        unsafe {
            let fmts_ptr = tb_import_formats_json();
            assert!(!fmts_ptr.is_null());
            let fmts_json = CStr::from_ptr(fmts_ptr).to_str().unwrap().to_owned();
            tb_string_free(fmts_ptr);
            assert!(fmts_json.contains("\"ssh-config\""));
            assert!(fmts_json.contains("\"putty\""));
            assert!(fmts_json.contains("\"mobaxterm\""));
            assert!(fmts_json.contains("\"json\""));

            let fmt = CString::new("auto").unwrap();
            let body = CString::new(
                r#"{"hosts":[{"label":"prod-sg","address":"10.0.1.5","port":22,"username":"ops"}]}"#,
            )
            .unwrap();
            let fname = CString::new("termius-export.json").unwrap();
            let vid = CString::new("personal").unwrap();
            let parsed_ptr =
                tb_import_parse_json(fmt.as_ptr(), body.as_ptr(), fname.as_ptr(), vid.as_ptr());
            assert!(!parsed_ptr.is_null());
            let parsed_json = CStr::from_ptr(parsed_ptr).to_str().unwrap().to_owned();
            tb_string_free(parsed_ptr);
            assert!(parsed_json.contains("\"detected_format\":\"termius-json\""));
            assert!(parsed_json.contains("prod-sg"));
        }
    }
}
