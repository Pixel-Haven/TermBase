//! Native Linux runtime engines: live interactive SSHv2 PTY sessions, live `-L`/`-D`
//! Port Forwarding tunnels, Dual-Pane SFTP file transfers, RFC 8252 loopback OAuth2 PKCE,
//! pre/post hook lifecycle ledger, TCP reachability probe, and rich Safe Mode evaluation.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tb_account::PkceRequest;
use tb_cloud_api::CloudApiClient;
use tb_core::{EnvironmentTier, ErrorCode, Result, SafeModeLevel, TermBaseError};
use tb_safemode::{SafeModeChallenge, SafeModeGuard, SafeModeVerdict};
use tb_sftp::{RemoteEntry, SftpClient};
use tb_ssh::{ChannelMsg, KnownHostsStore, SshAuth, SshClient, SshConnectParams};
use tb_tunnel::{TunnelTelemetry, run_dynamic_socks5, run_local_forward};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use zeroize::Zeroizing;

#[allow(dead_code)]
enum SshCmd {
    Write(Vec<u8>),
    Resize(u32, u32),
    Close,
}

/// Live interactive SSHv2 PTY session pumped on the shared Tokio runtime.
#[allow(dead_code)]
pub struct LiveSshHandle {
    tx: tokio::sync::mpsc::UnboundedSender<SshCmd>,
    rx_buf: Arc<Mutex<VecDeque<u8>>>,
    closed: Arc<AtomicBool>,
    fingerprint: Arc<Mutex<Option<String>>>,
    last_error: Arc<Mutex<Option<String>>>,
}

#[allow(dead_code)]
impl LiveSshHandle {
    #[allow(clippy::too_many_arguments)]
    pub fn open(
        rt: &tokio::runtime::Runtime,
        host: String,
        port: u16,
        user: String,
        password: Option<String>,
        key_pem: Option<String>,
        cols: u16,
        rows: u16,
        kh_path: PathBuf,
    ) -> Self {
        let auth = build_ssh_auth(password, key_pem);
        let (tx, mut cmd_rx) = tokio::sync::mpsc::unbounded_channel::<SshCmd>();
        let rx_buf = Arc::new(Mutex::new(VecDeque::<u8>::with_capacity(16_384)));
        let closed = Arc::new(AtomicBool::new(false));
        let fingerprint = Arc::new(Mutex::new(None));
        let last_error = Arc::new(Mutex::new(None));

        let rx_bg = Arc::clone(&rx_buf);
        let closed_bg = Arc::clone(&closed);
        let fp_bg = Arc::clone(&fingerprint);
        let err_bg = Arc::clone(&last_error);
        let c_cols = u32::from(cols.max(1));
        let c_rows = u32::from(rows.max(1));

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
            let mut channel = match ssh.open_pty_shell("xterm-256color", c_cols, c_rows).await {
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
                            Some(SshCmd::Write(bytes)) => {
                                if channel.data(&bytes[..]).await.is_err() {
                                    break;
                                }
                            }
                            Some(SshCmd::Resize(nc, nr)) => {
                                let _ = channel.window_change(nc.max(1), nr.max(1), 0, 0).await;
                            }
                            Some(SshCmd::Close) | None => {
                                let _ = channel.eof().await;
                                break;
                            }
                        }
                    }
                    msg = channel.wait() => {
                        match msg {
                            Some(ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. }) => {
                                if let Ok(mut buf) = rx_bg.lock() {
                                    buf.extend(data.iter().copied());
                                }
                            }
                            Some(ChannelMsg::Eof | ChannelMsg::Close) | None => break,
                            _ => {}
                        }
                    }
                }
            }
            let _ = ssh.disconnect().await;
            closed_bg.store(true, Ordering::Release);
        });

        Self {
            tx,
            rx_buf,
            closed,
            fingerprint,
            last_error,
        }
    }

    pub fn read_nonblocking(&self, out: &mut [u8]) -> usize {
        let Ok(mut buf) = self.rx_buf.lock() else {
            return 0;
        };
        let n = buf.len().min(out.len());
        for slot in out.iter_mut().take(n) {
            if let Some(b) = buf.pop_front() {
                *slot = b;
            }
        }
        n
    }

    pub fn write(&self, data: &[u8]) {
        let _ = self.tx.send(SshCmd::Write(data.to_vec()));
    }

    pub fn resize(&self, cols: u16, rows: u16) {
        let _ = self.tx.send(SshCmd::Resize(
            u32::from(cols.max(1)),
            u32::from(rows.max(1)),
        ));
    }

    pub fn status(&self) -> (bool, Option<String>, Option<String>) {
        let closed = self.closed.load(Ordering::Acquire);
        let fp = self.fingerprint.lock().ok().and_then(|g| g.clone());
        let err = self.last_error.lock().ok().and_then(|g| g.clone());
        (closed, fp, err)
    }

    pub fn close(&self) {
        let _ = self.tx.send(SshCmd::Close);
    }
}

