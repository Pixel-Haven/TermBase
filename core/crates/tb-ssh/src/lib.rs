//! Clean-room SSHv2 transport (`russh`), multi-hop `ProxyJump`, PTY shell / exec,
//! and strict persistent TOFU `known_hosts` SHA-256 verification.

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use aws_lc_rs::digest::{self, SHA256};
use aws_lc_rs::rand::{SecureRandom, SystemRandom};
use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair as _};
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
pub use russh::ChannelMsg;
use russh::client::{self, AuthResult, Handle, Handler};
use russh::keys::{PrivateKeyWithHashAlg, PublicKeyOrCertificate, decode_secret_key};
use serde::{Deserialize, Serialize};
use tb_core::{ErrorCode, Protocol, Result, TermBaseError};
use tokio::sync::Mutex;
use zeroize::Zeroizing;

/// Protocol handled by this transport crate.
pub const PROTOCOL: Protocol = Protocol::Ssh;

/// Validates an SSH connection target.
pub fn validate_target(host: &str, port: u16) -> Result<()> {
    if host.trim().is_empty() || port == 0 {
        return Err(TermBaseError::invalid_input(
            "SSH target requires non-empty host and non-zero port",
        ));
    }
    Ok(())
}

/// Computes canonical OpenSSH `SHA256:<base64>` host key fingerprint over raw public key bytes.
pub fn host_key_fingerprint_sha256(public_key_wire: &[u8]) -> String {
    let sum = digest::digest(&SHA256, public_key_wire);
    format!("SHA256:{}", STANDARD_NO_PAD.encode(sum.as_ref()))
}

/// Newly generated OpenSSH Ed25519 keypair for TermBase's self-contained Keychain vault.
#[derive(Debug, Clone)]
pub struct GeneratedSshKeypair {
    /// Unencrypted OpenSSH PEM private key (`-----BEGIN OPENSSH PRIVATE KEY-----`).
    pub private_key_pem: Zeroizing<String>,
    /// Authorized-keys format public key line (`ssh-ed25519 AAAA... comment`).
    pub public_key_openssh: String,
    /// OpenSSH `SHA256:...` fingerprint of the public key wire blob.
    pub fingerprint_sha256: String,
}

fn push_ssh_bytes(out: &mut Vec<u8>, bytes: &[u8]) -> Result<()> {
    let len = u32::try_from(bytes.len()).map_err(|_| {
        TermBaseError::new(ErrorCode::InvalidInput, "SSH key field exceeds u32 length")
    })?;
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(bytes);
    Ok(())
}

