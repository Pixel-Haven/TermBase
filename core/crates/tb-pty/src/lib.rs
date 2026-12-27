//! Local PTY transport: real Unix `openpty` interactive shell session on macOS/Linux
//! and real Windows ConPTY (`CreatePseudoConsole`) interactive shell session on Windows.

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use std::sync::atomic::{AtomicBool, Ordering};

use tb_core::{ErrorCode, Protocol, Result, TermBaseError};

/// Protocol handled by this transport crate.
pub const PROTOCOL: Protocol = Protocol::LocalPty;

/// Live interactive local PTY shell session.
#[cfg(unix)]
pub struct LocalPtySession {
    master_fd: libc::c_int,
    child_pid: libc::pid_t,
    exited: AtomicBool,
}

#[cfg(unix)]
struct ShellLaunchSpec {
    c_shell: std::ffi::CString,
    c_argv0: std::ffi::CString,
    c_home: Option<std::ffi::CString>,
    should_chdir_home: bool,
}

#[cfg(unix)]
fn prepare_shell_launch(shell: Option<&str>) -> Result<ShellLaunchSpec> {
    let shell_path = shell
        .map(str::to_owned)
        .or_else(|| std::env::var("SHELL").ok())
        .unwrap_or_else(|| "/bin/sh".to_owned());
    let shell_basename = std::path::Path::new(&shell_path)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("sh");
    let login_argv0 = if shell.is_none() {
        format!("-{shell_basename}")
    } else {
        shell_path.clone()
    };
    let c_home = std::env::var("HOME")
        .ok()
        .filter(|h| !h.trim().is_empty())
        .and_then(|h| std::ffi::CString::new(h).ok());
    let should_chdir_home =
        std::env::current_dir().map_or(true, |p| p == std::path::Path::new("/"));
    let c_shell = std::ffi::CString::new(shell_path)
        .map_err(|_| TermBaseError::invalid_input("shell path contains interior NUL"))?;
    let c_argv0 = std::ffi::CString::new(login_argv0)
        .map_err(|_| TermBaseError::invalid_input("shell argv0 contains interior NUL"))?;
    Ok(ShellLaunchSpec {
        c_shell,
        c_argv0,
        c_home,
        should_chdir_home,
    })
}

