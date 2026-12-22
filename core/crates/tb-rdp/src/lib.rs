//! Pure-Rust RDP (Remote Desktop Protocol) client built on `ironrdp` + `rustls` (`aws-lc-rs`).
//!
//! Provides:
//! - X.224 / MCS negotiation, TLS (`aws-lc-rs`), and CredSSP/NLA authentication
//! - Atomic `0600` TOFU SHA-256 server certificate fingerprint store (`RdpKnownHostsStore`)
//! - Contiguous RGBA32 framebuffer (`RdpFramebuffer`) with dirty generation counter
//! - Keyboard (scancode + Unicode), mouse, scroll wheel, dynamic resize, and text clipboard support

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

mod credssp_ntlm;

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Write;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use aws_lc_rs::digest::{SHA256, digest};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD_NO_PAD;
use ironrdp::cliprdr::backend::{ClipboardMessage, CliprdrBackend};
use ironrdp::cliprdr::pdu::{
    ClipboardFormat, ClipboardFormatId, ClipboardGeneralCapabilityFlags, FileContentsRequest,
    FileContentsResponse, FormatDataRequest, FormatDataResponse, LockDataId,
    OwnedFormatDataResponse,
};
use ironrdp::cliprdr::{Client as CliprdrClientRole, Cliprdr};
use ironrdp::connector::connection_activation::ConnectionActivationState;
use ironrdp::connector::{
    ClientConnector, ClientConnectorState, Config as ConnectorConfig, ConnectionResult,
    Credentials, DesktopSize, Sequence as _,
};
use ironrdp::core::WriteBuf;
use ironrdp::displaycontrol::client::DisplayControlClient;
use ironrdp::displaycontrol::pdu::MonitorLayoutEntry;
use ironrdp::dvc::DrdynvcClient;
use ironrdp::graphics::image_processing::PixelFormat;
use ironrdp::input::{
    Database as InputDatabase, MouseButton as IronMouseButton, MousePosition, Operation, Scancode,
    WheelRotations,
};
use ironrdp::pdu::gcc::{ConnectionType, KeyboardType, RdpVersion};
use ironrdp::pdu::nego::SecurityProtocol;
use ironrdp::pdu::rdp::capability_sets::{MajorPlatformType, RailSupportLevel};
use ironrdp::pdu::rdp::client_info::{CompressionType, PerformanceFlags, TimezoneInfo};
use ironrdp::pdu::rdp::multitransport::MultitransportResponsePdu;
use ironrdp::session::image::DecodedImage;
use ironrdp::session::{
    ActiveStage, ActiveStageBuilder, ActiveStageOutput, GracefulDisconnectReason,
};
use ironrdp_async::{FramedWrite as _, connect_begin, mark_as_upgraded, single_sequence_step};
use ironrdp_tls::{
    CertificateValidation, TlsStream, upgrade_with_certificate_validation_callback_for_endpoint,
};
use ironrdp_tokio::{TokioFramed, split_tokio_framed, unsplit_tokio_framed};
use serde::{Deserialize, Serialize};
use tb_core::{ErrorCode, Protocol, RdpConfig, Result, TermBaseError};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use zeroize::Zeroizing;

/// Canonical protocol identifier exposed by this crate.
pub const PROTOCOL: Protocol = Protocol::Rdp;

/// Default TCP port for RDP.
pub const DEFAULT_RDP_PORT: u16 = 3389;

/// Minimum supported desktop dimensions.
pub const MIN_DESKTOP_WIDTH: u16 = 320;
/// Minimum supported desktop height.
pub const MIN_DESKTOP_HEIGHT: u16 = 200;
/// Maximum supported desktop width.
pub const MAX_DESKTOP_WIDTH: u16 = 7680;
/// Maximum supported desktop height.
pub const MAX_DESKTOP_HEIGHT: u16 = 4320;

/// Verification outcome for a server's TLS leaf certificate SHA-256 fingerprint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RdpCertCheck {
    /// Previously unseen host:port — fingerprint accepted and pinned under TOFU.
    AcceptedNew {
        /// SHA-256 fingerprint formatted as `SHA256:<base64>`.
        fingerprint: String,
    },
    /// Fingerprint matches the pinned entry.
    Matched {
        /// SHA-256 fingerprint formatted as `SHA256:<base64>`.
        fingerprint: String,
    },
    /// Fingerprint differs from the pinned entry — connection MUST abort.
    Mismatch {
        /// Previously pinned fingerprint.
        expected: String,
        /// Fingerprint presented by the remote peer.
        actual: String,
    },
}

/// Atomic `0600` JSON store pinning RDP TLS server leaf certificate SHA-256 fingerprints.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RdpKnownHostsStore {
    entries: BTreeMap<String, String>,
}

impl RdpKnownHostsStore {
    /// Loads a pinned certificate store from `path` (returns empty store if missing).
    pub fn load(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = fs::read_to_string(path).map_err(|e| {
            TermBaseError::new(
                ErrorCode::StorageError,
                format!("failed to read rdp known_hosts: {e}"),
            )
        })?;
        let entries: BTreeMap<String, String> = serde_json::from_str(&raw).map_err(|e| {
            TermBaseError::new(
                ErrorCode::StorageError,
                format!("failed to parse rdp known_hosts: {e}"),
            )
        })?;
        Ok(Self { entries })
    }

    /// Saves the pinned certificate store atomically with mode `0600` on Unix.
    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| {
                TermBaseError::new(
                    ErrorCode::StorageError,
                    format!("failed to create rdp known_hosts dir: {e}"),
                )
            })?;
        }
        let bytes = serde_json::to_vec_pretty(&self.entries).map_err(|e| {
            TermBaseError::new(
                ErrorCode::StorageError,
                format!("failed to serialize rdp known_hosts: {e}"),
            )
        })?;
        let tmp = path.with_extension("json.tmp");
        let mut f = File::create(&tmp).map_err(|e| {
            TermBaseError::new(
                ErrorCode::StorageError,
                format!("failed to write temp rdp known_hosts: {e}"),
            )
        })?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            f.set_permissions(fs::Permissions::from_mode(0o600))
                .map_err(|e| {
                    TermBaseError::new(
                        ErrorCode::StorageError,
                        format!("failed to chmod rdp known_hosts: {e}"),
                    )
                })?;
        }
        f.write_all(&bytes).map_err(|e| {
            TermBaseError::new(
                ErrorCode::StorageError,
                format!("failed to flush rdp known_hosts: {e}"),
            )
        })?;
        f.sync_all().map_err(|e| {
            TermBaseError::new(
                ErrorCode::StorageError,
                format!("failed to fsync rdp known_hosts: {e}"),
            )
        })?;
        drop(f);
        fs::rename(&tmp, path).map_err(|e| {
            TermBaseError::new(
                ErrorCode::StorageError,
                format!("failed to rename rdp known_hosts: {e}"),
            )
        })
    }

    /// Computes canonical `SHA256:<base64>` fingerprint for DER-encoded leaf certificate bytes.
    pub fn fingerprint_der(cert_der: &[u8]) -> String {
        let sum = digest(&SHA256, cert_der);
        format!("SHA256:{}", STANDARD_NO_PAD.encode(sum.as_ref()))
    }

    /// Verifies `cert_der` against `host:port`, optionally pinning it when unseen.
    pub fn verify_or_pin(
        &mut self,
        host: &str,
        port: u16,
        cert_der: &[u8],
        accept_new: bool,
    ) -> RdpCertCheck {
        let key = format!("{host}:{port}");
        let actual = Self::fingerprint_der(cert_der);
        match self.entries.get(&key) {
            Some(expected) if expected == &actual => RdpCertCheck::Matched {
                fingerprint: actual,
            },
            Some(expected) => RdpCertCheck::Mismatch {
                expected: expected.clone(),
                actual,
            },
            None if accept_new => {
                self.entries.insert(key, actual.clone());
                RdpCertCheck::AcceptedNew {
                    fingerprint: actual,
                }
            }
            None => RdpCertCheck::Mismatch {
                expected: "<unpinned>".to_owned(),
                actual,
            },
        }
    }
}

/// Mouse button identifiers forwarded to RDP Fast-Path input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RdpMouseButton {
    /// Primary (left) button.
    Left,
    /// Middle wheel button.
    Middle,
    /// Secondary (right) button.
    Right,
    /// Auxiliary X1 (back) button.
    X1,
    /// Auxiliary X2 (forward) button.
    X2,
}