/// Generates a fresh CSPRNG Ed25519 SSH keypair in standard OpenSSH PEM format.
pub fn generate_ed25519_keypair(comment: &str) -> Result<GeneratedSshKeypair> {
    let rng = SystemRandom::new();
    let mut seed = Zeroizing::new([0u8; 32]);
    rng.fill(seed.as_mut()).map_err(|_| {
        TermBaseError::new(
            ErrorCode::CryptoError,
            "CSPRNG failed generating Ed25519 seed",
        )
    })?;
    let pair = Ed25519KeyPair::from_seed_unchecked(seed.as_ref()).map_err(|_| {
        TermBaseError::new(ErrorCode::CryptoError, "failed to derive Ed25519 keypair")
    })?;
    let pub_bytes = pair.public_key().as_ref();
    if pub_bytes.len() != 32 {
        return Err(TermBaseError::new(
            ErrorCode::CryptoError,
            "unexpected Ed25519 public key length",
        ));
    }

    let mut pub_blob = Vec::with_capacity(64);
    push_ssh_bytes(&mut pub_blob, b"ssh-ed25519")?;
    push_ssh_bytes(&mut pub_blob, pub_bytes)?;

    let mut check = [0u8; 4];
    rng.fill(&mut check).map_err(|_| {
        TermBaseError::new(
            ErrorCode::CryptoError,
            "CSPRNG failed generating key checkint",
        )
    })?;

    let mut priv_section = Zeroizing::new(Vec::with_capacity(192));
    priv_section.extend_from_slice(&check);
    priv_section.extend_from_slice(&check);
    push_ssh_bytes(&mut priv_section, b"ssh-ed25519")?;
    push_ssh_bytes(&mut priv_section, pub_bytes)?;
    let mut secret_64 = Zeroizing::new([0u8; 64]);
    secret_64[..32].copy_from_slice(seed.as_ref());
    secret_64[32..].copy_from_slice(pub_bytes);
    push_ssh_bytes(&mut priv_section, secret_64.as_ref())?;
    let clean_comment = comment.trim();
    push_ssh_bytes(&mut priv_section, clean_comment.as_bytes())?;
    let mut pad_byte: u8 = 1;
    while priv_section.len() % 8 != 0 {
        priv_section.push(pad_byte);
        pad_byte = pad_byte.wrapping_add(1);
    }

    let mut wire = Zeroizing::new(Vec::with_capacity(288));
    wire.extend_from_slice(b"openssh-key-v1\0");
    push_ssh_bytes(&mut wire, b"none")?;
    push_ssh_bytes(&mut wire, b"none")?;
    push_ssh_bytes(&mut wire, b"")?;
    wire.extend_from_slice(&1u32.to_be_bytes());
    push_ssh_bytes(&mut wire, &pub_blob)?;
    push_ssh_bytes(&mut wire, &priv_section)?;

    let b64 = Zeroizing::new(STANDARD.encode(wire.as_slice()));
    let mut pem = String::with_capacity(b64.len() + 96);
    pem.push_str("-----BEGIN OPENSSH PRIVATE KEY-----\n");
    for chunk in b64.as_bytes().chunks(70) {
        if let Ok(line) = std::str::from_utf8(chunk) {
            pem.push_str(line);
            pem.push('\n');
        }
    }
    pem.push_str("-----END OPENSSH PRIVATE KEY-----\n");

    let pub_b64 = STANDARD.encode(&pub_blob);
    let public_key_openssh = if clean_comment.is_empty() {
        format!("ssh-ed25519 {pub_b64}")
    } else {
        format!("ssh-ed25519 {pub_b64} {clean_comment}")
    };
    let fingerprint_sha256 = host_key_fingerprint_sha256(&pub_blob);

    Ok(GeneratedSshKeypair {
        private_key_pem: Zeroizing::new(pem),
        public_key_openssh,
        fingerprint_sha256,
    })
}

/// Result of verifying a remote SSH server host key against pinned `known_hosts`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostKeyDecision {
    /// Host key matches the pinned fingerprint.
    Trusted,
    /// Host has never been seen before; UI must display visual TOFU confirmation prompt.
    UnknownNeedsTofu {
        /// Computed OpenSSH `SHA256:...` fingerprint.
        fingerprint: String,
    },
}

/// Strict in-memory / persistent `known_hosts` verifier that NEVER silently accepts changed keys.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct KnownHostsStore {
    pins: BTreeMap<String, String>,
}

impl KnownHostsStore {
    /// Loads pinned host keys from a `0600` JSON file (returns empty store if missing).
    pub fn load(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = fs::read(path).map_err(|e| {
            TermBaseError::new(
                ErrorCode::StorageError,
                format!("failed to read known_hosts: {e}"),
            )
        })?;
        serde_json::from_slice(&raw).map_err(|e| {
            TermBaseError::new(
                ErrorCode::StorageError,
                format!("failed to parse known_hosts: {e}"),
            )
        })
    }