impl Drop for LiveSshHandle {
    fn drop(&mut self) {
        let _ = self.tx.send(SshCmd::Close);
    }
}

/// Live background `-L` local forward or `-D` SOCKS5 tunnel handle.
#[allow(dead_code)]
pub struct LiveTunnelHandle {
    shutdown: tokio::sync::watch::Sender<bool>,
    telemetry: Arc<TunnelTelemetry>,
    last_error: Arc<Mutex<Option<String>>>,
}

#[allow(dead_code)]
impl LiveTunnelHandle {
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        rt: &tokio::runtime::Runtime,
        host: String,
        port: u16,
        user: String,
        password: Option<String>,
        key_pem: Option<String>,
        bind_addr: String,
        target_host: Option<String>,
        target_port: u16,
        kh_path: PathBuf,
    ) -> Self {
        let auth = build_ssh_auth(password, key_pem);
        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        let telemetry = Arc::new(TunnelTelemetry::default());
        let last_error = Arc::new(Mutex::new(None));
        let tel_bg = Arc::clone(&telemetry);
        let err_bg = Arc::clone(&last_error);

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
            let res = if let Some(th) = target_host.filter(|s| !s.trim().is_empty()) {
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

        Self {
            shutdown: shutdown_tx,
            telemetry,
            last_error,
        }
    }

    pub fn stats(&self) -> (u64, u64, u64, Option<String>) {
        let snap = self.telemetry.snapshot();
        let err = self.last_error.lock().ok().and_then(|g| g.clone());
        (
            snap.bytes_rx,
            snap.bytes_tx,
            u64::try_from(snap.active_connections).unwrap_or(0),
            err,
        )
    }

    pub fn stop(&self) {
        let _ = self.shutdown.send(true);
    }
}

impl Drop for LiveTunnelHandle {
    fn drop(&mut self) {
        let _ = self.shutdown.send(true);
    }
}

/// Builds an `SshAuth` credential from optional password and private key PEM.
#[allow(dead_code)]
pub fn build_ssh_auth(password: Option<String>, key_pem: Option<String>) -> SshAuth {
    if let Some(pem) = key_pem.filter(|s| !s.trim().is_empty()) {
        SshAuth::PrivateKey {
            pem: Zeroizing::new(pem),
            passphrase: None,
        }
    } else if let Some(pw) = password.filter(|s| !s.is_empty()) {
        SshAuth::Password(Zeroizing::new(pw))
    } else {
        SshAuth::None
    }
}

/// Full SFTP operations backed by persisted `known_hosts.json`.
#[allow(dead_code)]
pub async fn sftp_list_persisted(
    params: SshConnectParams,
    remote_path: &str,
    kh_path: &Path,
) -> Result<Vec<RemoteEntry>> {
    let store = Arc::new(tokio::sync::Mutex::new(
        KnownHostsStore::load(kh_path).unwrap_or_default(),
    ));
    let ssh = SshClient::connect(params, Arc::clone(&store)).await?;
    if let Ok(g) = store.try_lock() {
        let _ = g.save(kh_path);
    }
    let sftp = SftpClient::open(&ssh).await?;
    let entries = sftp.list_dir(remote_path).await?;
    let _ = sftp.close().await;
    let _ = ssh.disconnect().await;
    Ok(entries)
}

#[allow(dead_code)]
pub async fn sftp_mkdir_persisted(
    params: SshConnectParams,
    remote_path: &str,
    kh_path: &Path,
) -> Result<()> {
    let store = Arc::new(tokio::sync::Mutex::new(
        KnownHostsStore::load(kh_path).unwrap_or_default(),
    ));
    let ssh = SshClient::connect(params, Arc::clone(&store)).await?;
    let sftp = SftpClient::open(&ssh).await?;
    sftp.mkdir(remote_path).await?;
    let _ = sftp.close().await;
    let _ = ssh.disconnect().await;
    Ok(())
}

#[allow(dead_code)]
pub async fn sftp_remove_persisted(
    params: SshConnectParams,
    remote_path: &str,
    kh_path: &Path,
) -> Result<()> {
    let store = Arc::new(tokio::sync::Mutex::new(
        KnownHostsStore::load(kh_path).unwrap_or_default(),
    ));
    let ssh = SshClient::connect(params, Arc::clone(&store)).await?;
    let sftp = SftpClient::open(&ssh).await?;
    sftp.remove_file(remote_path).await?;
    let _ = sftp.close().await;
    let _ = ssh.disconnect().await;
    Ok(())
}

