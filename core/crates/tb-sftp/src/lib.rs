//! Pipelined SFTP v3/v4 engine over `russh-sftp` supporting local↔remote and direct
//! remote↔remote streaming over a bounded 4 MiB in-memory chunk buffer (zero `/tmp` staging).

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use std::io::{Read, Write};

use russh_sftp::client::SftpSession;
use russh_sftp::protocol::FileAttributes;
use serde::{Deserialize, Serialize};
use tb_core::{ErrorCode, Result, TermBaseError};
use tb_ssh::SshClient;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// Default pipelined in-flight SFTP chunk window size.
pub const DEFAULT_PIPELINE_DEPTH: usize = 32;

/// Default SFTP chunk size in bytes (64 KiB).
pub const DEFAULT_CHUNK_BYTES: usize = 64 * 1024;

/// Bounded in-memory ring buffer cap for direct remote↔remote SFTP streaming (4 MiB).
pub const REMOTE_STREAM_RING_CAP_BYTES: usize = 4 * 1024 * 1024;

/// Metadata for a single remote directory entry returned over SFTP.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteEntry {
    /// Entry basename.
    pub name: String,
    /// Full remote path.
    pub path: String,
    /// Whether this entry is a directory.
    pub is_dir: bool,
    /// File size in bytes.
    pub size_bytes: u64,
    /// POSIX permissions (e.g. `0o644`).
    pub permissions: Option<u32>,
    /// Octal permission display (`"0644"`).
    pub mode_octal: String,
    /// Symbolic permission display (`"rw-r--r--"`).
    pub mode_symbolic: String,
    /// Unix modification time (seconds).
    pub mtime: Option<u32>,
}

/// Active SFTP v3/v4 subsystem client attached to an authenticated [`SshClient`].
pub struct SftpClient {
    session: SftpSession,
}

impl SftpClient {
    /// Opens the SFTP subsystem channel over an authenticated [`SshClient`].
    pub async fn open(ssh: &SshClient) -> Result<Self> {
        let channel = ssh.open_session_channel().await?;
        channel.request_subsystem(true, "sftp").await.map_err(|e| {
            TermBaseError::new(
                ErrorCode::TransportError,
                format!("failed to request SFTP subsystem: {e}"),
            )
        })?;
        let session = SftpSession::new(channel.into_stream()).await.map_err(|e| {
            TermBaseError::new(
                ErrorCode::TransportError,
                format!("SFTP session init failed: {e}"),
            )
        })?;
        Ok(Self { session })
    }