    /// Saves pinned host keys atomically with mode `0600`.
    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| {
                TermBaseError::new(
                    ErrorCode::StorageError,
                    format!("failed to create known_hosts directory: {e}"),
                )
            })?;
        }
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| {
            TermBaseError::new(
                ErrorCode::StorageError,
                format!("failed to serialize known_hosts: {e}"),
            )
        })?;
        let tmp = path.with_extension("json.tmp");
        let mut f = File::create(&tmp).map_err(|e| {
            TermBaseError::new(
                ErrorCode::StorageError,
                format!("failed to create temp known_hosts: {e}"),
            )
        })?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            f.set_permissions(fs::Permissions::from_mode(0o600))
                .map_err(|e| {
                    TermBaseError::new(
                        ErrorCode::StorageError,
                        format!("failed to chmod known_hosts: {e}"),
                    )
                })?;
        }
        f.write_all(&bytes).map_err(|e| {
            TermBaseError::new(
                ErrorCode::StorageError,
                format!("failed to write known_hosts: {e}"),
            )
        })?;
        f.sync_all().map_err(|e| {
            TermBaseError::new(
                ErrorCode::StorageError,
                format!("failed to fsync known_hosts: {e}"),
            )
        })?;
        drop(f);
        #[cfg(windows)]
        {
            if path.exists() {
                let _ = fs::remove_file(path);
            }
        }
        fs::rename(&tmp, path).map_err(|e| {
            TermBaseError::new(
                ErrorCode::StorageError,
                format!("failed to replace known_hosts: {e}"),
            )
        })
    }

    /// Pins a verified fingerprint for `host:port`.
    pub fn pin(&mut self, host: &str, port: u16, fingerprint: impl Into<String>) {
        self.pins
            .insert(canonical_host_key(host, port), fingerprint.into());
    }

    /// Evaluates a presented server public key against existing pins; returns `HostKeyMismatch` on MITM change.
    pub fn verify(&self, host: &str, port: u16, public_key_wire: &[u8]) -> Result<HostKeyDecision> {
        let fp = host_key_fingerprint_sha256(public_key_wire);
        let key = canonical_host_key(host, port);
        match self.pins.get(&key) {
            None => Ok(HostKeyDecision::UnknownNeedsTofu { fingerprint: fp }),
            Some(expected) if expected == &fp => Ok(HostKeyDecision::Trusted),
            Some(expected) => Err(TermBaseError::new(
                ErrorCode::HostKeyMismatch,
                format!(
                    "REMOTE HOST IDENTIFICATION HAS CHANGED for {key}: expected {expected}, got {fp}"
                ),
            )),
        }
    }

    /// Verifies a presented server fingerprint string directly.
    pub fn verify_fingerprint(&self, host: &str, port: u16, fp: &str) -> Result<HostKeyDecision> {
        let key = canonical_host_key(host, port);
        match self.pins.get(&key) {
            None => Ok(HostKeyDecision::UnknownNeedsTofu {
                fingerprint: fp.to_owned(),
            }),
            Some(expected) if expected == fp => Ok(HostKeyDecision::Trusted),
            Some(expected) => Err(TermBaseError::new(
                ErrorCode::HostKeyMismatch,
                format!(
                    "REMOTE HOST IDENTIFICATION HAS CHANGED for {key}: expected {expected}, got {fp}"
                ),
            )),
        }
    }

    /// Removes a pinned host entry.
    pub fn remove(&mut self, host: &str, port: u16) -> bool {
        self.pins.remove(&canonical_host_key(host, port)).is_some()
    }

    /// Returns a read-only view of all pinned entries.
    pub fn entries(&self) -> &BTreeMap<String, String> {
        &self.pins
    }
}

fn canonical_host_key(host: &str, port: u16) -> String {
    if port == 22 {
        host.to_ascii_lowercase()
    } else {
        format!("[{}]:{port}", host.to_ascii_lowercase())
    }
}

/// SSH authentication method.
#[derive(Clone)]
pub enum SshAuth {
    /// Password authentication (zeroized on drop).
    Password(Zeroizing<String>),
    /// OpenSSH/PEM private key text with optional passphrase (zeroized on drop).
    PrivateKey {
        /// Private key PEM/OpenSSH content.
        pem: Zeroizing<String>,
        /// Optional key passphrase.
        passphrase: Option<Zeroizing<String>>,
    },
    /// Probe no authentication (`none`).
    None,
}

/// Configuration for connecting to an SSHv2 endpoint (with optional `ProxyJump` hop).
#[derive(Clone)]
pub struct SshConnectParams {
    /// Target hostname or IP address.
    pub host: String,
    /// Target SSH port.
    pub port: u16,
    /// Login username.
    pub username: String,
    /// Authentication credential.
    pub auth: SshAuth,
    /// Trust-on-first-use policy for previously unseen hosts (changed keys are ALWAYS rejected).
    pub accept_new_host_key: bool,
    /// Connection timeout.
    pub timeout: Duration,
}