#[allow(dead_code)]
pub async fn sftp_upload_file_persisted(
    params: SshConnectParams,
    local_path: &Path,
    remote_path: &str,
    kh_path: &Path,
) -> Result<usize> {
    let data = std::fs::read(local_path).map_err(|e| {
        TermBaseError::new(
            ErrorCode::StorageError,
            format!("read local file failed: {e}"),
        )
    })?;
    let len = data.len();
    let store = Arc::new(tokio::sync::Mutex::new(
        KnownHostsStore::load(kh_path).unwrap_or_default(),
    ));
    let ssh = SshClient::connect(params, Arc::clone(&store)).await?;
    let sftp = SftpClient::open(&ssh).await?;
    sftp.upload_bytes(remote_path, &data).await?;
    let _ = sftp.close().await;
    let _ = ssh.disconnect().await;
    Ok(len)
}

#[allow(dead_code)]
pub async fn sftp_download_file_persisted(
    params: SshConnectParams,
    remote_path: &str,
    local_path: &Path,
    kh_path: &Path,
) -> Result<usize> {
    let store = Arc::new(tokio::sync::Mutex::new(
        KnownHostsStore::load(kh_path).unwrap_or_default(),
    ));
    let ssh = SshClient::connect(params, Arc::clone(&store)).await?;
    let sftp = SftpClient::open(&ssh).await?;
    let bytes = sftp.download_bytes(remote_path).await?;
    let _ = sftp.close().await;
    let _ = ssh.disconnect().await;
    std::fs::write(local_path, &bytes).map_err(|e| {
        TermBaseError::new(
            ErrorCode::StorageError,
            format!("write local file failed: {e}"),
        )
    })?;
    Ok(bytes.len())
}

/// Evaluates a command via `tb-safemode` returning the full challenge details when blocked.
#[allow(dead_code)]
pub fn evaluate_safemode_detailed(
    cmd: &str,
    env: EnvironmentTier,
    level: SafeModeLevel,
) -> Option<SafeModeChallenge> {
    let Ok(guard) = SafeModeGuard::builtin() else {
        return None;
    };
    match guard.evaluate(cmd, env, level, true) {
        SafeModeVerdict::Allow { .. } => None,
        SafeModeVerdict::Challenge(ch) => Some(ch),
    }
}

/// Performs a live TCP reachability latency probe (5s timeout) matching macOS `Test Connection`.
#[allow(dead_code)]
pub async fn test_tcp_connection(host: &str, port: u16) -> Result<u128> {
    let start = Instant::now();
    let target = format!("{host}:{port}");
    let fut = TcpStream::connect(&target);
    let _stream = tokio::time::timeout(Duration::from_secs(5), fut)
        .await
        .map_err(|_| TermBaseError::new(ErrorCode::TransportError, "TCP probe timed out (5s)"))?
        .map_err(|e| TermBaseError::new(ErrorCode::TransportError, e.to_string()))?;
    Ok(start.elapsed().as_millis())
}

/// OAuth2 access + rotating refresh token pair returned by PKCE sign-in.
#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct OAuthTokenPair {
    pub access_token: String,
    pub refresh_token: Option<String>,
}

