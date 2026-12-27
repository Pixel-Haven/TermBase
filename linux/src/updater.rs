//! Clean-room Ed25519-verified OTA self-updater for TermBase Linux (1:1 parity with macOS & Windows).
//! Supports atomic in-place self-updates for AppImage, `.deb` (via PolicyKit `pkexec`), `.rpm`
//! (via PolicyKit `pkexec`), and portable `.tar.gz` installations.

#![allow(dead_code)]

use std::fmt::Write as _;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use tb_cloud_api::{OtaUpdateCheckResponse, download_and_verify_ota_artifact};
use tb_core::{ErrorCode, Result, TermBaseError};

/// How TermBase is currently installed on this Linux machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinuxInstallKind {
    /// Running from a portable AppImage (`$APPIMAGE` is set).
    AppImage(PathBuf),
    /// Installed via Debian/Ubuntu `.deb` package (`dpkg`).
    Deb(PathBuf),
    /// Installed via Fedora/RHEL `.rpm` package (`rpm`).
    Rpm(PathBuf),
    /// Running from a portable tarball or user-local binary path.
    Portable(PathBuf),
}

impl LinuxInstallKind {
    /// Auto-detects the running Linux installation mechanism.
    pub fn detect() -> Self {
        if let Some(appimage) = std::env::var_os("APPIMAGE") {
            let p = PathBuf::from(appimage);
            if p.is_file() {
                return Self::AppImage(p);
            }
        }
        let exe =
            std::env::current_exe().unwrap_or_else(|_| PathBuf::from("/usr/bin/termbase-desktop"));
        let exe_str = exe.to_string_lossy();
        if exe_str.starts_with("/usr/") {
            if Command::new("dpkg-query")
                .args(["-S", exe_str.as_ref()])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|s| s.success())
            {
                return Self::Deb(exe);
            }
            if Command::new("rpm")
                .args(["-qf", exe_str.as_ref()])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|s| s.success())
            {
                return Self::Rpm(exe);
            }
        }
        Self::Portable(exe)
    }

    /// Preferred artifact format query value sent to `/v2/updates/latest?format=...`.
    pub const fn preferred_format(&self) -> &'static str {
        match self {
            Self::AppImage(_) => "appimage",
            Self::Deb(_) => "deb",
            Self::Rpm(_) => "rpm",
            Self::Portable(_) => "tar.gz",
        }
    }

    /// Human-readable description of the self-update strategy shown in the Ready state.
    pub const fn ready_description(&self) -> &'static str {
        match self {
            Self::AppImage(_) => {
                "Ed25519 manifest signature and SHA-256 checksum verified. TermBase will swap the AppImage atomically in place and relaunch."
            }
            Self::Deb(_) => {
                "Ed25519 manifest signature and SHA-256 checksum verified. TermBase will upgrade the .deb package (via PolicyKit) and relaunch."
            }
            Self::Rpm(_) => {
                "Ed25519 manifest signature and SHA-256 checksum verified. TermBase will upgrade the .rpm package (via PolicyKit) and relaunch."
            }
            Self::Portable(_) => {
                "Ed25519 manifest signature and SHA-256 checksum verified. TermBase will update in place and relaunch."
            }
        }
    }
}

/// Verified update package staged in a private temporary directory, ready for install & relaunch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StagedLinuxUpdate {
    pub file_path: PathBuf,
    pub stage_root: PathBuf,
    pub filename: String,
    pub version: String,
    pub build_number: u64,
    pub install_kind: LinuxInstallKind,
}

/// CPU architecture slug matching `/v2/updates/latest`.
pub const fn current_arch() -> &'static str {
    if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x64"
    }
}

/// Compile-time monotonic desktop build number (injected via `TERMBASE_BUILD_NUMBER` in CI).
pub const fn current_build_number() -> u64 {
    if let Some(raw) = option_env!("TERMBASE_BUILD_NUMBER") {
        let bytes = raw.as_bytes();
        let mut val: u64 = 0;
        let mut idx = 0;
        let mut valid = !bytes.is_empty();
        while idx < bytes.len() {
            let b = bytes[idx];
            if b >= b'0' && b <= b'9' {
                val = val * 10 + (b - b'0') as u64;
            } else {
                valid = false;
                break;
            }
            idx += 1;
        }
        if valid && val > 0 {
            return val;
        }
    }
    15
}