impl RdpMouseButton {
    const fn to_ironrdp(self) -> IronMouseButton {
        match self {
            Self::Left => IronMouseButton::Left,
            Self::Middle => IronMouseButton::Middle,
            Self::Right => IronMouseButton::Right,
            Self::X1 => IronMouseButton::X1,
            Self::X2 => IronMouseButton::X2,
        }
    }
}

/// Client-to-server input, resize, clipboard, and lifecycle commands.
#[derive(Debug, Clone)]
pub enum RdpInputEvent {
    /// XT Set 1 keyboard scancode press or release.
    KeyScancode {
        /// Scancode byte (low 8 bits; `extended` adds `0xE0`).
        scancode: u8,
        /// True for `0xE0`-prefixed extended keys (arrows, Home/End, right Ctrl/Alt).
        extended: bool,
        /// True on key down, false on key up.
        pressed: bool,
    },
    /// UTF-16 code unit Unicode key press or release (fallback for non-US layouts).
    KeyUnicode {
        /// UTF-16 code unit.
        code_unit: u16,
        /// True on key down, false on key up.
        pressed: bool,
    },
    /// Pointer motion in desktop pixel coordinates.
    MouseMove {
        /// Horizontal pixel position.
        x: u16,
        /// Vertical pixel position.
        y: u16,
    },
    /// Mouse button press or release at `(x, y)`.
    MouseButton {
        /// Mouse button.
        button: RdpMouseButton,
        /// Horizontal pixel position.
        x: u16,
        /// Vertical pixel position.
        y: u16,
        /// True on press, false on release.
        pressed: bool,
    },
    /// Vertical or horizontal scroll wheel rotation at `(x, y)`.
    Wheel {
        /// True for vertical scroll, false for horizontal scroll.
        vertical: bool,
        /// Signed wheel rotation units (positive = up / right).
        delta: i16,
        /// Horizontal pixel position.
        x: u16,
        /// Vertical pixel position.
        y: u16,
    },
    /// Requests a dynamic desktop resize over the `DISP` dynamic virtual channel.
    Resize {
        /// Target desktop width in pixels.
        width: u16,
        /// Target desktop height in pixels.
        height: u16,
    },
    /// Advertises updated local UTF-8 text on the `CLIPRDR` virtual channel.
    SetClipboardText(String),
    /// Gracefully closes the active RDP session.
    Close,
}

/// Connection parameters for launching an RDP session.
#[derive(Clone)]
pub struct RdpConnectParams {
    /// Target hostname or IP address.
    pub host: String,
    /// Target port (defaults to `3389`).
    pub port: u16,
    /// Optional logon domain.
    pub domain: Option<String>,
    /// Logon username.
    pub username: String,
    /// Logon password wrapped in `Zeroizing`.
    pub password: Zeroizing<String>,
    /// Protocol / display settings.
    pub config: RdpConfig,
    /// Accept and pin unseen TLS server certificates under TOFU.
    pub accept_new_cert: bool,
    /// Connection establishment timeout.
    pub timeout: Duration,
}

impl std::fmt::Debug for RdpConnectParams {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RdpConnectParams")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("domain", &self.domain)
            .field("username", &self.username)
            .field("password", &"<redacted>")
            .field("config", &self.config)
            .finish_non_exhaustive()
    }
}

/// Contiguous RGBA32 framebuffer shared with native renderers via lock/unlock lease.
#[derive(Debug, Clone)]
pub struct RdpFramebuffer {
    /// Contiguous packed `RGBA8888` bytes (`width * height * 4`).
    pub pixels: Vec<u8>,
    /// Frame width in pixels.
    pub width: u32,
    /// Frame height in pixels.
    pub height: u32,
    /// Row stride in bytes (`width * 4`).
    pub stride: u32,
    /// Monotonically increasing update generation counter.
    pub dirty_gen: u64,
}

impl RdpFramebuffer {
    /// Allocates a pure-neutral `#1E1E1E` initial RGBA32 framebuffer.
    pub fn new(width: u16, height: u16) -> Self {
        let (w, h) = clamp_desktop_size(width, height);
        let w32 = u32::from(w);
        let h32 = u32::from(h);
        let pixel_count = (w32 as usize).saturating_mul(h32 as usize);
        let mut pixels = vec![0u8; pixel_count.saturating_mul(4)];
        for px in pixels.as_chunks_mut::<4>().0 {
            px[0] = 0x1E;
            px[1] = 0x1E;
            px[2] = 0x1E;
            px[3] = 0xFF;
        }
        Self {
            pixels,
            width: w32,
            height: h32,
            stride: w32.saturating_mul(4),
            dirty_gen: 0,
        }
    }

    /// Updates pixels from an IronRDP `DecodedImage` (`RgbA32`).
    pub fn update_from_decoded(&mut self, img: &DecodedImage) {
        let w = u32::from(img.width());
        let h = u32::from(img.height());
        let stride = w.saturating_mul(4);
        let src = img.data();
        if self.width != w || self.height != h || self.pixels.len() != src.len() {
            self.width = w;
            self.height = h;
            self.stride = stride;
            self.pixels = src.to_vec();
        } else {
            self.pixels.copy_from_slice(src);
        }
        self.dirty_gen = self.dirty_gen.saturating_add(1);
    }
}

/// Live status snapshot exposed to native UI and C FFI callers.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RdpSessionStatus {
    /// Whether the active RDP graphics stage has connected.
    pub connected: bool,
    /// Whether the background session loop has terminated.
    pub closed: bool,
    /// Current framebuffer width in pixels.
    pub width: u32,
    /// Current framebuffer height in pixels.
    pub height: u32,
    /// Verified server TLS leaf certificate SHA-256 fingerprint, if negotiated.
    pub cert_fingerprint: Option<String>,
    /// Terminal error message if the session failed.
    pub error: Option<String>,
}

/// Live handle to a background pure-Rust RDP session running on a Tokio runtime.
pub struct RdpSession {
    cmd_tx: mpsc::UnboundedSender<RdpInputEvent>,
    framebuffer: Arc<Mutex<RdpFramebuffer>>,
    clipboard_rx: Arc<Mutex<Option<String>>>,
    connected: Arc<AtomicBool>,
    closed: Arc<AtomicBool>,
    cert_fingerprint: Arc<Mutex<Option<String>>>,
    last_error: Arc<Mutex<Option<String>>>,
}

impl RdpSession {
    /// Spawns a new asynchronous RDP client session onto the current Tokio runtime handle.
    pub fn spawn(params: RdpConnectParams, known_hosts_path: std::path::PathBuf) -> Self {
        let (w, h) = clamp_desktop_size(params.config.width, params.config.height);
        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        let framebuffer = Arc::new(Mutex::new(RdpFramebuffer::new(w, h)));
        let clipboard_rx = Arc::new(Mutex::new(None));
        let connected = Arc::new(AtomicBool::new(false));
        let closed = Arc::new(AtomicBool::new(false));
        let cert_fingerprint = Arc::new(Mutex::new(None));
        let last_error = Arc::new(Mutex::new(None));

        let fb_bg = Arc::clone(&framebuffer);
        let clip_bg = Arc::clone(&clipboard_rx);
        let conn_bg = Arc::clone(&connected);
        let closed_bg = Arc::clone(&closed);
        let cert_fp_bg = Arc::clone(&cert_fingerprint);
        let err_bg = Arc::clone(&last_error);

        let spawned = std::thread::Builder::new()
            .name("tb-rdp-session".to_owned())
            .spawn(move || {
                let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                else {
                    if let Ok(mut g) = err_bg.lock() {
                        *g = Some("failed to initialize RDP async runtime".to_owned());
                    }
                    closed_bg.store(true, Ordering::Release);
                    return;
                };
                let local = tokio::task::LocalSet::new();
                local.block_on(&rt, async move {
                    let res = run_rdp_loop(
                        params,
                        known_hosts_path,
                        cmd_rx,
                        fb_bg,
                        clip_bg,
                        Arc::clone(&conn_bg),
                        cert_fp_bg,
                    )
                    .await;
                    if let Err(e) = res
                        && let Ok(mut g) = err_bg.lock()
                    {
                        *g = Some(e.to_string());
                    }
                    conn_bg.store(false, Ordering::Release);
                    closed_bg.store(true, Ordering::Release);
                });
            });
        if let Err(e) = spawned {
            if let Ok(mut g) = last_error.lock() {
                *g = Some(format!("failed to spawn RDP session thread: {e}"));
            }
            closed.store(true, Ordering::Release);
        }

        Self {
            cmd_tx,
            framebuffer,
            clipboard_rx,
            connected,
            closed,
            cert_fingerprint,
            last_error,
        }
    }