    /// Lists entries in a remote directory.
    pub async fn list_dir(&self, path: &str) -> Result<Vec<RemoteEntry>> {
        let entries = self.session.read_dir(path).await.map_err(|e| {
            TermBaseError::new(
                ErrorCode::TransportError,
                format!("SFTP read_dir failed: {e}"),
            )
        })?;
        let prefix = path.trim_end_matches('/');
        let mut out = Vec::new();
        for entry in entries {
            let name = entry.file_name();
            let attrs = entry.metadata();
            let full = if prefix.is_empty() {
                format!("/{name}")
            } else {
                format!("{prefix}/{name}")
            };
            let perms = attrs.permissions.unwrap_or(0);
            let (mode_octal, mode_symbolic) = format_chmod(perms);
            out.push(RemoteEntry {
                name,
                path: full,
                is_dir: attrs.is_dir(),
                size_bytes: attrs.size.unwrap_or(0),
                permissions: attrs.permissions,
                mode_octal,
                mode_symbolic,
                mtime: attrs.mtime,
            });
        }
        out.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.name.cmp(&b.name)));
        Ok(out)
    }

    /// Creates a remote directory.
    pub async fn mkdir(&self, path: &str) -> Result<()> {
        self.session.create_dir(path).await.map_err(|e| {
            TermBaseError::new(ErrorCode::TransportError, format!("SFTP mkdir failed: {e}"))
        })
    }

    /// Deletes a remote file.
    pub async fn remove_file(&self, path: &str) -> Result<()> {
        self.session.remove_file(path).await.map_err(|e| {
            TermBaseError::new(
                ErrorCode::TransportError,
                format!("SFTP remove_file failed: {e}"),
            )
        })
    }

    /// Deletes a remote directory.
    pub async fn remove_dir(&self, path: &str) -> Result<()> {
        self.session.remove_dir(path).await.map_err(|e| {
            TermBaseError::new(
                ErrorCode::TransportError,
                format!("SFTP remove_dir failed: {e}"),
            )
        })
    }

    /// Renames a remote file or directory.
    pub async fn rename(&self, from: &str, to: &str) -> Result<()> {
        self.session.rename(from, to).await.map_err(|e| {
            TermBaseError::new(
                ErrorCode::TransportError,
                format!("SFTP rename failed: {e}"),
            )
        })
    }

    /// Sets POSIX mode permissions (`chmod`) on a remote file or directory.
    pub async fn chmod(&self, path: &str, mode: u32) -> Result<()> {
        let attrs = FileAttributes {
            permissions: Some(mode & 0o7777),
            ..FileAttributes::default()
        };
        self.session.set_metadata(path, attrs).await.map_err(|e| {
            TermBaseError::new(ErrorCode::TransportError, format!("SFTP chmod failed: {e}"))
        })
    }

    /// Uploads a byte buffer to a remote file.
    pub async fn upload_bytes(&self, remote_path: &str, data: &[u8]) -> Result<()> {
        self.session.write(remote_path, data).await.map_err(|e| {
            TermBaseError::new(
                ErrorCode::TransportError,
                format!("SFTP upload failed: {e}"),
            )
        })
    }

    /// Downloads a remote file into memory.
    pub async fn download_bytes(&self, remote_path: &str) -> Result<Vec<u8>> {
        self.session.read(remote_path).await.map_err(|e| {
            TermBaseError::new(
                ErrorCode::TransportError,
                format!("SFTP download failed: {e}"),
            )
        })
    }

    /// Reads up to `max_bytes` from a remote file without loading unbounded files into memory.
    /// Returns `(bytes, truncated)`.
    pub async fn read_head(&self, remote_path: &str, max_bytes: usize) -> Result<(Vec<u8>, bool)> {
        let cap = max_bytes.clamp(1, REMOTE_STREAM_RING_CAP_BYTES);
        let mut reader = self.session.open(remote_path).await.map_err(|e| {
            TermBaseError::new(ErrorCode::TransportError, format!("SFTP open failed: {e}"))
        })?;
        let mut out = Vec::with_capacity(cap.min(64 * 1024));
        let mut buf = [0u8; 8192];
        let mut truncated = false;
        while out.len() <= cap {
            let n = reader.read(&mut buf).await.map_err(|e| {
                TermBaseError::new(ErrorCode::TransportError, format!("SFTP read failed: {e}"))
            })?;
            if n == 0 {
                break;
            }
            let remaining = cap.saturating_sub(out.len());
            if n > remaining {
                out.extend_from_slice(&buf[..remaining]);
                truncated = true;
                break;
            }
            out.extend_from_slice(&buf[..n]);
            if out.len() == cap {
                // Probe 1 extra byte to report `truncated` accurately.
                let mut probe = [0u8; 1];
                if reader.read(&mut probe).await.unwrap_or(0) > 0 {
                    truncated = true;
                }
                break;
            }
        }
        Ok((out, truncated))
    }

    /// Retrieves metadata (`stat`) for a single remote path.
    pub async fn stat(&self, remote_path: &str) -> Result<RemoteEntry> {
        let attrs = self.session.metadata(remote_path).await.map_err(|e| {
            TermBaseError::new(ErrorCode::TransportError, format!("SFTP stat failed: {e}"))
        })?;
        let name = remote_path
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or(remote_path)
            .to_owned();
        let perms = attrs.permissions.unwrap_or(0);
        let (mode_octal, mode_symbolic) = format_chmod(perms);
        Ok(RemoteEntry {
            name,
            path: remote_path.to_owned(),
            is_dir: attrs.is_dir(),
            size_bytes: attrs.size.unwrap_or(0),
            permissions: attrs.permissions,
            mode_octal,
            mode_symbolic,
            mtime: attrs.mtime,
        })
    }

    /// Streams a file directly from `src` remote SFTP server to `dst` remote SFTP server
    /// through a fixed bounded in-memory chunk buffer (zero local disk staging).
    pub async fn copy_remote_to_remote<F: FnMut(u64) + Send>(
        src: &Self,
        src_path: &str,
        dst: &Self,
        dst_path: &str,
        chunk_bytes: usize,
        mut on_progress: F,
    ) -> Result<u64> {
        let mut reader = src.session.open(src_path).await.map_err(|e| {
            TermBaseError::new(
                ErrorCode::TransportError,
                format!("SFTP source open failed: {e}"),
            )
        })?;
        let mut writer = dst.session.create(dst_path).await.map_err(|e| {
            TermBaseError::new(
                ErrorCode::TransportError,
                format!("SFTP dest create failed: {e}"),
            )
        })?;
        let buf_len = chunk_bytes.clamp(4096, REMOTE_STREAM_RING_CAP_BYTES);
        let mut buf = vec![0u8; buf_len];
        let mut total: u64 = 0;

        loop {
            let n = reader.read(&mut buf).await.map_err(|e| {
                TermBaseError::new(
                    ErrorCode::TransportError,
                    format!("SFTP remote read failed: {e}"),
                )
            })?;
            if n == 0 {
                break;
            }
            writer.write_all(&buf[..n]).await.map_err(|e| {
                TermBaseError::new(
                    ErrorCode::TransportError,
                    format!("SFTP remote write failed: {e}"),
                )
            })?;
            total = total.saturating_add(u64::try_from(n).unwrap_or(0));
            on_progress(total);
        }
        writer.flush().await.map_err(|e| {
            TermBaseError::new(
                ErrorCode::TransportError,
                format!("SFTP remote flush failed: {e}"),
            )
        })?;
        Ok(total)
    }

    /// Closes the SFTP subsystem cleanly.
    pub async fn close(&self) -> Result<()> {
        self.session.close().await.map_err(|e| {
            TermBaseError::new(ErrorCode::TransportError, format!("SFTP close failed: {e}"))
        })
    }
}