/// Formats byte counts cleanly (`12.4 MB`, `940 KB`, `512 B`).
#[allow(clippy::cast_precision_loss)]
pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut val = bytes as f64;
    let mut idx = 0usize;
    while val >= 1024.0 && idx < UNITS.len() - 1 {
        val /= 1024.0;
        idx += 1;
    }
    if idx == 0 {
        format!("{bytes} B")
    } else {
        format!("{val:.1} {}", UNITS[idx])
    }
}

/// Single-quotes a string safely for POSIX `/bin/sh`.
pub fn shell_quote(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 2);
    out.push('\'');
    for ch in raw.chars() {
        if ch == '\'' {
            out.push_str("'\"'\"'");
        } else {
            out.push(ch);
        }
    }
    out.push('\'');
    out
}

fn has_extension(filename: &str, ext: &str) -> bool {
    Path::new(filename)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

fn is_tar_gz(filename: &str) -> bool {
    filename.to_ascii_lowercase().ends_with(".tar.gz")
}

/// Validates leading magic bytes for supported Linux update packages.
pub fn validate_package_magic(filename: &str, header: &[u8]) -> Result<()> {
    if has_extension(filename, "appimage") {
        if header.len() >= 4 && header[..4] == [0x7F, b'E', b'L', b'F'] {
            return Ok(());
        }
        return Err(TermBaseError::new(
            ErrorCode::CryptoError,
            "Downloaded AppImage is not a valid ELF executable",
        ));
    }
    if has_extension(filename, "deb") {
        if header.len() >= 8 && &header[..8] == b"!<arch>\n" {
            return Ok(());
        }
        return Err(TermBaseError::new(
            ErrorCode::CryptoError,
            "Downloaded .deb archive has an invalid Debian package header",
        ));
    }
    if has_extension(filename, "rpm") {
        if header.len() >= 4 && header[..4] == [0xED, 0xAB, 0xEE, 0xDB] {
            return Ok(());
        }
        return Err(TermBaseError::new(
            ErrorCode::CryptoError,
            "Downloaded .rpm package has an invalid RPM header",
        ));
    }
    if is_tar_gz(filename) {
        if header.len() >= 2 && header[..2] == [0x1F, 0x8B] {
            return Ok(());
        }
        return Err(TermBaseError::new(
            ErrorCode::CryptoError,
            "Downloaded .tar.gz archive has an invalid gzip header",
        ));
    }
    Err(TermBaseError::new(
        ErrorCode::InvalidInput,
        format!("Unsupported Linux update package format: {filename}"),
    ))
}

/// Streams, SHA-256 verifies, and stages the Linux update artifact in a private temp directory.
pub async fn download_and_stage_update<FP, FS>(
    resp: &OtaUpdateCheckResponse,
    install_kind: LinuxInstallKind,
    on_progress: FP,
    mut on_stage: FS,
) -> Result<StagedLinuxUpdate>
where
    FP: FnMut(u64, u64),
    FS: FnMut(&str),
{
    let art = resp.artifact.as_ref().ok_or_else(|| {
        TermBaseError::new(
            ErrorCode::InvalidInput,
            "Update response does not contain a Linux artifact",
        )
    })?;

    let safe_name = Path::new(&art.filename)
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("TermBase-update.AppImage")
        .to_owned();

    let stage_root = std::env::temp_dir().join(format!(
        "termbase-update-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis())
    ));
    std::fs::create_dir_all(&stage_root).map_err(|e| {
        TermBaseError::new(ErrorCode::StorageError, format!("create staging dir: {e}"))
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = std::fs::set_permissions(&stage_root, std::fs::Permissions::from_mode(0o700));
    }

    let dest_path = stage_root.join(&safe_name);
    let dl_res = download_and_verify_ota_artifact(
        &art.download_url,
        &art.sha256,
        art.size_bytes,
        &dest_path,
        on_progress,
    )
    .await;

    if let Err(err) = dl_res {
        let _ = std::fs::remove_dir_all(&stage_root);
        return Err(err);
    }

    on_stage("Validating Linux package integrity…");
    let mut hdr = [0u8; 8];
    let read_res = std::fs::File::open(&dest_path)
        .and_then(|mut f| f.read(&mut hdr))
        .map_err(|e| TermBaseError::new(ErrorCode::StorageError, format!("read staged file: {e}")));
    match read_res {
        Ok(n) => {
            if let Err(err) = validate_package_magic(&safe_name, &hdr[..n]) {
                let _ = std::fs::remove_dir_all(&stage_root);
                return Err(err);
            }
        }
        Err(err) => {
            let _ = std::fs::remove_dir_all(&stage_root);
            return Err(err);
        }
    }

    #[cfg(unix)]
    if has_extension(&safe_name, "appimage") {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = std::fs::set_permissions(&dest_path, std::fs::Permissions::from_mode(0o755));
    }

    Ok(StagedLinuxUpdate {
        file_path: dest_path,
        stage_root,
        filename: safe_name,
        version: resp.latest_version.clone(),
        build_number: resp.build_number,
        install_kind,
    })
}

/// Spawns a detached POSIX shell updater that waits for this PID to exit, applies the verified
/// package (AppImage atomic swap, `.deb`/`.rpm` via `pkexec`, or `.tar.gz` binary swap), and relaunches TermBase.
#[allow(clippy::too_many_lines)]
pub fn launch_self_install_and_relaunch(staged: &StagedLinuxUpdate) -> Result<()> {
    if !staged.file_path.is_file() {
        return Err(TermBaseError::new(
            ErrorCode::StorageError,
            "Staged update file is missing",
        ));
    }

    let pid = std::process::id();
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_owned());
    let logs_dir = PathBuf::from(&home)
        .join(".local")
        .join("state")
        .join("termbase");
    let _ = std::fs::create_dir_all(&logs_dir);
    let log_path = logs_dir.join("ota-update.log");
    let script_path = staged.stage_root.join("apply_ota_update.sh");

    let mut script = String::with_capacity(2048);
    let _ = writeln!(script, "#!/bin/sh");
    let _ = writeln!(script, "set -eu");
    let _ = writeln!(script, "OLD_PID={pid}");
    let _ = writeln!(
        script,
        "STAGED={}",
        shell_quote(&staged.file_path.to_string_lossy())
    );
    let _ = writeln!(
        script,
        "STAGE_ROOT={}",
        shell_quote(&staged.stage_root.to_string_lossy())
    );
    let _ = writeln!(
        script,
        "log() {{ printf '[%s] %s\\n' \"$(date -u '+%Y-%m-%dT%H:%M:%SZ')\" \"$1\"; }}"
    );
    let _ = writeln!(
        script,
        "log \"Starting TermBase Linux OTA update (OLD_PID=$OLD_PID STAGED=$STAGED)\""
    );
    let _ = writeln!(script, "i=0");
    let _ = writeln!(script, "while kill -0 \"$OLD_PID\" 2>/dev/null; do");
    let _ = writeln!(script, "  i=$((i + 1))");
    let _ = writeln!(
        script,
        "  if [ \"$i\" -eq 50 ]; then log \"Old PID still alive at 10s; sending SIGTERM\"; kill -TERM \"$OLD_PID\" 2>/dev/null || true; fi"
    );
    let _ = writeln!(
        script,
        "  if [ \"$i\" -ge 75 ]; then log \"Old PID still alive at 15s; sending SIGKILL\"; kill -KILL \"$OLD_PID\" 2>/dev/null || true; sleep 0.5; break; fi"
    );
    let _ = writeln!(script, "  sleep 0.2");
    let _ = writeln!(script, "done");

    if has_extension(&staged.filename, "appimage") {
        let target = match &staged.install_kind {
            LinuxInstallKind::AppImage(p) => p.clone(),
            _ => PathBuf::from(&home)
                .join(".local")
                .join("bin")
                .join("TermBase.AppImage"),
        };
        let target_dir = target
            .parent()
            .map_or_else(|| PathBuf::from(&home), Path::to_path_buf);
        let new_stage = target_dir.join(".TermBase.AppImage.ota-new");
        let _ = writeln!(script, "TARGET={}", shell_quote(&target.to_string_lossy()));
        let _ = writeln!(
            script,
            "TARGET_DIR={}",
            shell_quote(&target_dir.to_string_lossy())
        );
        let _ = writeln!(
            script,
            "NEW_STAGE={}",
            shell_quote(&new_stage.to_string_lossy())
        );
        let _ = writeln!(script, "mkdir -p \"$TARGET_DIR\"");
        let _ = writeln!(script, "cp -f \"$STAGED\" \"$NEW_STAGE\"");
        let _ = writeln!(script, "chmod 0755 \"$NEW_STAGE\"");
        let _ = writeln!(script, "mv -f \"$NEW_STAGE\" \"$TARGET\"");
        let _ = writeln!(
            script,
            "log \"Atomic AppImage swap succeeded; relaunching $TARGET\""
        );
        let _ = writeln!(script, "nohup \"$TARGET\" >/dev/null 2>&1 &");
    } else if has_extension(&staged.filename, "deb") {
        let _ = writeln!(script, "log \"Installing verified .deb via PolicyKit\"");
        let _ = writeln!(script, "if command -v pkexec >/dev/null 2>&1; then");
        let _ = writeln!(
            script,
            "  pkexec apt-get install -y --allow-downgrades \"$STAGED\" || pkexec dpkg -i \"$STAGED\""
        );
        let _ = writeln!(script, "else");
        let _ = writeln!(script, "  dpkg -i \"$STAGED\"");
        let _ = writeln!(script, "fi");
        let _ = writeln!(
            script,
            "log \"Package upgrade finished; relaunching termbase-desktop\""
        );
        let _ = writeln!(script, "nohup /usr/bin/termbase-desktop >/dev/null 2>&1 &");
    } else if has_extension(&staged.filename, "rpm") {
        let _ = writeln!(script, "log \"Installing verified .rpm via PolicyKit\"");
        let _ = writeln!(script, "if command -v pkexec >/dev/null 2>&1; then");
        let _ = writeln!(
            script,
            "  if command -v dnf >/dev/null 2>&1; then pkexec dnf install -y \"$STAGED\"; else pkexec rpm -Uvh --replacepkgs \"$STAGED\"; fi"
        );
        let _ = writeln!(script, "else");
        let _ = writeln!(script, "  rpm -Uvh --replacepkgs \"$STAGED\"");
        let _ = writeln!(script, "fi");
        let _ = writeln!(
            script,
            "log \"Package upgrade finished; relaunching termbase-desktop\""
        );
        let _ = writeln!(script, "nohup /usr/bin/termbase-desktop >/dev/null 2>&1 &");
    } else if is_tar_gz(&staged.filename) {
        let target_exe = match &staged.install_kind {
            LinuxInstallKind::Portable(p)
            | LinuxInstallKind::Deb(p)
            | LinuxInstallKind::Rpm(p)
            | LinuxInstallKind::AppImage(p) => p.clone(),
        };
        let target_dir = target_exe.parent().map_or_else(
            || PathBuf::from(&home).join(".local/bin"),
            Path::to_path_buf,
        );
        let _ = writeln!(
            script,
            "TARGET_EXE={}",
            shell_quote(&target_exe.to_string_lossy())
        );
        let _ = writeln!(
            script,
            "TARGET_DIR={}",
            shell_quote(&target_dir.to_string_lossy())
        );
        let _ = writeln!(script, "EXTRACT_DIR=\"$STAGE_ROOT/extracted\"");
        let _ = writeln!(script, "mkdir -p \"$EXTRACT_DIR\"");
        let _ = writeln!(script, "tar -xzf \"$STAGED\" -C \"$EXTRACT_DIR\"");
        let _ = writeln!(
            script,
            "NEW_BIN=\"$(find \"$EXTRACT_DIR\" -type f -name termbase-desktop | head -n 1)\""
        );
        let _ = writeln!(
            script,
            "if [ -z \"$NEW_BIN\" ]; then log \"ERROR: termbase-desktop not found in archive\"; exit 1; fi"
        );
        let _ = writeln!(script, "mkdir -p \"$TARGET_DIR\"");
        let _ = writeln!(script, "cp -f \"$NEW_BIN\" \"$TARGET_EXE.ota-new\"");
        let _ = writeln!(script, "chmod 0755 \"$TARGET_EXE.ota-new\"");
        let _ = writeln!(script, "mv -f \"$TARGET_EXE.ota-new\" \"$TARGET_EXE\"");
        let _ = writeln!(
            script,
            "NEW_CLI=\"$(find \"$EXTRACT_DIR\" -type f -name termbase | head -n 1 || true)\""
        );
        let _ = writeln!(
            script,
            "if [ -n \"$NEW_CLI\" ] && [ -f \"$TARGET_DIR/termbase\" ]; then cp -f \"$NEW_CLI\" \"$TARGET_DIR/termbase.ota-new\" && chmod 0755 \"$TARGET_DIR/termbase.ota-new\" && mv -f \"$TARGET_DIR/termbase.ota-new\" \"$TARGET_DIR/termbase\"; fi"
        );
        let _ = writeln!(
            script,
            "log \"Portable swap succeeded; relaunching $TARGET_EXE\""
        );
        let _ = writeln!(script, "nohup \"$TARGET_EXE\" >/dev/null 2>&1 &");
    } else {
        return Err(TermBaseError::new(
            ErrorCode::InvalidInput,
            format!("Unsupported staged update package: {}", staged.filename),
        ));
    }

    let _ = writeln!(script, "sleep 1");
    let _ = writeln!(script, "rm -rf \"$STAGE_ROOT\"");

    std::fs::write(&script_path, script).map_err(|e| {
        TermBaseError::new(
            ErrorCode::StorageError,
            format!("write updater script: {e}"),
        )
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = std::fs::set_permissions(&script_path, std::fs::Permissions::from_mode(0o700));
    }

    let launcher_cmd = format!(
        "nohup /bin/sh {} >>{} 2>&1 </dev/null &",
        shell_quote(&script_path.to_string_lossy()),
        shell_quote(&log_path.to_string_lossy())
    );
    Command::new("/bin/sh")
        .args(["-c", &launcher_cmd])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| {
            TermBaseError::new(ErrorCode::TransportError, format!("launch updater: {e}"))
        })?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_bytes_human_readable() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(2048), "2.0 KB");
        assert_eq!(format_bytes(13_036_024), "12.4 MB");
    }

    #[test]
    fn shell_quote_escapes_single_quotes() {
        assert_eq!(shell_quote("/tmp/a b/c'd"), "'/tmp/a b/c'\"'\"'d'");
    }

    #[test]
    fn package_magic_validation_covers_all_linux_formats() {
        assert!(
            validate_package_magic("TermBase.AppImage", &[0x7F, b'E', b'L', b'F', 2, 1]).is_ok()
        );
        assert!(validate_package_magic("TermBase.AppImage", b"not-an-elf").is_err());
        assert!(validate_package_magic("TermBase.deb", b"!<arch>\n").is_ok());
        assert!(validate_package_magic("TermBase.deb", b"bad-deb!").is_err());
        assert!(validate_package_magic("TermBase.rpm", &[0xED, 0xAB, 0xEE, 0xDB, 3, 0]).is_ok());
        assert!(validate_package_magic("TermBase.rpm", b"bad-rpm!").is_err());
        assert!(validate_package_magic("TermBase.tar.gz", &[0x1F, 0x8B, 0x08]).is_ok());
        assert!(validate_package_magic("TermBase.tar.gz", b"PK\x03\x04").is_err());
    }

    #[test]
    fn build_number_is_positive() {
        assert!(current_build_number() >= 15);
    }
}