    /// Returns a shared handle to the RGBA32 framebuffer mutex (used by zero-copy FFI leases).
    pub fn framebuffer_arc(&self) -> Arc<Mutex<RdpFramebuffer>> {
        Arc::clone(&self.framebuffer)
    }

    /// Sends an input, resize, clipboard, or close event to the session loop.
    pub fn send(&self, event: RdpInputEvent) -> bool {
        self.cmd_tx.send(event).is_ok()
    }

    /// Pops the latest text received from the remote clipboard (`CLIPRDR`), if any.
    pub fn take_remote_clipboard(&self) -> Option<String> {
        self.clipboard_rx.lock().ok().and_then(|mut g| g.take())
    }

    /// Returns whether the background session task has exited.
    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }

    /// Returns a snapshot of connection status, dimensions, cert fingerprint, and error.
    pub fn status(&self) -> RdpSessionStatus {
        let (width, height) = self
            .framebuffer
            .lock()
            .map_or((0, 0), |fb| (fb.width, fb.height));
        let closed = self.closed.load(Ordering::Acquire);
        let connected = !closed && self.connected.load(Ordering::Acquire);
        RdpSessionStatus {
            connected,
            closed,
            width,
            height,
            cert_fingerprint: self.cert_fingerprint.lock().ok().and_then(|g| g.clone()),
            error: self.last_error.lock().ok().and_then(|g| g.clone()),
        }
    }

    /// Requests graceful shutdown.
    pub fn close(&self) {
        let _ = self.cmd_tx.send(RdpInputEvent::Close);
    }
}

/// Clamps requested desktop width/height into safe MS-RDPEDISP protocol bounds (even width).
pub const fn clamp_desktop_size(width: u16, height: u16) -> (u16, u16) {
    let raw_w = if width < MIN_DESKTOP_WIDTH {
        MIN_DESKTOP_WIDTH
    } else if width > MAX_DESKTOP_WIDTH {
        MAX_DESKTOP_WIDTH
    } else {
        width
    };
    let w = raw_w & !1;
    let h = if height < MIN_DESKTOP_HEIGHT {
        MIN_DESKTOP_HEIGHT
    } else if height > MAX_DESKTOP_HEIGHT {
        MAX_DESKTOP_HEIGHT
    } else {
        height
    };
    (w, h)
}

/// Encodes an [`RdpInputEvent`] into IronRDP input operations using `db`.
pub fn apply_input_event(
    db: &mut InputDatabase,
    event: &RdpInputEvent,
) -> Vec<ironrdp::pdu::input::fast_path::FastPathInputEvent> {
    let ops = match event {
        RdpInputEvent::KeyScancode {
            scancode,
            extended,
            pressed,
        } => {
            let sc = Scancode::from_u8(*extended, *scancode);
            if *pressed {
                vec![Operation::KeyPressed(sc)]
            } else {
                vec![Operation::KeyReleased(sc)]
            }
        }
        RdpInputEvent::KeyUnicode { code_unit, pressed } => {
            let Some(ch) = char::from_u32(u32::from(*code_unit)) else {
                return Vec::new();
            };
            if *pressed {
                vec![Operation::UnicodeKeyPressed(ch)]
            } else {
                vec![Operation::UnicodeKeyReleased(ch)]
            }
        }
        RdpInputEvent::MouseMove { x, y } => {
            vec![Operation::MouseMove(MousePosition { x: *x, y: *y })]
        }
        RdpInputEvent::MouseButton {
            button,
            x,
            y,
            pressed,
        } => {
            let mb = button.to_ironrdp();
            let mv = Operation::MouseMove(MousePosition { x: *x, y: *y });
            let btn = if *pressed {
                Operation::MouseButtonPressed(mb)
            } else {
                Operation::MouseButtonReleased(mb)
            };
            vec![mv, btn]
        }
        RdpInputEvent::Wheel {
            vertical,
            delta,
            x,
            y,
        } => vec![
            Operation::MouseMove(MousePosition { x: *x, y: *y }),
            Operation::WheelRotations(WheelRotations {
                is_vertical: *vertical,
                rotation_units: *delta,
            }),
        ],
        RdpInputEvent::Resize { .. }
        | RdpInputEvent::SetClipboardText(_)
        | RdpInputEvent::Close => {
            return Vec::new();
        }
    };
    db.apply(ops).into_vec()
}

/// Minimal text-only `CLIPRDR` backend forwarding clipboard text between OS and session.
#[derive(Debug)]
struct TextCliprdrBackend {
    remote_out: Arc<Mutex<Option<String>>>,
    local_text: Arc<Mutex<Option<String>>>,
    temp_dir: String,
    clipboard_tx: mpsc::UnboundedSender<ClipboardMessage>,
}

impl ironrdp::core::AsAny for TextCliprdrBackend {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

impl CliprdrBackend for TextCliprdrBackend {
    fn temporary_directory(&self) -> &str {
        &self.temp_dir
    }

    fn client_capabilities(&self) -> ClipboardGeneralCapabilityFlags {
        ClipboardGeneralCapabilityFlags::USE_LONG_FORMAT_NAMES
    }

    fn on_ready(&mut self) {}

    fn on_request_format_list(&mut self) {
        if let Ok(guard) = self.local_text.lock()
            && guard.is_some()
        {
            let _ = self
                .clipboard_tx
                .send(ClipboardMessage::SendInitiateCopy(vec![
                    ClipboardFormat::new(ClipboardFormatId::CF_UNICODETEXT),
                ]));
        }
    }

    fn on_process_negotiated_capabilities(&mut self, _caps: ClipboardGeneralCapabilityFlags) {}

    fn on_remote_copy(&mut self, available_formats: &[ClipboardFormat]) {
        if available_formats
            .iter()
            .any(|f| f.id() == ClipboardFormatId::CF_UNICODETEXT)
        {
            let _ = self.clipboard_tx.send(ClipboardMessage::SendInitiatePaste(
                ClipboardFormatId::CF_UNICODETEXT,
            ));
        }
    }

    fn on_format_data_request(&mut self, request: FormatDataRequest) {
        if request.format == ClipboardFormatId::CF_UNICODETEXT
            && let Ok(guard) = self.local_text.lock()
            && let Some(text) = guard.as_deref()
        {
            let resp = OwnedFormatDataResponse::new_unicode_string(text);
            let _ = self
                .clipboard_tx
                .send(ClipboardMessage::SendFormatData(resp));
            return;
        }
        let _ = self.clipboard_tx.send(ClipboardMessage::SendFormatData(
            OwnedFormatDataResponse::new_error(),
        ));
    }

    fn on_format_data_response(&mut self, response: FormatDataResponse<'_>) {
        if !response.is_error()
            && let Ok(text) = response.to_unicode_string()
            && let Ok(mut out) = self.remote_out.lock()
        {
            *out = Some(text);
        }
    }

    fn on_file_contents_request(&mut self, _request: FileContentsRequest) {}
    fn on_file_contents_response(&mut self, _response: FileContentsResponse<'_>) {}
    fn on_lock(&mut self, _data_id: LockDataId) {}
    fn on_unlock(&mut self, _data_id: LockDataId) {}
}

enum RdpTransport {
    Plain(TcpStream),
    Tls(Box<TlsStream<TcpStream>>),
}

impl AsyncRead for RdpTransport {
    fn poll_read(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        match self.get_mut() {
            Self::Plain(s) => std::pin::Pin::new(s).poll_read(cx, buf),
            Self::Tls(s) => std::pin::Pin::new(s.as_mut()).poll_read(cx, buf),
        }
    }
}

impl AsyncWrite for RdpTransport {
    fn poll_write(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        match self.get_mut() {
            Self::Plain(s) => std::pin::Pin::new(s).poll_write(cx, buf),
            Self::Tls(s) => std::pin::Pin::new(s.as_mut()).poll_write(cx, buf),
        }
    }

    fn poll_flush(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        match self.get_mut() {
            Self::Plain(s) => std::pin::Pin::new(s).poll_flush(cx),
            Self::Tls(s) => std::pin::Pin::new(s.as_mut()).poll_flush(cx),
        }
    }