/// Result of a non-interactive SSH command execution (`exec`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecOutput {
    /// Remote stdout text (UTF-8 lossy).
    pub stdout: String,
    /// Remote stderr text (UTF-8 lossy).
    pub stderr: String,
    /// Remote exit status code, if reported.
    pub exit_code: Option<u32>,
}

/// Internal `russh` handler enforcing TOFU `known_hosts` host-key verification.
pub struct TermBaseSshHandler {
    host: String,
    port: u16,
    known_hosts: Arc<Mutex<KnownHostsStore>>,
    accept_new: bool,
    observed_fingerprint: Arc<Mutex<Option<String>>>,
}

impl Handler for TermBaseSshHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server_public_key: &PublicKeyOrCertificate,
    ) -> std::result::Result<bool, Self::Error> {
        let pk = server_public_key.public_key();
        let fp = pk.fingerprint(russh::keys::HashAlg::Sha256).to_string();
        {
            let mut obs = self.observed_fingerprint.lock().await;
            *obs = Some(fp.clone());
        }
        let mut store = self.known_hosts.lock().await;
        match store.verify_fingerprint(&self.host, self.port, &fp) {
            Ok(HostKeyDecision::Trusted) => Ok(true),
            Ok(HostKeyDecision::UnknownNeedsTofu { fingerprint }) => {
                if self.accept_new {
                    store.pin(&self.host, self.port, fingerprint);
                    Ok(true)
                } else {
                    Ok(false)
                }
            }
            Err(_) => Ok(false),
        }
    }
}

/// Active authenticated SSHv2 session wrapper over `russh`.
pub struct SshClient {
    handle: Handle<TermBaseSshHandler>,
    fingerprint: Option<String>,
}

impl SshClient {
    /// Connects directly to an SSHv2 host and authenticates.
    pub async fn connect(
        params: SshConnectParams,
        known_hosts: Arc<Mutex<KnownHostsStore>>,
    ) -> Result<Self> {
        validate_target(&params.host, params.port)?;
        let observed = Arc::new(Mutex::new(None));
        let handler = TermBaseSshHandler {
            host: params.host.clone(),
            port: params.port,
            known_hosts,
            accept_new: params.accept_new_host_key,
            observed_fingerprint: Arc::clone(&observed),
        };
        let cfg = Arc::new(client::Config {
            inactivity_timeout: Some(params.timeout),
            keepalive_interval: Some(Duration::from_secs(30)),
            ..client::Config::default()
        });
        let addr = format!("{}:{}", params.host, params.port);
        let connect_fut = Box::pin(client::connect(cfg, addr, handler));
        let mut handle = tokio::time::timeout(params.timeout, connect_fut)
            .await
            .map_err(|_| {
                TermBaseError::new(
                    ErrorCode::TransportError,
                    format!(
                        "SSH connection timed out for {}:{}",
                        params.host, params.port
                    ),
                )
            })?
            .map_err(|e| {
                TermBaseError::new(
                    ErrorCode::TransportError,
                    format!("SSH handshake failed: {e}"),
                )
            })?;
        authenticate_handle(&mut handle, &params).await?;
        let fingerprint = observed.lock().await.clone();
        Ok(Self {
            handle,
            fingerprint,
        })
    }