/// RFC 8252 loopback OAuth2 PKCE flow: starts an ephemeral `127.0.0.1` callback listener,
/// launches the user's browser via `xdg-open`, awaits the authorization code callback,
/// verifies `state`, and exchanges the code with `code_verifier` for verified OAuth tokens.
#[allow(dead_code)]
pub async fn pkce_sign_in_loopback(origin: &str, provider: Option<&str>) -> Result<OAuthTokenPair> {
    let listener = TcpListener::bind("127.0.0.1:0").await.map_err(|e| {
        TermBaseError::new(
            ErrorCode::TransportError,
            format!("bind loopback OAuth listener failed: {e}"),
        )
    })?;
    let port = listener
        .local_addr()
        .map_err(|e| TermBaseError::new(ErrorCode::TransportError, e.to_string()))?
        .port();
    let redirect_uri = format!("http://127.0.0.1:{port}/oauth/callback");
    let req = PkceRequest::generate(origin, "termbase-linux", &redirect_uri, provider)?;

    let _ = std::process::Command::new("xdg-open")
        .arg(&req.authorize_url)
        .spawn();

    let (mut stream, _) = tokio::time::timeout(Duration::from_secs(180), listener.accept())
        .await
        .map_err(|_| {
            TermBaseError::new(
                ErrorCode::TransportError,
                "Sign-in timed out waiting for browser callback",
            )
        })?
        .map_err(|e| TermBaseError::new(ErrorCode::TransportError, e.to_string()))?;

    let mut buf = vec![0u8; 4096];
    let n = stream.read(&mut buf).await.unwrap_or(0);
    let raw_req = String::from_utf8_lossy(&buf[..n]);
    let first_line = raw_req.lines().next().unwrap_or("");
    let path_and_query = first_line.split_whitespace().nth(1).unwrap_or("");
    let query_str = path_and_query.split_once('?').map_or("", |(_, q)| q);
    let mut code: Option<String> = None;
    let mut state: Option<String> = None;
    let mut err_param: Option<String> = None;
    for pair in query_str.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            let decoded = url_decode_basic(v);
            match k {
                "code" => code = Some(decoded),
                "state" => state = Some(decoded),
                "error" => err_param = Some(decoded),
                _ => {}
            }
        }
    }

    let ok_callback = err_param.is_none() && code.is_some();
    let html = if ok_callback {
        "<!doctype html><html><body style='background:#191919;color:#e5e5e5;font-family:system-ui,sans-serif;display:flex;align-items:center;justify-content:center;height:100vh;margin:0'><div style='text-align:center'><h2 style='color:#22c55e'>Signed in to TermBase</h2><p>You can close this tab and return to TermBase.</p></div></body></html>"
    } else {
        "<!doctype html><html><body style='background:#191919;color:#e5e5e5;font-family:system-ui,sans-serif;display:flex;align-items:center;justify-content:center;height:100vh;margin:0'><div style='text-align:center'><h2 style='color:#e5484d'>Sign-in cancelled</h2><p>Return to TermBase to try again.</p></div></body></html>"
    };
    let resp = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        html.len(),
        html
    );
    let _ = stream.write_all(resp.as_bytes()).await;
    let _ = stream.shutdown().await;

    if let Some(err) = err_param {
        return Err(TermBaseError::new(
            ErrorCode::TransportError,
            format!("OAuth error: {err}"),
        ));
    }
    let Some(auth_code) = code else {
        return Err(TermBaseError::new(
            ErrorCode::TransportError,
            "OAuth callback did not contain an authorization code",
        ));
    };
    if state.as_deref() != Some(req.state.as_str()) {
        return Err(TermBaseError::new(
            ErrorCode::TransportError,
            "OAuth state mismatch",
        ));
    }

    let client = CloudApiClient::new(origin)?;
    let tok = client
        .exchange_oauth_code(
            "termbase-linux",
            &auth_code,
            &redirect_uri,
            &req.code_verifier,
        )
        .await?;
    Ok(OAuthTokenPair {
        access_token: tok.access_token,
        refresh_token: tok.refresh_token,
    })
}

fn url_decode_basic(s: &str) -> String {
    let mut out = Vec::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
        } else if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3])
            && let Ok(v) = u8::from_str_radix(hex, 16)
        {
            out.push(v);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Lifecycle ledger ensuring pre-connect and post-disconnect scripts execute cleanly.
#[allow(dead_code)]
#[derive(Default)]
pub struct HookLedger {
    teardown: HashMap<String, String>,
}

#[allow(dead_code)]
impl HookLedger {
    pub fn arm_and_run_pre(&mut self, session_id: &str, pre: Option<&str>, post: Option<&str>) {
        if let Some(p) = post.map(str::trim).filter(|s| !s.is_empty()) {
            self.teardown.insert(session_id.to_owned(), p.to_owned());
        }
        if let Some(cmd) = pre.map(str::trim).filter(|s| !s.is_empty()) {
            let cmd_owned = cmd.to_owned();
            std::thread::spawn(move || {
                let _ = std::process::Command::new("/bin/sh")
                    .arg("-c")
                    .arg(&cmd_owned)
                    .status();
            });
        }
    }

    pub fn teardown_session(&mut self, session_id: &str) {
        if let Some(cmd) = self.teardown.remove(session_id) {
            std::thread::spawn(move || {
                let _ = std::process::Command::new("/bin/sh")
                    .arg("-c")
                    .arg(&cmd)
                    .status();
            });
        }
    }

    pub fn teardown_all(&mut self) {
        let scripts: Vec<String> = self.teardown.drain().map(|(_, v)| v).collect();
        for cmd in scripts {
            let _ = std::process::Command::new("/bin/sh")
                .arg("-c")
                .arg(&cmd)
                .status();
        }
    }
}