#[cfg(unix)]
impl LocalPtySession {
    /// Spawns a local interactive shell (defaults to `$SHELL` or `/bin/sh`) attached to a real PTY.
    pub fn spawn(shell: Option<&str>, cols: u16, rows: u16) -> Result<Self> {
        let launch = prepare_shell_launch(shell)?;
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
            // Child process: attach controlling terminal, start in $HOME when launched from `/`, and exec login shell.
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
                if launch.should_chdir_home
                    && let Some(ref home) = launch.c_home
                {
                    let _ = libc::chdir(home.as_ptr());
                }
                let env_term = c"TERM=xterm-256color";
                libc::putenv(env_term.as_ptr().cast_mut());
                let env_colorterm = c"COLORTERM=truecolor";
                libc::putenv(env_colorterm.as_ptr().cast_mut());
                let argv = [launch.c_argv0.as_ptr(), std::ptr::null()];
                libc::execv(launch.c_shell.as_ptr(), argv.as_ptr());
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
            exited: AtomicBool::new(false),
        })
    }

    /// Returns `true` once the child shell process has exited or the PTY reached EOF.
    pub fn is_closed(&self) -> bool {
        if self.exited.load(Ordering::Acquire) {
            return true;
        }
        let mut status: libc::c_int = 0;
        let rc = unsafe { libc::waitpid(self.child_pid, &raw mut status, libc::WNOHANG) };
        if rc > 0 {
            self.exited.store(true, Ordering::Release);
            return true;
        }
        if rc < 0 {
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() == Some(libc::ECHILD) {
                self.exited.store(true, Ordering::Release);
                return true;
            }
        }
        false
    }

    /// Reads available stdout/stderr bytes from the PTY without blocking.
    pub fn read_nonblocking(&self, buf: &mut [u8]) -> Result<usize> {
        let n = unsafe { libc::read(self.master_fd, buf.as_mut_ptr().cast(), buf.len()) };
        if n == 0 {
            self.exited.store(true, Ordering::Release);
            return Ok(0);
        }
        if n < 0 {
            let err = std::io::Error::last_os_error();
            if err.kind() == std::io::ErrorKind::WouldBlock {
                return Ok(0);
            }
            if err.raw_os_error() == Some(libc::EIO) {
                self.exited.store(true, Ordering::Release);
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

/// Live interactive local ConPTY shell session on Windows (Windows 10 1809+ / Windows 11).
#[cfg(windows)]
pub struct LocalPtySession {
    hpc: *mut core::ffi::c_void,
    pipe_in_write: *mut core::ffi::c_void,
    pipe_out_read: *mut core::ffi::c_void,
    process_handle: *mut core::ffi::c_void,
    thread_handle: *mut core::ffi::c_void,
    exited: AtomicBool,
}

#[cfg(windows)]
unsafe impl Send for LocalPtySession {}
#[cfg(windows)]
unsafe impl Sync for LocalPtySession {}

#[cfg(windows)]
mod win_conpty {
    use core::ffi::c_void;

    pub type Handle = *mut c_void;
    pub type Hpcon = *mut c_void;

    pub const PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE: usize = 0x0002_0016;
    pub const EXTENDED_STARTUPINFO_PRESENT: u32 = 0x0008_0000;
    pub const STARTF_USESTDHANDLES: u32 = 0x0000_0100;
    pub const WAIT_OBJECT_0: u32 = 0;
    pub const ERROR_BROKEN_PIPE: u32 = 109;

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct Coord {
        pub x: i16,
        pub y: i16,
    }

    #[repr(C)]
    pub struct SecurityAttributes {
        pub n_length: u32,
        pub lp_security_descriptor: *mut c_void,
        pub b_inherit_handle: i32,
    }

    #[repr(C)]
    pub struct StartupInfoW {
        pub cb: u32,
        pub lp_reserved: *mut u16,
        pub lp_desktop: *mut u16,
        pub lp_title: *mut u16,
        pub dw_x: u32,
        pub dw_y: u32,
        pub dw_x_size: u32,
        pub dw_y_size: u32,
        pub dw_x_count_chars: u32,
        pub dw_y_count_chars: u32,
        pub dw_fill_attribute: u32,
        pub dw_flags: u32,
        pub w_show_window: u16,
        pub cb_reserved2: u16,
        pub lp_reserved2: *mut u8,
        pub h_std_input: Handle,
        pub h_std_output: Handle,
        pub h_std_error: Handle,
    }

    #[repr(C)]
    pub struct StartupInfoExW {
        pub startup_info: StartupInfoW,
        pub lp_attribute_list: *mut c_void,
    }

    #[repr(C)]
    pub struct ProcessInformation {
        pub h_process: Handle,
        pub h_thread: Handle,
        pub dw_process_id: u32,
        pub dw_thread_id: u32,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        pub fn CreatePipe(
            h_read_pipe: *mut Handle,
            h_write_pipe: *mut Handle,
            lp_pipe_attributes: *const SecurityAttributes,
            n_size: u32,
        ) -> i32;
        pub fn CreatePseudoConsole(
            size: Coord,
            h_input: Handle,
            h_output: Handle,
            dw_flags: u32,
            ph_pc: *mut Hpcon,
        ) -> i32;
        pub fn ResizePseudoConsole(h_pc: Hpcon, size: Coord) -> i32;
        pub fn ClosePseudoConsole(h_pc: Hpcon);
        pub fn InitializeProcThreadAttributeList(
            lp_attribute_list: *mut c_void,
            dw_attribute_count: u32,
            dw_flags: u32,
            lp_size: *mut usize,
        ) -> i32;
        pub fn UpdateProcThreadAttribute(
            lp_attribute_list: *mut c_void,
            dw_flags: u32,
            attribute: usize,
            lp_value: *mut c_void,
            cb_size: usize,
            lp_previous_value: *mut c_void,
            lp_return_size: *mut usize,
        ) -> i32;
        pub fn DeleteProcThreadAttributeList(lp_attribute_list: *mut c_void);
        pub fn CreateProcessW(
            lp_application_name: *const u16,
            lp_command_line: *mut u16,
            lp_process_attributes: *const SecurityAttributes,
            lp_thread_attributes: *const SecurityAttributes,
            b_inherit_handles: i32,
            dw_creation_flags: u32,
            lp_environment: *mut c_void,
            lp_current_directory: *const u16,
            lp_startup_info: *const StartupInfoExW,
            lp_process_information: *mut ProcessInformation,
        ) -> i32;
        pub fn PeekNamedPipe(
            h_named_pipe: Handle,
            lp_buffer: *mut c_void,
            n_buffer_size: u32,
            lp_bytes_read: *mut u32,
            lp_total_bytes_avail: *mut u32,
            lp_bytes_left_this_message: *mut u32,
        ) -> i32;
        pub fn ReadFile(
            h_file: Handle,
            lp_buffer: *mut c_void,
            n_number_of_bytes_to_read: u32,
            lp_number_of_bytes_read: *mut u32,
            lp_overlapped: *mut c_void,
        ) -> i32;
        pub fn WriteFile(
            h_file: Handle,
            lp_buffer: *const c_void,
            n_number_of_bytes_to_write: u32,
            lp_number_of_bytes_written: *mut u32,
            lp_overlapped: *mut c_void,
        ) -> i32;
        pub fn WaitForSingleObject(h_handle: Handle, dw_milliseconds: u32) -> u32;
        pub fn TerminateProcess(h_process: Handle, u_exit_code: u32) -> i32;
        pub fn CloseHandle(h_object: Handle) -> i32;
        pub fn GetLastError() -> u32;
    }

    pub fn to_wide_null(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(core::iter::once(0)).collect()
    }
}

#[cfg(windows)]
impl LocalPtySession {
    /// Spawns a local interactive Windows shell (PowerShell / cmd.exe) attached to a real ConPTY.
    pub fn spawn(shell: Option<&str>, cols: u16, rows: u16) -> Result<Self> {
        use std::ptr;
        use win_conpty as w;

        let mut pipe_in_read: w::Handle = ptr::null_mut();
        let mut pipe_in_write: w::Handle = ptr::null_mut();
        let mut pipe_out_read: w::Handle = ptr::null_mut();
        let mut pipe_out_write: w::Handle = ptr::null_mut();

        if unsafe {
            w::CreatePipe(
                &raw mut pipe_in_read,
                &raw mut pipe_in_write,
                ptr::null(),
                0,
            )
        } == 0
        {
            return Err(TermBaseError::new(
                ErrorCode::TransportError,
                "ConPTY input CreatePipe failed",
            ));
        }
        if unsafe {
            w::CreatePipe(
                &raw mut pipe_out_read,
                &raw mut pipe_out_write,
                ptr::null(),
                0,
            )
        } == 0
        {
            unsafe {
                w::CloseHandle(pipe_in_read);
                w::CloseHandle(pipe_in_write);
            }
            return Err(TermBaseError::new(
                ErrorCode::TransportError,
                "ConPTY output CreatePipe failed",
            ));
        }

        let size = w::Coord {
            x: i16::try_from(cols.clamp(1, 1000)).unwrap_or(120),
            y: i16::try_from(rows.clamp(1, 400)).unwrap_or(36),
        };
        let mut hpc: w::Hpcon = ptr::null_mut();
        let hr =
            unsafe { w::CreatePseudoConsole(size, pipe_in_read, pipe_out_write, 0, &raw mut hpc) };
        unsafe {
            w::CloseHandle(pipe_in_read);
            w::CloseHandle(pipe_out_write);
        }
        if hr < 0 || hpc.is_null() {
            unsafe {
                w::CloseHandle(pipe_in_write);
                w::CloseHandle(pipe_out_read);
            }
            return Err(TermBaseError::new(
                ErrorCode::TransportError,
                format!("CreatePseudoConsole failed (HRESULT 0x{hr:08X})"),
            ));
        }

        let mut attr_size: usize = 0;
        unsafe {
            w::InitializeProcThreadAttributeList(ptr::null_mut(), 1, 0, &raw mut attr_size);
        }
        let mut attr_buf = vec![0u8; attr_size.max(64)];
        if unsafe {
            w::InitializeProcThreadAttributeList(
                attr_buf.as_mut_ptr().cast(),
                1,
                0,
                &raw mut attr_size,
            )
        } == 0
        {
            unsafe {
                w::ClosePseudoConsole(hpc);
                w::CloseHandle(pipe_in_write);
                w::CloseHandle(pipe_out_read);
            }
            return Err(TermBaseError::new(
                ErrorCode::TransportError,
                "InitializeProcThreadAttributeList failed",
            ));
        }

        if unsafe {
            w::UpdateProcThreadAttribute(
                attr_buf.as_mut_ptr().cast(),
                0,
                w::PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE,
                hpc,
                core::mem::size_of::<w::Hpcon>(),
                ptr::null_mut(),
                ptr::null_mut(),
            )
        } == 0
        {
            unsafe {
                w::DeleteProcThreadAttributeList(attr_buf.as_mut_ptr().cast());
                w::ClosePseudoConsole(hpc);
                w::CloseHandle(pipe_in_write);
                w::CloseHandle(pipe_out_read);
            }
            return Err(TermBaseError::new(
                ErrorCode::TransportError,
                "UpdateProcThreadAttribute(PSEUDOCONSOLE) failed",
            ));
        }

        let startup = w::StartupInfoExW {
            startup_info: w::StartupInfoW {
                cb: u32::try_from(core::mem::size_of::<w::StartupInfoExW>()).unwrap_or(112),
                lp_reserved: ptr::null_mut(),
                lp_desktop: ptr::null_mut(),
                lp_title: ptr::null_mut(),
                dw_x: 0,
                dw_y: 0,
                dw_x_size: 0,
                dw_y_size: 0,
                dw_x_count_chars: 0,
                dw_y_count_chars: 0,
                dw_fill_attribute: 0,
                // Prevent inheriting parent's redirected stdout/stderr pipes (e.g. under cargo test / CI)
                // so the child shell attaches its stdio exclusively to the PseudoConsole (CONIN$/CONOUT$).
                dw_flags: w::STARTF_USESTDHANDLES,
                w_show_window: 0,
                cb_reserved2: 0,
                lp_reserved2: ptr::null_mut(),
                h_std_input: ptr::null_mut(),
                h_std_output: ptr::null_mut(),
                h_std_error: ptr::null_mut(),
            },
            lp_attribute_list: attr_buf.as_mut_ptr().cast(),
        };

        let cwd_wide = std::env::var("USERPROFILE")
            .ok()
            .filter(|p| !p.trim().is_empty())
            .map(|p| w::to_wide_null(&p));
        let cwd_ptr = cwd_wide.as_ref().map_or(ptr::null(), Vec::as_ptr);

        let candidates: Vec<String> = match shell {
            Some(custom) if !custom.trim().is_empty() => vec![custom.to_owned()],
            _ => vec!["powershell.exe -NoLogo".to_owned(), "cmd.exe".to_owned()],
        };

        let mut proc_info = w::ProcessInformation {
            h_process: ptr::null_mut(),
            h_thread: ptr::null_mut(),
            dw_process_id: 0,
            dw_thread_id: 0,
        };
        let mut spawned = false;
        for cmd in candidates {
            let mut cmd_wide = w::to_wide_null(&cmd);
            let ok = unsafe {
                w::CreateProcessW(
                    ptr::null(),
                    cmd_wide.as_mut_ptr(),
                    ptr::null(),
                    ptr::null(),
                    0,
                    w::EXTENDED_STARTUPINFO_PRESENT,
                    ptr::null_mut(),
                    cwd_ptr,
                    &raw const startup,
                    &raw mut proc_info,
                )
            };
            if ok != 0 {
                spawned = true;
                break;
            }
        }

        unsafe {
            w::DeleteProcThreadAttributeList(attr_buf.as_mut_ptr().cast());
        }

        if !spawned {
            let err = unsafe { w::GetLastError() };
            unsafe {
                w::ClosePseudoConsole(hpc);
                w::CloseHandle(pipe_in_write);
                w::CloseHandle(pipe_out_read);
            }
            return Err(TermBaseError::new(
                ErrorCode::TransportError,
                format!("CreateProcessW for ConPTY shell failed (Win32 error {err})"),
            ));
        }

        Ok(Self {
            hpc,
            pipe_in_write,
            pipe_out_read,
            process_handle: proc_info.h_process,
            thread_handle: proc_info.h_thread,
            exited: AtomicBool::new(false),
        })
    }

    /// Returns `true` once the child shell process has exited or the ConPTY pipe closed.
    pub fn is_closed(&self) -> bool {
        if self.exited.load(Ordering::Acquire) {
            return true;
        }
        let state = unsafe { win_conpty::WaitForSingleObject(self.process_handle, 0) };
        if state == win_conpty::WAIT_OBJECT_0 {
            self.exited.store(true, Ordering::Release);
            return true;
        }
        false
    }

    /// Reads available output bytes from ConPTY without blocking.
    pub fn read_nonblocking(&self, buf: &mut [u8]) -> Result<usize> {
        use std::ptr;
        if buf.is_empty() {
            return Ok(0);
        }
        let mut avail: u32 = 0;
        let peek_ok = unsafe {
            win_conpty::PeekNamedPipe(
                self.pipe_out_read,
                ptr::null_mut(),
                0,
                ptr::null_mut(),
                &raw mut avail,
                ptr::null_mut(),
            )
        };
        if peek_ok == 0 {
            let err = unsafe { win_conpty::GetLastError() };
            if err == win_conpty::ERROR_BROKEN_PIPE {
                self.exited.store(true, Ordering::Release);
                return Ok(0);
            }
            return Err(TermBaseError::new(
                ErrorCode::TransportError,
                format!("ConPTY PeekNamedPipe failed (Win32 error {err})"),
            ));
        }
        if avail == 0 {
            return Ok(0);
        }
        let to_read = u32::try_from(buf.len()).unwrap_or(u32::MAX).min(avail);
        let mut bytes_read: u32 = 0;
        let read_ok = unsafe {
            win_conpty::ReadFile(
                self.pipe_out_read,
                buf.as_mut_ptr().cast(),
                to_read,
                &raw mut bytes_read,
                ptr::null_mut(),
            )
        };
        if read_ok == 0 {
            let err = unsafe { win_conpty::GetLastError() };
            if err == win_conpty::ERROR_BROKEN_PIPE {
                self.exited.store(true, Ordering::Release);
                return Ok(0);
            }
            return Err(TermBaseError::new(
                ErrorCode::TransportError,
                format!("ConPTY ReadFile failed (Win32 error {err})"),
            ));
        }
        Ok(usize::try_from(bytes_read).unwrap_or(0))
    }

    /// Writes keyboard input bytes to ConPTY.
    pub fn write_all(&self, data: &[u8]) -> Result<()> {
        let mut offset = 0;
        while offset < data.len() {
            let slice = &data[offset..];
            let chunk_len = u32::try_from(slice.len()).unwrap_or(u32::MAX);
            let mut written: u32 = 0;
            let ok = unsafe {
                win_conpty::WriteFile(
                    self.pipe_in_write,
                    slice.as_ptr().cast(),
                    chunk_len,
                    &raw mut written,
                    std::ptr::null_mut(),
                )
            };
            if ok == 0 {
                let err = unsafe { win_conpty::GetLastError() };
                return Err(TermBaseError::new(
                    ErrorCode::TransportError,
                    format!("ConPTY WriteFile failed (Win32 error {err})"),
                ));
            }
            if written == 0 {
                break;
            }
            offset += usize::try_from(written).unwrap_or(0);
        }
        Ok(())
    }

    /// Resizes the ConPTY console grid.
    pub fn resize(&self, cols: u16, rows: u16) -> Result<()> {
        let size = win_conpty::Coord {
            x: i16::try_from(cols.clamp(1, 1000)).unwrap_or(120),
            y: i16::try_from(rows.clamp(1, 400)).unwrap_or(36),
        };
        let hr = unsafe { win_conpty::ResizePseudoConsole(self.hpc, size) };
        if hr < 0 {
            return Err(TermBaseError::new(
                ErrorCode::TransportError,
                format!("ResizePseudoConsole failed (HRESULT 0x{hr:08X})"),
            ));
        }
        Ok(())
    }
}

#[cfg(windows)]
impl Drop for LocalPtySession {
    fn drop(&mut self) {
        unsafe {
            win_conpty::ClosePseudoConsole(self.hpc);
            if !self.is_closed() {
                let _ = win_conpty::TerminateProcess(self.process_handle, 0);
            }
            win_conpty::CloseHandle(self.pipe_in_write);
            win_conpty::CloseHandle(self.pipe_out_read);
            win_conpty::CloseHandle(self.thread_handle);
            win_conpty::CloseHandle(self.process_handle);
        }
    }
}

#[cfg(all(test, windows))]
mod win_tests {
    use super::*;

    #[test]
    fn spawns_real_windows_conpty_and_echoes_output() {
        let pty = LocalPtySession::spawn(Some("cmd.exe"), 80, 24).unwrap();
        pty.write_all(b"echo TERMBASE_CONPTY_OK\r\nexit\r\n")
            .unwrap();
        let mut collected = Vec::new();
        let mut buf = [0u8; 1024];
        for _ in 0..120 {
            if let Ok(n) = pty.read_nonblocking(&mut buf)
                && n > 0
            {
                collected.extend_from_slice(&buf[..n]);
                if String::from_utf8_lossy(&collected).contains("TERMBASE_CONPTY_OK") {
                    break;
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(
            String::from_utf8_lossy(&collected).contains("TERMBASE_CONPTY_OK"),
            "expected TERMBASE_CONPTY_OK in ConPTY output, got: {}",
            String::from_utf8_lossy(&collected)
        );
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

    #[test]
    fn exiting_shell_marks_session_closed() {
        let pty = LocalPtySession::spawn(Some("/bin/sh"), 80, 24).unwrap();
        assert!(!pty.is_closed());
        pty.write_all(b"exit\n").unwrap();
        let mut buf = [0u8; 256];
        for _ in 0..120 {
            let _ = pty.read_nonblocking(&mut buf);
            if pty.is_closed() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        assert!(
            pty.is_closed(),
            "expected PTY session to report closed after `exit`"
        );
    }
}