    /// Connects to a destination SSHv2 host through an existing jump/bastion [`SshClient`] (`ProxyJump`).
    pub async fn connect_via_jump(
        &self,
        params: SshConnectParams,
        known_hosts: Arc<Mutex<KnownHostsStore>>,
    ) -> Result<Self> {
        validate_target(&params.host, params.port)?;
        let channel = self
            .handle
            .channel_open_direct_tcpip(params.host.clone(), u32::from(params.port), "127.0.0.1", 0)
            .await
            .map_err(|e| {
                TermBaseError::new(
                    ErrorCode::TransportError,
                    format!("ProxyJump direct-tcpip failed: {e}"),
                )
            })?;
        let observed = Arc::new(Mutex::new(None));
        let handler = TermBaseSshHandler {
            host: params.host.clone(),
            port: params.port,
            known_hosts,
            accept_new: params.accept_new_host_key,
            observed_fingerprint: Arc::clone(&observed),
        };
        let cfg = Arc::new(client::Config {
            inactivity_timeout: Some(params.timeout),
            keepalive_interval: Some(Duration::from_secs(30)),
            ..client::Config::default()
        });
        let stream = channel.into_stream();
        let mut handle = tokio::time::timeout(
            params.timeout,
            Box::pin(client::connect_stream(cfg, stream, handler)),
        )
        .await
        .map_err(|_| {
            TermBaseError::new(
                ErrorCode::TransportError,
                "ProxyJump SSH connection timed out",
            )
        })?
        .map_err(|e| {
            TermBaseError::new(
                ErrorCode::TransportError,
                format!("ProxyJump SSH handshake failed: {e}"),
            )
        })?;
        authenticate_handle(&mut handle, &params).await?;
        let fingerprint = observed.lock().await.clone();
        Ok(Self {
            handle,
            fingerprint,
        })
    }

    /// Returns the verified SHA-256 fingerprint of the remote server host key.
    pub fn host_key_fingerprint(&self) -> Option<&str> {
        self.fingerprint.as_deref()
    }

    /// Opens a raw SSH session channel (used for PTY shells or SFTP subsystem).
    pub async fn open_session_channel(&self) -> Result<russh::Channel<client::Msg>> {
        self.handle.channel_open_session().await.map_err(|e| {
            TermBaseError::new(
                ErrorCode::TransportError,
                format!("failed to open SSH session channel: {e}"),
            )
        })
    }

    /// Opens a direct-tcpip forwarded channel (used by `-L` and `-D` SOCKS5 tunnels).
    pub async fn open_direct_tcpip(
        &self,
        target_host: &str,
        target_port: u16,
        originator_host: &str,
        originator_port: u16,
    ) -> Result<russh::Channel<client::Msg>> {
        self.handle
            .channel_open_direct_tcpip(
                target_host,
                u32::from(target_port),
                originator_host,
                u32::from(originator_port),
            )
            .await
            .map_err(|e| {
                TermBaseError::new(
                    ErrorCode::TransportError,
                    format!("direct-tcpip channel open failed: {e}"),
                )
            })
    }

    /// Opens an interactive PTY shell channel with requested viewport dimensions.
    pub async fn open_pty_shell(
        &self,
        term: &str,
        cols: u32,
        rows: u32,
    ) -> Result<russh::Channel<client::Msg>> {
        let channel = self.open_session_channel().await?;
        channel
            .request_pty(false, term, cols.max(1), rows.max(1), 0, 0, &[])
            .await
            .map_err(|e| {
                TermBaseError::new(
                    ErrorCode::TransportError,
                    format!("PTY request failed: {e}"),
                )
            })?;
        channel.request_shell(false).await.map_err(|e| {
            TermBaseError::new(
                ErrorCode::TransportError,
                format!("shell request failed: {e}"),
            )
        })?;
        Ok(channel)
    }

    /// Executes a remote command and collects stdout, stderr, and exit status.
    pub async fn exec(&self, command: &str) -> Result<ExecOutput> {
        let mut channel = self.open_session_channel().await?;
        channel.exec(true, command).await.map_err(|e| {
            TermBaseError::new(ErrorCode::TransportError, format!("SSH exec failed: {e}"))
        })?;

        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut exit_code = None;
        while let Some(msg) = channel.wait().await {
            match msg {
                ChannelMsg::Data { data } => stdout.extend_from_slice(&data),
                ChannelMsg::ExtendedData { data, ext: 1 } => stderr.extend_from_slice(&data),
                ChannelMsg::ExitStatus { exit_status } => exit_code = Some(exit_status),
                ChannelMsg::Eof | ChannelMsg::Close => break,
                _ => {}
            }
        }
        Ok(ExecOutput {
            stdout: String::from_utf8_lossy(&stdout).into_owned(),
            stderr: String::from_utf8_lossy(&stderr).into_owned(),
            exit_code,
        })
    }

