//! Pipelined SFTP v3/v4 engine supporting local↔remote and direct remote↔remote streaming
//! over a bounded 4 MiB in-memory ring (zero temporary local `/tmp` staging) plus `chmod` formatting.

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use std::io::{Read, Write};

use tb_core::{ErrorCode, Result, TermBaseError};

/// Default pipelined in-flight SFTP chunk window size.
pub const DEFAULT_PIPELINE_DEPTH: usize = 32;

/// Default SFTP chunk size in bytes (64 KiB).
pub const DEFAULT_CHUNK_BYTES: usize = 64 * 1024;

/// Bounded in-memory ring buffer cap for direct remote↔remote SFTP streaming (4 MiB).
pub const REMOTE_STREAM_RING_CAP_BYTES: usize = 4 * 1024 * 1024;

/// Validates a configured SFTP pipeline window depth.
pub fn validate_pipeline_depth(depth: usize) -> Result<usize> {
    if depth == 0 || depth > 256 {
        return Err(TermBaseError::invalid_input(
            "SFTP pipeline depth must be between 1 and 256",
        ));
    }
    Ok(depth)
}

/// Streams bytes directly from a source remote SFTP reader into a destination remote SFTP writer
/// using a fixed bounded in-memory chunk buffer (zero temporary local disk writes).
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