    fn poll_shutdown(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        match self.get_mut() {
            Self::Plain(s) => std::pin::Pin::new(s).poll_shutdown(cx),
            Self::Tls(s) => std::pin::Pin::new(s.as_mut()).poll_shutdown(cx),
        }
    }
}

#[allow(clippy::too_many_lines)]
#[allow(deprecated)]
fn build_connector_config(params: &RdpConnectParams, width: u16, height: u16) -> ConnectorConfig {
    let platform = if cfg!(target_os = "macos") {
        MajorPlatformType::MACINTOSH
    } else if cfg!(target_os = "windows") {
        MajorPlatformType::WINDOWS
    } else {
        MajorPlatformType::UNIX
    };
    ConnectorConfig {
        credentials: Credentials::UsernamePassword {
            username: params.username.clone(),
            password: (*params.password).clone(),
        },
        domain: params.domain.clone(),
        enable_tls: params.config.enable_tls,
        enable_credssp: params.config.enable_nla,
        enable_standard_rdp_security: params.config.allow_standard_security,
        keyboard_type: KeyboardType::IBM_ENHANCED,
        keyboard_subtype: 0,
        keyboard_layout: 0,
        keyboard_functional_keys_count: 12,
        connection_type: ConnectionType::Lan,
        ime_file_name: String::new(),
        dig_product_id: String::new(),
        desktop_size: DesktopSize { width, height },
        monitor_layout: None,
        bitmap: None,
        client_build: 0,
        client_name: "TermBase".to_owned(),
        client_dir: "C:\\Windows\\System32\\mstscax.dll".to_owned(),
        platform,
        enable_server_pointer: true,
        request_data: None,
        autologon: !params.password.is_empty(),
        enable_audio_playback: false,
        enable_audio_capture: false,
        redirect_multiple_audio_devices: false,
        audio_playback_mode: None,
        compression_type: Some(CompressionType::Rdp61),
        pointer_software_rendering: true,
        multitransport_flags: None,
        support_dyn_vc_gfx_protocol: false,
        rdp_version: RdpVersion::V5_PLUS,
        performance_flags: PerformanceFlags::default(),
        desktop_scale_factor: 0,
        desktop_physical_size: None,
        desktop_orientation: None,
        device_scale_factor: None,
        monitor_extended_layout: None,
        relative_mouse_input: false,
        hardware_id: None,
        license_cache: None,
        timezone_info: TimezoneInfo::default(),
        dynamic_time_zone: None,
        alternate_shell: String::new(),
        work_dir: String::new(),
        remote_application_mode: false,
        rail_support_level: RailSupportLevel::empty(),
    }
}

fn rdp_err(msg: impl Into<String>) -> TermBaseError {
    TermBaseError::new(ErrorCode::TransportError, msg.into())
}

/// Formats the complete `std::error::Error::source()` chain so IronRDP / SSPI
/// inner failures (e.g. `LogonDenied`, `WrongPassword`, `BadBinding`, NTSTATUS)
/// are always surfaced instead of being hidden behind `[CredSSP] CredSSP`.
pub fn format_error_chain(err: &dyn std::error::Error) -> String {
    let mut parts = vec![err.to_string()];
    let mut cur = err.source();
    while let Some(src) = cur {
        let text = src.to_string();
        if !text.is_empty() && parts.last().is_none_or(|p| p != &text) {
            parts.push(text);
        }
        cur = src.source();
    }
    parts.join(" → ")
}

/// Consumer Microsoft Account email suffixes that require `MicrosoftAccount\`
/// domain qualification under Windows 10/11 RDP CredSSP/NLA.
fn is_consumer_microsoft_account(username: &str) -> bool {
    let Some((_, suffix)) = username.rsplit_once('@') else {
        return false;
    };
    let s = suffix.to_ascii_lowercase();
    s == "hotmail.com"
        || s.starts_with("hotmail.")
        || s == "outlook.com"
        || s.starts_with("outlook.")
        || s == "live.com"
        || s.starts_with("live.")
        || s == "msn.com"
        || s == "passport.com"
        || s == "windowslive.com"
}

/// A single RDP authentication strategy attempt (`username`, `domain`, NLA/CredSSP vs TLS,
/// SPNEGO vs raw NTLM, RFC 5929 CBT + `MsvAvTargetName`, and server-domain adoption).
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
struct RdpAuthAttempt {
    label: &'static str,
    username: String,
    domain: Option<String>,
    use_server_domain: bool,
    enable_nla: bool,
    use_spnego: bool,
    include_cbt: bool,
    include_target_name: bool,
}

impl RdpAuthAttempt {
    fn credssp(
        label: &'static str,
        username: &str,
        domain: Option<&str>,
        use_spnego: bool,
        include_cbt: bool,
    ) -> Self {
        Self {
            label,
            username: username.to_owned(),
            domain: domain.map(ToOwned::to_owned),
            use_server_domain: false,
            enable_nla: true,
            use_spnego,
            include_cbt,
            include_target_name: include_cbt,
        }
    }

    fn credssp_server_domain(label: &'static str, username: &str) -> Self {
        Self {
            label,
            username: username.to_owned(),
            domain: None,
            use_server_domain: true,
            enable_nla: true,
            use_spnego: false,
            include_cbt: true,
            include_target_name: true,
        }
    }

    fn tls_only(label: &'static str, username: &str, domain: Option<String>) -> Self {
        Self {
            label,
            username: username.to_owned(),
            domain,
            use_server_domain: false,
            enable_nla: false,
            use_spnego: false,
            include_cbt: false,
            include_target_name: false,
        }
    }
}

/// Splits a down-level `DOMAIN\user` string into `(domain, user)`, stripping redundant `.\`.
fn split_down_level_username(raw: &str) -> Option<(&str, &str)> {
    let normalized = match raw.strip_prefix(".\\") {
        Some(rest) if rest.contains('\\') => rest,
        _ => raw,
    };
    let (dom, acct) = normalized.split_once('\\')?;
    Some((dom.trim(), acct.trim()))
}

/// Builds an ordered list of CredSSP credential/domain/package attempts so local accounts,
/// Active Directory UPNs, explicitly qualified `DOMAIN\user`, and Windows 10/11 Microsoft
/// Accounts (`MicrosoftAccount\user@hotmail.com`) connect seamlessly out of the box with
/// RFC 5929 `tls-server-end-point` channel bindings and `MsvAvTargetName`.
#[allow(clippy::too_many_lines)]
fn build_rdp_auth_attempts(
    raw_username: &str,
    raw_domain: Option<&str>,
    enable_nla: bool,
) -> Vec<RdpAuthAttempt> {
    let user = raw_username.trim();
    let dom = raw_domain
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);

    if !enable_nla {
        if let Some((qdom, qacct)) = split_down_level_username(user) {
            return vec![RdpAuthAttempt::tls_only(
                "TLS (no NLA)",
                qacct,
                (!qdom.is_empty()).then(|| qdom.to_owned()),
            )];
        }
        let effective_dom = if dom.is_none() && is_consumer_microsoft_account(user) {
            Some("MicrosoftAccount".to_owned())
        } else {
            dom
        };
        return vec![RdpAuthAttempt::tls_only(
            "TLS (no NLA)",
            user,
            effective_dom,
        )];
    }

    if let Some((qdom, qacct)) = split_down_level_username(user) {
        let opt_dom = (!qdom.is_empty() && qdom != ".").then_some(qdom);
        return vec![
            RdpAuthAttempt::credssp("CredSSP/NTLM+CBT (qualified)", qacct, opt_dom, false, true),
            RdpAuthAttempt::credssp("CredSSP/SPNEGO+CBT (qualified)", qacct, opt_dom, true, true),
        ];
    }

    if let Some(explicit_dom) = dom.as_deref() {
        return vec![
            RdpAuthAttempt::credssp(
                "CredSSP/NTLM+CBT (explicit domain)",
                user,
                Some(explicit_dom),
                false,
                true,
            ),
            RdpAuthAttempt::credssp(
                "CredSSP/SPNEGO+CBT (explicit domain)",
                user,
                Some(explicit_dom),
                true,
                true,
            ),
        ];
    }

    if user.contains('@') {
        if is_consumer_microsoft_account(user) {
            // Keep attempts lean (max 2) so a wrong/stale password cannot trip
            // Windows 11's default 10-attempt account lockout threshold in 2 clicks.
            return vec![
                RdpAuthAttempt::credssp(
                    "CredSSP/NTLM+CBT (MicrosoftAccount)",
                    user,
                    Some("MicrosoftAccount"),
                    false,
                    true,
                ),
                RdpAuthAttempt::credssp("CredSSP/NTLM+CBT (UPN)", user, None, false, true),
            ];
        }
        return vec![
            RdpAuthAttempt::credssp("CredSSP/NTLM+CBT (UPN)", user, None, false, true),
            RdpAuthAttempt::credssp(
                "CredSSP/NTLM+CBT (MicrosoftAccount)",
                user,
                Some("MicrosoftAccount"),
                false,
                true,
            ),
        ];
    }