    /// Requests a remote port forward (`-R`).
    pub async fn request_remote_forward(&mut self, address: &str, port: u16) -> Result<u32> {
        self.handle
            .tcpip_forward(address, u32::from(port))
            .await
            .map_err(|e| {
                TermBaseError::new(
                    ErrorCode::TransportError,
                    format!("remote port forward failed: {e}"),
                )
            })
    }

    /// Disconnects the SSH session cleanly.
    pub async fn disconnect(&self) -> Result<()> {
        self.handle
            .disconnect(russh::Disconnect::ByApplication, "closed", "en")
            .await
            .map_err(|e| {
                TermBaseError::new(
                    ErrorCode::TransportError,
                    format!("SSH disconnect failed: {e}"),
                )
            })
    }
}

async fn authenticate_handle(
    handle: &mut Handle<TermBaseSshHandler>,
    params: &SshConnectParams,
) -> Result<()> {
    let res = match &params.auth {
        SshAuth::Password(pw) => handle
            .authenticate_password(params.username.clone(), pw.as_str())
            .await
            .map_err(|e| {
                TermBaseError::new(
                    ErrorCode::AuthFailed,
                    format!("SSH password auth failed: {e}"),
                )
            })?,
        SshAuth::PrivateKey { pem, passphrase } => {
            let key = decode_secret_key(pem.as_str(), passphrase.as_deref().map(String::as_str))
                .map_err(|e| {
                    TermBaseError::new(
                        ErrorCode::AuthFailed,
                        format!("failed to decode SSH key: {e}"),
                    )
                })?;
            let best_alg = handle
                .best_supported_rsa_hash()
                .await
                .ok()
                .flatten()
                .flatten();
            let pair = PrivateKeyWithHashAlg::new(Arc::new(key), best_alg);
            handle
                .authenticate_publickey(params.username.clone(), pair)
                .await
                .map_err(|e| {
                    TermBaseError::new(
                        ErrorCode::AuthFailed,
                        format!("SSH publickey auth failed: {e}"),
                    )
                })?
        }
        SshAuth::None => handle
            .authenticate_none(params.username.clone())
            .await
            .map_err(|e| {
                TermBaseError::new(ErrorCode::AuthFailed, format!("SSH none auth failed: {e}"))
            })?,
    };
    match res {
        AuthResult::Success => Ok(()),
        AuthResult::Failure { .. } => Err(TermBaseError::new(
            ErrorCode::AuthFailed,
            "SSH authentication rejected by server",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_hosts_blocks_changed_host_key_loudly() {
        let mut store = KnownHostsStore::default();
        let fp = host_key_fingerprint_sha256(b"ssh-ed25519-key-v1");
        assert_eq!(
            store
                .verify("prod-api-01", 22, b"ssh-ed25519-key-v1")
                .unwrap(),
            HostKeyDecision::UnknownNeedsTofu {
                fingerprint: fp.clone()
            }
        );
        store.pin("prod-api-01", 22, fp);
        assert_eq!(
            store
                .verify("prod-api-01", 22, b"ssh-ed25519-key-v1")
                .unwrap(),
            HostKeyDecision::Trusted
        );
        let err = store
            .verify("prod-api-01", 22, b"mitm-attacker-key")
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::HostKeyMismatch);
    }

    #[test]
    fn generated_ed25519_keypair_decodes_cleanly_in_russh() {
        let kp = generate_ed25519_keypair("ops@termbase").unwrap();
        assert!(kp.private_key_pem.contains("BEGIN OPENSSH PRIVATE KEY"));
        assert!(kp.public_key_openssh.starts_with("ssh-ed25519 "));
        assert!(kp.public_key_openssh.ends_with(" ops@termbase"));
        assert!(kp.fingerprint_sha256.starts_with("SHA256:"));
        let decoded = decode_secret_key(kp.private_key_pem.as_str(), None).unwrap();
        assert!(decoded.public_key().to_bytes().unwrap().len() >= 32);
    }
}