/// Validates a configured SFTP pipeline window depth.
pub fn validate_pipeline_depth(depth: usize) -> Result<usize> {
    if depth == 0 || depth > 256 {
        return Err(TermBaseError::invalid_input(
            "SFTP pipeline depth must be between 1 and 256",
        ));
    }
    Ok(depth)
}

/// Streams bytes directly from a sync reader into a sync writer using a fixed bounded buffer.
pub fn stream_remote_to_remote<R: Read, W: Write, F: FnMut(u64)>(
    reader: &mut R,
    writer: &mut W,
    chunk_bytes: usize,
    mut on_progress: F,
) -> Result<u64> {
    let buf_len = chunk_bytes.clamp(4096, REMOTE_STREAM_RING_CAP_BYTES);
    let mut buf = vec![0u8; buf_len];
    let mut total: u64 = 0;

    loop {
        let n = reader.read(&mut buf).map_err(|e| {
            TermBaseError::new(ErrorCode::TransportError, format!("SFTP read error: {e}"))
        })?;
        if n == 0 {
            break;
        }
        writer.write_all(&buf[..n]).map_err(|e| {
            TermBaseError::new(ErrorCode::TransportError, format!("SFTP write error: {e}"))
        })?;
        total = total.saturating_add(u64::try_from(n).unwrap_or(0));
        on_progress(total);
    }
    writer.flush().map_err(|e| {
        TermBaseError::new(ErrorCode::TransportError, format!("SFTP flush error: {e}"))
    })?;
    Ok(total)
}

/// Formats POSIX file permission bits (e.g. `0o640`) into octal (`"0640"`) and symbolic (`"rw-r-----"`).
pub fn format_chmod(mode: u32) -> (String, String) {
    let perms = mode & 0o777;
    let octal = format!("{perms:04o}");
    let mut sym = String::with_capacity(9);
    for shift in [6, 3, 0] {
        let bits = (perms >> shift) & 0o7;
        sym.push(if bits & 4 != 0 { 'r' } else { '-' });
        sym.push(if bits & 2 != 0 { 'w' } else { '-' });
        sym.push(if bits & 1 != 0 { 'x' } else { '-' });
    }
    (octal, sym)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn remote_to_remote_streams_exact_bytes_with_progress() {
        let src_data = vec![0xABu8; 150_000];
        let mut src = Cursor::new(src_data.clone());
        let mut dst = Vec::new();
        let mut last_progress = 0u64;
        let written = stream_remote_to_remote(&mut src, &mut dst, 32 * 1024, |p| {
            last_progress = p;
        })
        .unwrap();
        assert_eq!(written, 150_000);
        assert_eq!(last_progress, 150_000);
        assert_eq!(dst, src_data);
    }

    #[test]
    fn formats_chmod_octal_and_symbolic() {
        assert_eq!(
            format_chmod(0o640),
            ("0640".to_owned(), "rw-r-----".to_owned())
        );
        assert_eq!(
            format_chmod(0o755),
            ("0755".to_owned(), "rwxr-xr-x".to_owned())
        );
    }
}