    vec![
        RdpAuthAttempt::credssp("CredSSP/NTLM+CBT", user, None, false, true),
        RdpAuthAttempt::credssp_server_domain("CredSSP/NTLM+CBT (ServerDomain)", user),
    ]
}

fn build_tls_fallback_attempt(raw_username: &str, raw_domain: Option<&str>) -> RdpAuthAttempt {
    let user = raw_username.trim();
    if let Some((qdom, qacct)) = split_down_level_username(user) {
        return RdpAuthAttempt::tls_only(
            "TLS fallback (PROTOCOL_SSL)",
            qacct,
            (!qdom.is_empty()).then(|| qdom.to_owned()),
        );
    }
    let dom = raw_domain
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    let effective_dom = if dom.is_none() && is_consumer_microsoft_account(user) {
        Some("MicrosoftAccount".to_owned())
    } else {
        dom
    };
    RdpAuthAttempt::tls_only("TLS fallback (PROTOCOL_SSL)", user, effective_dom)
}

fn format_rdp_failure_summary(
    params: &RdpConnectParams,
    traces: &[String],
    fallback_note: Option<&str>,
    wire_diag: Option<&str>,
) -> String {
    let pw_state = if params.password.is_empty() {
        "empty"
    } else {
        "saved"
    };
    let mut lines = Vec::with_capacity(traces.len() + 5);
    if let Some(first) = traces.first() {
        lines.push(first.clone());
    }
    if traces.len() > 1 {
        lines.push(String::new());
        lines.push(format!("Auth attempts (password: {pw_state}):"));
        for (idx, trace) in traces.iter().enumerate() {
            lines.push(format!("  {}. {trace}", idx + 1));
        }
    }
    if let Some(note) = fallback_note {
        lines.push(format!("  • {note}"));
    }
    if let Some(diag) = wire_diag {
        lines.push(String::new());
        lines.push(format!("Server NTLM_CHALLENGE: {diag}"));
    }
    let joined = lines.join("\n");
    enrich_rdp_auth_hint(params, &joined)
}

fn enrich_rdp_auth_hint(params: &RdpConnectParams, base_err: &str) -> String {
    let lower = base_err.to_ascii_lowercase();
    if params.config.enable_nla && params.password.is_empty() {
        return format!(
            "{base_err}\n\nHint: No password is saved for this host. Edit the host to add your Windows account password, or retry without NLA to sign in on the Windows login screen."
        );
    }
    if params.username.contains('@')
        && (lower.contains("logon")
            || lower.contains("denied")
            || lower.contains("password")
            || lower.contains("credssp")
            || lower.contains("invalidtoken")
            || lower.contains("incomplete"))
    {
        return format!(
            "{base_err}\n\nMicrosoft Account Hint: Use your full Microsoft Account password (not a Windows Hello PIN). On the Windows PC, ensure 'Only allow Windows Hello sign-in for Microsoft accounts' is OFF in Settings → Accounts → Sign-in options, and sign in once locally with your password so Windows caches NLA credentials."
        );
    }
    base_err.to_owned()
}

/// Runs a single RDP connect + TLS + CredSSP + session activation handshake for one auth attempt.
#[allow(clippy::too_many_lines, clippy::too_many_arguments)]
async fn establish_rdp_connection(
    params: &RdpConnectParams,
    attempt: &RdpAuthAttempt,
    known_hosts_path: &Path,
    width: u16,
    height: u16,
    clipboard_out: &Arc<Mutex<Option<String>>>,
    local_clip_text: &Arc<Mutex<Option<String>>>,
    clip_tx: mpsc::UnboundedSender<ClipboardMessage>,
    cert_fingerprint: &Arc<Mutex<Option<String>>>,
    wire_diag_slot: &mut Option<String>,
) -> std::result::Result<(TokioFramed<RdpTransport>, ConnectionResult), (bool, TermBaseError)> {
    let port = if params.port == 0 {
        DEFAULT_RDP_PORT
    } else {
        params.port
    };
    let target = format!("{}:{port}", params.host);
    let tcp = tokio::time::timeout(params.timeout, TcpStream::connect(target.clone()))
        .await
        .map_err(|_| {
            (
                false,
                rdp_err(format!("RDP connect timed out for {target}")),
            )
        })?
        .map_err(|e| {
            (
                false,
                rdp_err(format!("RDP TCP connect failed for {target}: {e}")),
            )
        })?;
    let client_addr: SocketAddr = tcp.local_addr().map_err(|e| {
        (
            false,
            rdp_err(format!("failed to read local socket address: {e}")),
        )
    })?;

    let mut attempt_params = params.clone();
    attempt_params.username.clone_from(&attempt.username);
    attempt_params.domain.clone_from(&attempt.domain);
    attempt_params.config.enable_nla = attempt.enable_nla;

    let mut framed = TokioFramed::new(tcp);
    let mut connector = ClientConnector::new(
        build_connector_config(&attempt_params, width, height),
        client_addr,
    );
    if params.config.allow_standard_security {
        connector = connector.with_rc4_encryption();
    }

    if params.config.clipboard_enabled {
        let backend = TextCliprdrBackend {
            remote_out: Arc::clone(clipboard_out),
            local_text: Arc::clone(local_clip_text),
            temp_dir: std::env::temp_dir().to_string_lossy().into_owned(),
            clipboard_tx: clip_tx,
        };
        connector.attach_static_channel(Cliprdr::<CliprdrClientRole>::new(Box::new(backend)));
    }
    if params.config.dynamic_resize {
        let disp = DisplayControlClient::new(|_| Ok(Vec::new()));
        let drdynvc = DrdynvcClient::new().with_dynamic_channel(disp);
        connector.attach_static_channel(drdynvc);
    }

    let should_upgrade = connect_begin(&mut framed, &mut connector)
        .await
        .map_err(|e| {
            (
                false,
                rdp_err(format!(
                    "RDP X.224 negotiation failed: {}",
                    format_error_chain(&e)
                )),
            )
        })?;
    let initial_stream = framed.into_inner_no_leftover();

    let is_standard_sec = matches!(
        &connector.state,
        ClientConnectorState::EnhancedSecurityUpgrade { selected_protocol }
            if selected_protocol.is_standard_rdp_security()
    );

    let (mut transport, server_public_key, channel_binding) = if is_standard_sec {
        if !params.config.allow_standard_security {
            return Err((
                false,
                rdp_err(
                    "server requested legacy Standard RDP Security; enable explicitly in host settings",
                ),
            ));
        }
        (RdpTransport::Plain(initial_stream), Vec::new(), None)
    } else {
        let kh_store = Arc::new(Mutex::new(
            RdpKnownHostsStore::load(known_hosts_path).unwrap_or_default(),
        ));
        let host_for_cb = params.host.clone();
        let accept_new = params.accept_new_cert;
        let mismatch_err: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
        let mismatch_cb = Arc::clone(&mismatch_err);
        let kh_cb = Arc::clone(&kh_store);
        let fp_cb = Arc::clone(cert_fingerprint);

        let callback = Arc::new(move |cert_der: &[u8], _endpoint: &str, _err: &str| {
            let Ok(mut store) = kh_cb.lock() else {
                return false;
            };
            match store.verify_or_pin(&host_for_cb, port, cert_der, accept_new) {
                RdpCertCheck::AcceptedNew { fingerprint }
                | RdpCertCheck::Matched { fingerprint } => {
                    if let Ok(mut fp) = fp_cb.lock() {
                        *fp = Some(fingerprint);
                    }
                    true
                }
                RdpCertCheck::Mismatch { expected, actual } => {
                    if let Ok(mut e) = mismatch_cb.lock() {
                        *e = Some(format!(
                            "RDP certificate fingerprint mismatch (expected {expected}, got {actual})"
                        ));
                    }
                    false
                }
            }
        });

        let endpoint = format!("{}:{port}", params.host);
        let (tls_stream, cert) = upgrade_with_certificate_validation_callback_for_endpoint(
            initial_stream,
            &params.host,
            &endpoint,
            callback,
        )
        .await
        .map_err(|e| {
            let detail = mismatch_err
                .lock()
                .ok()
                .and_then(|g| g.clone())
                .unwrap_or_else(|| format!("RDP TLS handshake failed: {}", format_error_chain(&e)));
            (false, rdp_err(detail))
        })?;

        if let Ok(store) = kh_store.lock() {
            let _ = store.save(known_hosts_path);
        }
        if cert_fingerprint.lock().is_ok_and(|g| g.is_none())
            && let Ok(der) = x509_cert::der::Encode::to_der(&cert)
            && let Ok(mut fp) = cert_fingerprint.lock()
        {
            *fp = Some(RdpKnownHostsStore::fingerprint_der(&der));
        }

        let spki_bytes = ironrdp_tls::extract_tls_server_public_key(&cert)
            .ok_or_else(|| {
                (
                    false,
                    rdp_err("RDP server TLS certificate has unaligned public key"),
                )
            })?
            .to_owned();
        let cbt = credssp_ntlm::compute_tls_server_end_point_cbt(&cert).ok();
        (RdpTransport::Tls(Box::new(tls_stream)), spki_bytes, cbt)
    };

    let _ = CertificateValidation::Strict;

    let _upgraded = mark_as_upgraded(should_upgrade, &mut connector);

    if connector.should_perform_credssp() {
        let expect_early_user_auth = matches!(
            &connector.state,
            ClientConnectorState::Credssp { selected_protocol }
                if selected_protocol.contains(SecurityProtocol::HYBRID_EX)
        );
        let credssp_params = credssp_ntlm::CredsspNtlmParams {
            target_host: &params.host,
            username: &attempt.username,
            domain: attempt.domain.as_deref(),
            use_server_domain: attempt.use_server_domain,
            password: &params.password,
            server_public_key: &server_public_key,
            channel_binding: attempt
                .include_cbt
                .then_some(channel_binding.as_ref())
                .flatten(),
            include_target_name: attempt.include_target_name,
            use_spnego: attempt.use_spnego,
            expect_early_user_auth,
        };
        match credssp_ntlm::perform_credssp_ntlm(&mut transport, &credssp_params).await {
            Ok(_diag) => {
                connector.mark_credssp_as_done();
            }
            Err(boxed) => {
                let (msg, diag) = *boxed;
                if wire_diag_slot.is_none()
                    && let Some(summary) = diag.format_summary()
                {
                    *wire_diag_slot = Some(summary);
                }
                return Err((
                    true,
                    rdp_err(format!("RDP CredSSP authentication failed: {msg}")),
                ));
            }
        }
    }

    let mut framed = TokioFramed::new(transport);
    let mut buf = WriteBuf::new();

    let outcome = loop {
        if connector.should_perform_multitransport() {
            let mut mt_buf = WriteBuf::new();
            let written = connector
                .complete_multitransport(
                    ironrdp::connector::MultitransportResult::Failure(
                        ironrdp::pdu::rdp::multitransport::MultitransportResponsePdu::E_ABORT,
                    ),
                    &mut mt_buf,
                )
                .map_err(|e| {
                    (
                        false,
                        rdp_err(format!(
                            "RDP multitransport response failed: {}",
                            format_error_chain(&e)
                        )),
                    )
                })?;
            if written.size().is_some() {
                framed.write_all(mt_buf.filled()).await.map_err(|e| {
                    (
                        false,
                        rdp_err(format!("RDP write multitransport failed: {e}")),
                    )
                })?;
            }
            continue;
        }

        single_sequence_step(&mut framed, &mut connector, &mut buf)
            .await
            .map_err(|e| {
                (
                    false,
                    rdp_err(format!(
                        "RDP session activation failed: {}",
                        format_error_chain(&e)
                    )),
                )
            })?;

        if let Some(outcome) = connector.state.take_outcome() {
            break outcome;
        }
    };

    let conn_result = outcome.into_connected().map_err(|e| {
        (
            false,
            rdp_err(format!(
                "RDP server redirected or rejected connection: {}",
                format_error_chain(&e)
            )),
        )
    })?;

    Ok((framed, conn_result))
}

#[allow(clippy::too_many_lines)]
async fn run_rdp_loop(
    params: RdpConnectParams,
    known_hosts_path: std::path::PathBuf,
    mut cmd_rx: mpsc::UnboundedReceiver<RdpInputEvent>,
    framebuffer: Arc<Mutex<RdpFramebuffer>>,
    clipboard_out: Arc<Mutex<Option<String>>>,
    connected: Arc<AtomicBool>,
    cert_fingerprint: Arc<Mutex<Option<String>>>,
) -> Result<()> {
    let (width, height) = clamp_desktop_size(params.config.width, params.config.height);
    let local_clip_text: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let attempts = build_rdp_auth_attempts(
        &params.username,
        params.domain.as_deref(),
        params.config.enable_nla,
    );

    let mut attempt_traces: Vec<String> = Vec::new();
    let mut wire_diag: Option<String> = None;
    let mut had_retryable_auth_failure = false;
    let mut established: Option<(
        TokioFramed<RdpTransport>,
        ConnectionResult,
        mpsc::UnboundedReceiver<ClipboardMessage>,
    )> = None;

    for attempt in &attempts {
        let (clip_tx, clip_rx) = mpsc::unbounded_channel::<ClipboardMessage>();
        match establish_rdp_connection(
            &params,
            attempt,
            &known_hosts_path,
            width,
            height,
            &clipboard_out,
            &local_clip_text,
            clip_tx,
            &cert_fingerprint,
            &mut wire_diag,
        )
        .await
        {
            Ok((framed, conn_result)) => {
                established = Some((framed, conn_result, clip_rx));
                break;
            }
            Err((retryable_auth, err)) => {
                attempt_traces.push(format!("[{}] {}", attempt.label, err.message));
                if retryable_auth {
                    had_retryable_auth_failure = true;
                } else {
                    break;
                }
            }
        }
    }

    // If all CredSSP/NLA attempts were rejected by LSASS (common for Windows 10/11
    // Microsoft Accounts without a cached NTLM hash), automatically attempt a single
    // TLS-encrypted PROTOCOL_SSL logon (still enforcing strict TOFU SHA-256 pinning).
    // Servers that strictly enforce NLA immediately reject with HYBRID_REQUIRED_BY_SERVER.
    let mut fallback_note: Option<String> = None;
    if established.is_none()
        && had_retryable_auth_failure
        && params.config.enable_nla
        && params.config.enable_tls
    {
        let tls_fallback = build_tls_fallback_attempt(&params.username, params.domain.as_deref());
        let (clip_tx, clip_rx) = mpsc::unbounded_channel::<ClipboardMessage>();
        match establish_rdp_connection(
            &params,
            &tls_fallback,
            &known_hosts_path,
            width,
            height,
            &clipboard_out,
            &local_clip_text,
            clip_tx,
            &cert_fingerprint,
            &mut wire_diag,
        )
        .await
        {
            Ok((framed, conn_result)) => {
                established = Some((framed, conn_result, clip_rx));
            }
            Err((_, err)) => {
                fallback_note = Some(format!(
                    "Automatic TLS fallback declined by server: {}",
                    err.message
                ));
            }
        }
    }

    let Some((framed, conn_result, mut clip_rx)) = established else {
        if attempt_traces.is_empty() {
            return Err(rdp_err("RDP connection failed"));
        }
        return Err(rdp_err(format_rdp_failure_summary(
            &params,
            &attempt_traces,
            fallback_note.as_deref(),
            wire_diag.as_deref(),
        )));
    };

    let activation_factory = conn_result.activation_factory.clone();
    let io_channel_id = conn_result.io_channel_id;
    let user_channel_id = conn_result.user_channel_id;
    let mut refresh_rect_support = conn_result.refresh_rect_support;
    let mut suppress_output_support = conn_result.suppress_output_support;
    let mut last_sent_resize: (u32, u32) = (
        u32::from(conn_result.desktop_size.width),
        u32::from(conn_result.desktop_size.height),
    );
    let mut pending_resize: Option<(u32, u32)> = None;

    let mut image = DecodedImage::new(
        PixelFormat::RgbA32,
        conn_result.desktop_size.width,
        conn_result.desktop_size.height,
    );
    if let Ok(mut fb) = framebuffer.lock() {
        fb.update_from_decoded(&image);
    }

    let mut stage: ActiveStage = ActiveStageBuilder {
        static_channels: conn_result.static_channels,
        user_channel_id,
        io_channel_id,
        message_channel_id: conn_result.message_channel_id,
        share_id: conn_result.share_id,
        compression_type: conn_result.compression_type,
        enable_server_pointer: conn_result.enable_server_pointer,
        pointer_software_rendering: conn_result.pointer_software_rendering,
    }
    .build();

    connected.store(true, Ordering::Release);
    let mut input_db = InputDatabase::new();
    let (mut reader, mut writer) = split_tokio_framed(framed);
    let mut disconnect_reason: Option<String> = None;

    loop {
        let mut needs_reactivation = false;
        let mut should_exit = false;
        tokio::select! {
            pdu_res = reader.read_pdu() => {
                let (action, payload) = match pdu_res {
                    Ok(v) => v,
                    Err(e) => {
                        if e.kind() == std::io::ErrorKind::UnexpectedEof
                            || e.kind() == std::io::ErrorKind::ConnectionReset
                            || e.kind() == std::io::ErrorKind::BrokenPipe
                        {
                            disconnect_reason = Some(
                                "Remote PC closed the RDP connection (another user may have signed in locally).".to_owned(),
                            );
                            break;
                        }
                        return Err(rdp_err(format!("RDP read error: {e}")));
                    }
                };
                let outputs = stage
                    .process(&mut image, action, &payload, reader.last_read_at())
                    .map_err(|e| rdp_err(format!("RDP active stage error: {}", format_error_chain(&e))))?;
                let mut fb_dirty = false;
                for out in outputs {
                    match out {
                        ActiveStageOutput::ResponseFrame(frame) => {
                            if !frame.is_empty() {
                                writer
                                    .write_all(&frame)
                                    .await
                                    .map_err(|e| rdp_err(format!("RDP write error: {e}")))?;
                            }
                        }
                        ActiveStageOutput::GraphicsUpdate(_) => {
                            fb_dirty = true;
                        }
                        ActiveStageOutput::MultitransportRequest(req) => {
                            let resp = MultitransportResponsePdu::abort(req.request_id);
                            if let Ok(frame) = stage.encode_multitransport_response(&resp)
                                && !frame.is_empty()
                            {
                                writer
                                    .write_all(&frame)
                                    .await
                                    .map_err(|e| rdp_err(format!("RDP multitransport write error: {e}")))?;
                            }
                        }
                        ActiveStageOutput::DeactivateAll => {
                            needs_reactivation = true;
                        }
                        ActiveStageOutput::Terminate(reason) => {
                            let info = stage.take_server_error_info();
                            disconnect_reason = format_disconnect_reason(reason, info.as_ref());
                            should_exit = true;
                        }
                        _ => {}
                    }
                }
                if stage.take_graphics_output_reset().is_some() {
                    fb_dirty = true;
                }
                if fb_dirty && let Ok(mut fb) = framebuffer.lock() {
                    fb.update_from_decoded(&image);
                }
                if !should_exit
                    && !needs_reactivation
                    && stage.take_bitmap_recovery_request()
                    && let Ok(frames) = stage.request_full_redraw(
                        image.width(),
                        image.height(),
                        refresh_rect_support,
                        suppress_output_support,
                    )
                {
                    for frame in frames {
                        if !frame.is_empty() {
                            writer
                                .write_all(&frame)
                                .await
                                .map_err(|e| rdp_err(format!("RDP redraw write error: {e}")))?;
                        }
                    }
                }
                if !should_exit
                    && !needs_reactivation
                    && let Some((pw, ph)) = pending_resize
                    && stage.display_control_ready() == Some(true)
                    && let Some(Ok(frame)) = stage.encode_resize(pw, ph, None, None)
                {
                    if !frame.is_empty() {
                        writer
                            .write_all(&frame)
                            .await
                            .map_err(|e| rdp_err(format!("RDP resize write error: {e}")))?;
                    }
                    last_sent_resize = (pw, ph);
                    pending_resize = None;
                }
                if should_exit {
                    break;
                }
            }
            Some(clip_msg) = clip_rx.recv() => {
                if let Some(cliprdr) = stage.get_svc_processor_mut::<Cliprdr<CliprdrClientRole>>() {
                    let svc_res = match clip_msg {
                        ClipboardMessage::SendInitiateCopy(fmts) => cliprdr.initiate_copy(&fmts),
                        ClipboardMessage::SendInitiatePaste(fmt) => cliprdr.initiate_paste(fmt),
                        ClipboardMessage::SendFormatData(resp) => cliprdr.submit_format_data(resp),
                        ClipboardMessage::SendFileContentsResponse(resp) => cliprdr.submit_file_contents(resp),
                        ClipboardMessage::SendFileContentsRequest(req) => cliprdr.request_file_contents(req),
                        ClipboardMessage::SendInitiateFileCopy(files) => cliprdr.initiate_file_copy(files),
                        ClipboardMessage::Error(_) => continue,
                    };
                    if let Ok(msgs) = svc_res
                        && let Ok(frame) = stage.process_svc_processor_messages(msgs)
                        && !frame.is_empty()
                    {
                        writer
                            .write_all(&frame)
                            .await
                            .map_err(|e| rdp_err(format!("RDP clipboard write error: {e}")))?;
                    }
                }
            }
            ev = cmd_rx.recv() => {
                // Drain a small burst of queued input events, coalescing consecutive MouseMove
                // events so fast pointer movement stays responsive without starving PDU reads.
                let mut batch = Vec::with_capacity(16);
                if let Some(first) = ev {
                    batch.push(first);
                    while batch.len() < 16 {
                        match cmd_rx.try_recv() {
                            Ok(next) => {
                                if matches!(
                                    (batch.last(), &next),
                                    (
                                        Some(RdpInputEvent::MouseMove { .. }),
                                        RdpInputEvent::MouseMove { .. }
                                    )
                                ) {
                                    if let Some(slot) = batch.last_mut() {
                                        *slot = next;
                                    }
                                } else {
                                    batch.push(next);
                                }
                            }
                            Err(_) => break,
                        }
                    }
                } else {
                    batch.push(RdpInputEvent::Close);
                }

                let mut fp_batch = Vec::new();
                for item in batch {
                    match item {
                        RdpInputEvent::Close => {
                            if let Ok(outs) = stage.graceful_shutdown() {
                                for out in outs {
                                    if let ActiveStageOutput::ResponseFrame(frame) = out
                                        && !frame.is_empty()
                                    {
                                        let _ = writer.write_all(&frame).await;
                                    }
                                }
                            }
                            should_exit = true;
                            break;
                        }
                        RdpInputEvent::Resize { width: nw, height: nh } => {
                            let (cw, ch) = clamp_desktop_size(nw, nh);
                            let (adj_w, adj_h) = MonitorLayoutEntry::adjust_display_size(
                                u32::from(cw),
                                u32::from(ch),
                            );
                            if (adj_w, adj_h) != last_sent_resize {
                                if let Some(res) = stage.encode_resize(adj_w, adj_h, None, None) {
                                    if let Ok(frame) = res && !frame.is_empty() {
                                        writer
                                            .write_all(&frame)
                                            .await
                                            .map_err(|e| rdp_err(format!("RDP resize write error: {e}")))?;
                                    }
                                    last_sent_resize = (adj_w, adj_h);
                                    pending_resize = None;
                                } else {
                                    pending_resize = Some((adj_w, adj_h));
                                }
                            }
                        }
                        RdpInputEvent::SetClipboardText(text) => {
                            if let Ok(mut slot) = local_clip_text.lock() {
                                *slot = Some(text);
                            }
                            if let Some(cliprdr) = stage.get_svc_processor_mut::<Cliprdr<CliprdrClientRole>>()
                                && let Ok(msgs) = cliprdr.initiate_copy(&[ClipboardFormat::new(ClipboardFormatId::CF_UNICODETEXT)])
                                && let Ok(frame) = stage.process_svc_processor_messages(msgs)
                                && !frame.is_empty()
                            {
                                writer
                                    .write_all(&frame)
                                    .await
                                    .map_err(|e| rdp_err(format!("RDP clipboard write error: {e}")))?;
                            }
                        }
                        input_ev => {
                            fp_batch.extend(apply_input_event(&mut input_db, &input_ev));
                        }
                    }
                }

                if !fp_batch.is_empty() {
                    let outs = stage
                        .process_fastpath_input(&mut image, &fp_batch)
                        .map_err(|e| rdp_err(format!("RDP input encode error: {}", format_error_chain(&e))))?;
                    let mut fb_dirty = false;
                    for out in outs {
                        match out {
                            ActiveStageOutput::ResponseFrame(frame) => {
                                if !frame.is_empty() {
                                    writer
                                        .write_all(&frame)
                                        .await
                                        .map_err(|e| rdp_err(format!("RDP input write error: {e}")))?;
                                }
                            }
                            ActiveStageOutput::GraphicsUpdate(_) => {
                                fb_dirty = true;
                            }
                            _ => {}
                        }
                    }
                    if fb_dirty && let Ok(mut fb) = framebuffer.lock() {
                        fb.update_from_decoded(&image);
                    }
                }

                if should_exit {
                    break;
                }
            }
        }

        if needs_reactivation {
            let mut framed_react = unsplit_tokio_framed(reader, writer);
            let mut activation = activation_factory.create();
            let mut react_buf = WriteBuf::new();
            // Drive the full Deactivation-Reactivation Sequence (CapabilitiesExchange +
            // ConnectionFinalization including no-input SendSynchronize/Control/FontList steps).
            while !activation.state().is_terminal() {
                single_sequence_step(&mut framed_react, &mut activation, &mut react_buf)
                    .await
                    .map_err(|e| {
                        rdp_err(format!(
                            "RDP reactivation failed: {}",
                            format_error_chain(&e)
                        ))
                    })?;
            }
            match activation.connection_activation_state() {
                ConnectionActivationState::Finalized {
                    desktop_size,
                    share_id,
                    static_channel_chunk_size,
                    enable_server_pointer,
                    pointer_software_rendering,
                    refresh_rect_support: new_refresh,
                    suppress_output_support: new_suppress,
                    ..
                } => {
                    refresh_rect_support = new_refresh;
                    suppress_output_support = new_suppress;
                    last_sent_resize = (
                        u32::from(desktop_size.width),
                        u32::from(desktop_size.height),
                    );
                    image = DecodedImage::new(
                        PixelFormat::RgbA32,
                        desktop_size.width,
                        desktop_size.height,
                    );
                    if let Ok(mut fb) = framebuffer.lock() {
                        fb.update_from_decoded(&image);
                    }
                    let _ = stage.reactivate(
                        io_channel_id,
                        user_channel_id,
                        share_id,
                        enable_server_pointer,
                        pointer_software_rendering,
                        static_channel_chunk_size,
                    );
                    input_db = InputDatabase::new();
                }
                ConnectionActivationState::Redirected { .. } => {
                    return Err(rdp_err(
                        "RDP server requested session redirection during reactivation",
                    ));
                }
                _ => {}
            }
            let (new_reader, new_writer) = split_tokio_framed(framed_react);
            reader = new_reader;
            writer = new_writer;
        }
    }

    let _ = unsplit_tokio_framed(reader, writer);
    if let Some(reason) = disconnect_reason {
        return Err(rdp_err(reason));
    }
    Ok(())
}

fn format_disconnect_reason(
    reason: GracefulDisconnectReason,
    server_error_info: Option<&ironrdp::pdu::rdp::server_error_info::ErrorInfo>,
) -> Option<String> {
    if let Some(info) = server_error_info {
        let desc = info.description();
        if !desc.is_empty() {
            return Some(format!("Remote session disconnected: {desc}"));
        }
    }
    match reason {
        GracefulDisconnectReason::UserInitiated => None,
        GracefulDisconnectReason::ServerInitiated => Some(
            "Remote session ended by host (another user signed in locally or the session was disconnected).".to_owned(),
        ),
        GracefulDisconnectReason::Other(desc) => {
            if desc.is_empty() {
                Some("Remote session disconnected by server.".to_owned())
            } else {
                Some(format!("Remote session disconnected: {desc}"))
            }
        }
    }
}

/// Checks TCP reachability of an RDP endpoint (`host:port`).
pub async fn probe_tcp(host: &str, port: u16, timeout: Duration) -> Result<SocketAddr> {
    let p = if port == 0 { DEFAULT_RDP_PORT } else { port };
    let target = format!("{host}:{p}");
    let stream = tokio::time::timeout(timeout, TcpStream::connect(target.clone()))
        .await
        .map_err(|_| rdp_err(format!("RDP TCP probe timed out for {target}")))?
        .map_err(|e| rdp_err(format!("RDP TCP probe failed for {target}: {e}")))?;
    let peer = stream
        .peer_addr()
        .map_err(|e| rdp_err(format!("failed to inspect peer address: {e}")))?;
    Ok(peer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tofu_pins_matches_and_rejects_mismatched_rdp_cert() {
        let mut store = RdpKnownHostsStore::default();
        let cert_a = b"mock-der-cert-a";
        let cert_b = b"mock-der-cert-b";

        let first = store.verify_or_pin("win.internal", 3389, cert_a, true);
        assert!(matches!(first, RdpCertCheck::AcceptedNew { .. }));

        let second = store.verify_or_pin("win.internal", 3389, cert_a, false);
        assert!(matches!(second, RdpCertCheck::Matched { .. }));

        let bad = store.verify_or_pin("win.internal", 3389, cert_b, true);
        assert!(matches!(bad, RdpCertCheck::Mismatch { .. }));
    }

    #[test]
    fn input_database_encodes_scancode_mouse_and_wheel_events() {
        let mut db = InputDatabase::new();
        let evs = apply_input_event(
            &mut db,
            &RdpInputEvent::KeyScancode {
                scancode: 0x1E,
                extended: false,
                pressed: true,
            },
        );
        assert_ne!(evs.len(), 0);
        let mv = apply_input_event(
            &mut db,
            &RdpInputEvent::MouseButton {
                button: RdpMouseButton::Left,
                x: 400,
                y: 250,
                pressed: true,
            },
        );
        assert_ne!(mv.len(), 0);
        let wh = apply_input_event(
            &mut db,
            &RdpInputEvent::Wheel {
                vertical: true,
                delta: 120,
                x: 400,
                y: 250,
            },
        );
        assert_ne!(wh.len(), 0);
    }

    #[test]
    fn framebuffer_initializes_pure_neutral_rgba_and_clamps_bounds() {
        let fb = RdpFramebuffer::new(100, 100);
        assert_eq!(fb.width, u32::from(MIN_DESKTOP_WIDTH));
        assert_eq!(fb.height, u32::from(MIN_DESKTOP_HEIGHT));
        assert_eq!(fb.stride, fb.width * 4);
        assert_eq!(&fb.pixels[0..4], &[0x1E, 0x1E, 0x1E, 0xFF]);
    }

    #[test]
    fn microsoft_account_credentials_stay_lean_to_prevent_windows_lockout() {
        let attempts = build_rdp_auth_attempts("user@hotmail.com", None, true);
        assert_eq!(attempts.len(), 2);
        assert_eq!(attempts[0].domain.as_deref(), Some("MicrosoftAccount"));
        assert!(!attempts[0].use_spnego);
        assert!(attempts[0].include_cbt);
        assert!(attempts[0].include_target_name);
        assert_eq!(attempts[1].domain, None);
        assert!(!attempts[1].use_spnego);
        assert!(attempts[1].include_cbt);

        let corp = build_rdp_auth_attempts("alice@contoso.com", None, true);
        assert_eq!(corp.len(), 2);
        assert_eq!(corp[0].domain, None);
        assert_eq!(corp[1].domain.as_deref(), Some("MicrosoftAccount"));

        let local = build_rdp_auth_attempts("Administrator", None, true);
        assert_eq!(local.len(), 2);
        assert!(!local[0].use_server_domain);
        assert!(local[1].use_server_domain);

        let fallback = build_tls_fallback_attempt("user@hotmail.com", None);
        assert!(!fallback.enable_nla);
        assert_eq!(fallback.domain.as_deref(), Some("MicrosoftAccount"));

        // Already-qualified username splits cleanly without duplicating domain.
        let qualified =
            build_rdp_auth_attempts("MicrosoftAccount\\user@hotmail.com", Some("IGNORED"), true);
        assert_eq!(qualified.len(), 2);
        assert_eq!(qualified[0].domain.as_deref(), Some("MicrosoftAccount"));
        assert_eq!(qualified[0].username, "user@hotmail.com");
        assert!(qualified[0].include_cbt);
    }

    #[test]
    fn clamp_desktop_size_aligns_width_even_and_formats_disconnect_reasons() {
        assert_eq!(clamp_desktop_size(1441, 901), (1440, 901));
        assert_eq!(
            clamp_desktop_size(100, 100),
            (MIN_DESKTOP_WIDTH, MIN_DESKTOP_HEIGHT)
        );
        assert!(format_disconnect_reason(GracefulDisconnectReason::UserInitiated, None).is_none());
        let server_msg =
            format_disconnect_reason(GracefulDisconnectReason::ServerInitiated, None).unwrap();
        assert!(server_msg.contains("signed in locally"));
        let other_msg = format_disconnect_reason(
            GracefulDisconnectReason::Other("Another user connected".to_owned()),
            None,
        )
        .unwrap();
        assert!(other_msg.contains("Another user connected"));
    }
}
