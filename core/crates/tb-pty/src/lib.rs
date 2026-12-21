//! Local PTY transport: real Unix `openpty` interactive shell session on macOS/Linux
//! (plus Windows ConPTY placeholder seam).

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use tb_core::{ErrorCode, Protocol, Result, TermBaseError};

/// Protocol handled by this transport crate.
pub const PROTOCOL: Protocol = Protocol::LocalPty;

/// Live interactive local PTY shell session.
#[cfg(unix)]
pub struct LocalPtySession {
    master_fd: libc::c_int,
    child_pid: libc::pid_t,
}

#[cfg(unix)]
impl LocalPtySession {
    /// Spawns a local interactive shell (defaults to `$SHELL` or `/bin/sh`) attached to a real PTY.
    pub fn spawn(shell: Option<&str>, cols: u16, rows: u16) -> Result<Self> {
        let mut master: libc::c_int = -1;
        let mut slave: libc::c_int = -1;
        let mut ws = libc::winsize {
            ws_row: rows.max(1),
            ws_col: cols.max(1),
            ws_xpixel: 0,
            ws_ypixel: 0,
        };

        let rc = unsafe {
            libc::openpty(
                &raw mut master,
                &raw mut slave,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &raw mut ws,
            )
        };
        if rc != 0 {
            return Err(TermBaseError::new(
                ErrorCode::TransportError,
                "openpty failed",
            ));
        }

        let shell_path = shell
            .map(str::to_owned)
            .or_else(|| std::env::var("SHELL").ok())
            .unwrap_or_else(|| "/bin/sh".to_owned());
        let c_shell = std::ffi::CString::new(shell_path).map_err(|_| {
            unsafe {
                libc::close(master);
                libc::close(slave);
            }
            TermBaseError::invalid_input("shell path contains interior NUL")
        })?;

        let pid = unsafe { libc::fork() };
        if pid < 0 {
            unsafe {
                libc::close(master);
                libc::close(slave);
            }
            return Err(TermBaseError::new(
                ErrorCode::TransportError,
                "fork for PTY shell failed",
            ));
        }

        if pid == 0 {
            // Child process: attach controlling terminal and exec shell.
            unsafe {
                libc::close(master);
                libc::setsid();
                #[allow(clippy::useless_conversion)]
                let _ = libc::ioctl(slave, libc::TIOCSCTTY.into(), 0);
                libc::dup2(slave, 0);
                libc::dup2(slave, 1);
                libc::dup2(slave, 2);
                if slave > 2 {
                    libc::close(slave);
                }
                let env_term = c"TERM=xterm-256color";
                libc::putenv(env_term.as_ptr().cast_mut());
                let argv = [c_shell.as_ptr(), std::ptr::null()];
                libc::execv(c_shell.as_ptr(), argv.as_ptr());
                libc::_exit(127);
            }
        }

        unsafe {
            libc::close(slave);
            let flags = libc::fcntl(master, libc::F_GETFL);
            if flags >= 0 {
                libc::fcntl(master, libc::F_SETFL, flags | libc::O_NONBLOCK);
            }
        }

        Ok(Self {
            master_fd: master,
            child_pid: pid,
        })
    }

    /// Reads available stdout/stderr bytes from the PTY without blocking.
    pub fn read_nonblocking(&self, buf: &mut [u8]) -> Result<usize> {
        let n = unsafe { libc::read(self.master_fd, buf.as_mut_ptr().cast(), buf.len()) };
        if n < 0 {
            let err = std::io::Error::last_os_error();
            if err.kind() == std::io::ErrorKind::WouldBlock {
                return Ok(0);
            }
            return Err(TermBaseError::new(
                ErrorCode::TransportError,
                format!("PTY read failed: {err}"),
            ));
        }
        Ok(usize::try_from(n).unwrap_or(0))
    }

    /// Writes keyboard input bytes to the PTY.
    pub fn write_all(&self, data: &[u8]) -> Result<()> {
        let mut offset = 0;
        while offset < data.len() {
            let slice = &data[offset..];
            let n = unsafe { libc::write(self.master_fd, slice.as_ptr().cast(), slice.len()) };
            if n < 0 {
                let err = std::io::Error::last_os_error();
                if err.kind() == std::io::ErrorKind::WouldBlock {
                    std::thread::sleep(std::time::Duration::from_millis(2));
                    continue;
                }
                return Err(TermBaseError::new(
                    ErrorCode::TransportError,
                    format!("PTY write failed: {err}"),
                ));
            }
            offset += usize::try_from(n).unwrap_or(0);
        }
        Ok(())
    }

    /// Updates PTY window dimensions (`TIOCSWINSZ`).
    pub fn resize(&self, cols: u16, rows: u16) -> Result<()> {
        let ws = libc::winsize {
            ws_row: rows.max(1),
            ws_col: cols.max(1),
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        let rc = unsafe { libc::ioctl(self.master_fd, libc::TIOCSWINSZ, &ws) };
        if rc != 0 {
            return Err(TermBaseError::new(
                ErrorCode::TransportError,
                "PTY TIOCSWINSZ resize failed",
            ));
        }
        Ok(())
    }
}

#[cfg(unix)]
impl Drop for LocalPtySession {
    fn drop(&mut self) {
        unsafe {
            libc::kill(self.child_pid, libc::SIGHUP);
            libc::close(self.master_fd);
            let mut status: libc::c_int = 0;
            libc::waitpid(self.child_pid, &raw mut status, libc::WNOHANG);
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn spawns_real_unix_pty_and_echoes_output() {
        let pty = LocalPtySession::spawn(Some("/bin/sh"), 80, 24).unwrap();
        pty.write_all(b"echo TERMBASE_PTY_OK\nexit\n").unwrap();
        let mut collected = Vec::new();
        let mut buf = [0u8; 512];
        for _ in 0..40 {
            if let Ok(n) = pty.read_nonblocking(&mut buf)
                && n > 0
            {
                collected.extend_from_slice(&buf[..n]);
                if String::from_utf8_lossy(&collected).contains("TERMBASE_PTY_OK") {
                    break;
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        assert!(
            String::from_utf8_lossy(&collected).contains("TERMBASE_PTY_OK"),
            "expected TERMBASE_PTY_OK in PTY output, got: {}",
            String::from_utf8_lossy(&collected)
        );
    }
}
