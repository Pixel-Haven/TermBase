//! Clean-room MS-CSSP (CredSSP v6) + MS-NLMP (NTLMv2) + RFC 5929 (`tls-server-end-point`)
//! client for `tb-rdp`.
//!
//! Addresses key Windows 10/11 interoperability gaps in upstream `ironrdp-connector`/`sspi`:
//! - Computes and sends RFC 5929 `tls-server-end-point` `MsvAvChannelBindings` (EPA/CBT)
//! - Appends `MsvAvTargetName` (`TERMSRV/<host>`) into `NTLMv2_CLIENT_CHALLENGE.TargetInfo`
//! - Preserves raw server `TargetInfo` AV pairs verbatim (avoiding truncation of Windows 11
//!   Build 26200+ 80-byte `MsvAvSingleHost` blocks)
//! - Sends `Z(24)` for `LmChallengeResponse` whenever `MsvAvTimestamp` is present per MS-NLMP 3.1.5.1.2
//! - Captures non-secret `NTLM_CHALLENGE` wire diagnostics (`TargetName`, OS version,
//!   `NegotiateFlags`, AV pair summary, CBT hash algorithm) without ever logging credentials

use std::fmt::Write as _;
use std::time::{SystemTime, UNIX_EPOCH};

use aws_lc_rs::digest::{SHA256, SHA384, SHA512, digest};
use hmac::{Hmac, KeyInit as _, Mac as _};
use md4::{Digest as _, Md4};
use md5::Md5;
use rand::RngCore as _;
use sspi::credssp::{CredSspMode, EarlyUserAuthResult, TsRequest, write_ts_credentials};
use sspi::{AuthIdentityBuffers, CredentialsBuffers};
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};
use x509_cert::Certificate;
use x509_cert::der::Encode as _;
use zeroize::Zeroizing;

/// `NTLMSSP\0` 8-byte signature.
const NTLM_SIGNATURE: &[u8; 8] = b"NTLMSSP\0";

/// Windows 10/11 NTLMSSP version block (10.0.19041, NTLMSSP revision 15).
const CLIENT_NTLM_VERSION: [u8; 8] = [0x0A, 0x00, 0x63, 0x45, 0x00, 0x00, 0x00, 0x0F];

/// MS-CSSP client-to-server SHA-256 public key binding magic string (with trailing NUL).
const CLIENT_SERVER_HASH_MAGIC: &[u8; 38] = b"CredSSP Client-To-Server Binding Hash\0";
/// MS-CSSP server-to-client SHA-256 public key binding magic string (with trailing NUL).
const SERVER_CLIENT_HASH_MAGIC: &[u8; 38] = b"CredSSP Server-To-Client Binding Hash\0";

/// MS-NLMP signing & sealing magic constants (with trailing NUL).
const CLIENT_SIGN_MAGIC: &[u8] = b"session key to client-to-server signing key magic constant\0";
const SERVER_SIGN_MAGIC: &[u8] = b"session key to server-to-client signing key magic constant\0";
const CLIENT_SEAL_MAGIC: &[u8] = b"session key to client-to-server sealing key magic constant\0";
const SERVER_SEAL_MAGIC: &[u8] = b"session key to server-to-client sealing key magic constant\0";

/// MS-NLMP `NegotiateFlags` bits.
const FLAG_UNICODE: u32 = 0x0000_0001;
const FLAG_REQUEST_TARGET: u32 = 0x0000_0004;
const FLAG_SIGN: u32 = 0x0000_0010;
const FLAG_SEAL: u32 = 0x0000_0020;
const FLAG_NTLM: u32 = 0x0000_0200;
const FLAG_DOMAIN_SUPPLIED: u32 = 0x0000_1000;
const FLAG_WORKSTATION_SUPPLIED: u32 = 0x0000_2000;
const FLAG_ALWAYS_SIGN: u32 = 0x0000_8000;
const FLAG_EXTENDED_SESSION_SECURITY: u32 = 0x0008_0000;
const FLAG_TARGET_INFO: u32 = 0x0080_0000;
const FLAG_VERSION: u32 = 0x0200_0000;
const FLAG_128: u32 = 0x2000_0000;
const FLAG_KEY_EXCH: u32 = 0x4000_0000;
const FLAG_56: u32 = 0x8000_0000;

/// MS-NLMP `AV_PAIR` IDs.
const AV_EOL: u16 = 0;
const AV_NB_COMPUTER_NAME: u16 = 1;
const AV_NB_DOMAIN_NAME: u16 = 2;
const AV_DNS_COMPUTER_NAME: u16 = 3;
const AV_DNS_DOMAIN_NAME: u16 = 4;
const AV_DNS_TREE_NAME: u16 = 5;
const AV_FLAGS: u16 = 6;
const AV_TIMESTAMP: u16 = 7;
const AV_SINGLE_HOST: u16 = 8;
const AV_TARGET_NAME: u16 = 9;
const AV_CHANNEL_BINDINGS: u16 = 10;

/// `MsvAvFlags` bit indicating a MIC is provided in `AUTHENTICATE_MESSAGE`.
const MSV_AV_FLAGS_MIC_PROVIDED: u32 = 0x0000_0002;

/// DER-encoded OID `1.3.6.1.5.5.2` (SPNEGO).
const OID_SPNEGO: &[u8] = &[0x06, 0x06, 0x2B, 0x06, 0x01, 0x05, 0x05, 0x02];
/// DER-encoded `SEQUENCE { OID 1.3.6.1.4.1.311.2.2.10 (NTLMSSP) }` (`MechTypeList` for SPNEGO).
const DER_MECH_LIST_NTLM: &[u8] = &[
    0x30, 0x0C, 0x06, 0x0A, 0x2B, 0x06, 0x01, 0x04, 0x01, 0x82, 0x37, 0x02, 0x02, 0x0A,
];

/// Max CredSSP `TSRequest` size we will accept from a peer (256 KiB).
const MAX_TS_REQUEST_BYTES: usize = 256 * 1024;

/// RFC 5929 `tls-server-end-point` channel binding material derived from the server TLS leaf cert.
#[derive(Debug, Clone)]
pub struct TlsChannelBinding {
    /// Name of the hash algorithm used over the leaf certificate DER (`sha256`/`sha384`/`sha512`).
    pub hash_name: &'static str,
    /// 16-byte `MD5(gss_channel_bindings_struct)` written into `MsvAvChannelBindings`.
    pub md5_hash: [u8; 16],
}

/// Parameters controlling a single CredSSP/NTLMv2 handshake attempt.
#[derive(Clone)]
#[allow(clippy::struct_excessive_bools)]
pub struct CredsspNtlmParams<'a> {
    /// Target host or IP used to construct `TERMSRV/<host>`.
    pub target_host: &'a str,
    /// Logon username (e.g. `mhdnashath@hotmail.com` or `alice`).
    pub username: &'a str,
    /// Optional explicit NTLM domain (e.g. `MicrosoftAccount`, `MICROSOFTACCOUNT`, or `None`).
    pub domain: Option<&'a str>,
    /// If true and `domain` is `None`, dynamically adopt the server's `MsvAvNbDomainName`
    /// (or `MsvAvNbComputerName`) from `CHALLENGE_MESSAGE`.
    pub use_server_domain: bool,
    /// Plaintext password (never logged).
    pub password: &'a str,
    /// SubjectPublicKey bit-string extracted from the server TLS leaf certificate.
    pub server_public_key: &'a [u8],
    /// Optional RFC 5929 `tls-server-end-point` channel binding hash.
    pub channel_binding: Option<&'a TlsChannelBinding>,
    /// Whether to append `MsvAvTargetName` (`TERMSRV/<host>`) into `TargetInfo`.
    pub include_target_name: bool,
    /// Whether to wrap NTLM messages in SPNEGO `NegTokenInit`/`NegTokenResp` (RFC 4178).
    pub use_spnego: bool,
    /// Whether `HYBRID_EX` was negotiated (server sends 4-byte `EarlyUserAuthResult` PDU).
    pub expect_early_user_auth: bool,
}

/// Non-secret wire diagnostics captured during a CredSSP/NTLMv2 handshake.
#[derive(Debug, Clone, Default)]
pub struct CredsspWireDiagnostics {
    /// Peer CredSSP version advertised in the server's first `TSRequest`.
    pub peer_credssp_version: Option<u32>,
    /// Server `TargetName` string from `CHALLENGE_MESSAGE`.
    pub server_target_name: Option<String>,
    /// Server `NegotiateFlags` from `CHALLENGE_MESSAGE`.
    pub server_flags: Option<u32>,
    /// Server OS version string (`major.minor.build rev N`) if present.
    pub server_version: Option<String>,
    /// Server `MsvAvNbDomainName` from `TargetInfo` (if present).
    pub server_nb_domain: Option<String>,
    /// Server `MsvAvNbComputerName` from `TargetInfo` (if present).
    pub server_nb_computer: Option<String>,
    /// Server `MsvAvDnsComputerName` from `TargetInfo` (if present).
    pub server_dns_computer: Option<String>,
    /// Concise summary of all AV pairs sent in `CHALLENGE_MESSAGE.TargetInfo`.
    pub av_summary: Vec<String>,
    /// RFC 5929 CBT hash name applied (`sha256`/`sha384`/`sha512`), or `none`.
    pub cbt_hash: &'static str,
}

impl CredsspWireDiagnostics {
    /// Formats a single compact, non-secret diagnostic summary line suitable for error display.
    pub fn format_summary(&self) -> Option<String> {
        let mut parts = Vec::new();
        if let Some(v) = self.peer_credssp_version {
            parts.push(format!("credssp_v={v}"));
        }
        if let Some(target) = &self.server_target_name {
            parts.push(format!("target=\"{target}\""));
        }
        if let Some(ver) = &self.server_version {
            parts.push(format!("os={ver}"));
        }
        if let Some(flags) = self.server_flags {
            parts.push(format!("flags=0x{flags:08x}"));
        }
        if !self.av_summary.is_empty() {
            parts.push(format!("av=[{}]", self.av_summary.join(", ")));
        }
        if !self.cbt_hash.is_empty() {
            parts.push(format!("cbt={}", self.cbt_hash));
        }
        if parts.is_empty() {
            None
        } else {
            Some(parts.join(", "))
        }
    }
}

/// Computes RFC 5929 §4.1 `tls-server-end-point` channel binding MD5 hash for a TLS leaf cert.
pub fn compute_tls_server_end_point_cbt(cert: &Certificate) -> Result<TlsChannelBinding, String> {
    let der = cert
        .to_der()
        .map_err(|e| format!("failed to encode server certificate to DER for CBT: {e}"))?;
    let oid = cert.signature_algorithm().oid.to_string();
    let params_der = cert
        .signature_algorithm()
        .parameters
        .as_ref()
        .and_then(|p| p.to_der().ok())
        .unwrap_or_default();
    let (hash_name, cert_digest) = compute_rfc5929_cert_hash(&der, &oid, &params_der);
    let md5_hash = compute_gss_channel_bindings_md5(&cert_digest);
    Ok(TlsChannelBinding {
        hash_name,
        md5_hash,
    })
}

/// Selects the RFC 5929 §4.1 hash algorithm from a certificate signature OID and hashes `cert_der`.
fn compute_rfc5929_cert_hash(
    cert_der: &[u8],
    sig_oid: &str,
    sig_params_der: &[u8],
) -> (&'static str, Vec<u8>) {
    // SHA-384 OID DER bytes (`2.16.840.1.101.3.4.2.2`) for RSASSA-PSS parameter inspection.
    const OID_SHA384_DER: &[u8] = &[
        0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x02,
    ];
    // SHA-512 OID DER bytes (`2.16.840.1.101.3.4.2.3`) for RSASSA-PSS parameter inspection.
    const OID_SHA512_DER: &[u8] = &[
        0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x03,
    ];

    let is_sha384 = sig_oid == "1.2.840.113549.1.1.12"
        || sig_oid == "1.2.840.10045.4.3.3"
        || (sig_oid == "1.2.840.113549.1.1.10"
            && sig_params_der
                .windows(OID_SHA384_DER.len())
                .any(|w| w == OID_SHA384_DER));
    if is_sha384 {
        return ("sha384", digest(&SHA384, cert_der).as_ref().to_vec());
    }

    let is_sha512 = sig_oid == "1.2.840.113549.1.1.13"
        || sig_oid == "1.2.840.10045.4.3.4"
        || (sig_oid == "1.2.840.113549.1.1.10"
            && sig_params_der
                .windows(OID_SHA512_DER.len())
                .any(|w| w == OID_SHA512_DER));
    if is_sha512 {
        return ("sha512", digest(&SHA512, cert_der).as_ref().to_vec());
    }

    // RFC 5929 §4.1: MD5, SHA-1, SHA-256, and unspecified signature algorithms use SHA-256.
    ("sha256", digest(&SHA256, cert_der).as_ref().to_vec())
}

/// Computes `MD5(gss_channel_bindings_struct)` over `tls-server-end-point:<cert_hash>`.
fn compute_gss_channel_bindings_md5(cert_hash: &[u8]) -> [u8; 16] {
    let mut app_data = Vec::with_capacity(21 + cert_hash.len());
    app_data.extend_from_slice(b"tls-server-end-point:");
    app_data.extend_from_slice(cert_hash);

    let mut md5 = Md5::new();
    // initiator_addrtype (0), initiator_length (0), acceptor_addrtype (0), acceptor_length (0)
    md5.update([0u8; 16]);
    let app_len = u32::try_from(app_data.len()).unwrap_or(u32::MAX);
    md5.update(app_len.to_le_bytes());
    md5.update(&app_data);
    let out = md5.finalize();
    let mut arr = [0u8; 16];
    arr.copy_from_slice(&out);
    arr
}

/// Executes a full MS-CSSP (CredSSP v6) + NTLMv2 handshake directly over `stream`.
///
/// Returns `Ok(diagnostics)` once authentication, server `pubKeyAuth` verification,
/// `TSCredentials` delegation, and (when `HYBRID_EX`) `EarlyUserAuthResult` all succeed.
/// On failure, returns `(error_message, diagnostics)` where `diagnostics` contains any
/// non-secret `NTLM_CHALLENGE` metadata observed before failure.
#[allow(clippy::too_many_lines)]
pub async fn perform_credssp_ntlm<S>(
    stream: &mut S,
    params: &CredsspNtlmParams<'_>,
) -> Result<CredsspWireDiagnostics, Box<(String, CredsspWireDiagnostics)>>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let mut diag = CredsspWireDiagnostics {
        cbt_hash: params.channel_binding.map_or("none", |c| c.hash_name),
        ..CredsspWireDiagnostics::default()
    };

    // 1. Send TSRequest #1 with NTLM NEGOTIATE (raw or SPNEGO-wrapped).
    let type1 = build_negotiate_message();
    let initial_token = if params.use_spnego {
        encode_spnego_neg_token_init(&type1)
    } else {
        type1.clone()
    };
    let req1 = TsRequest {
        version: 6,
        nego_tokens: Some(initial_token),
        auth_info: None,
        pub_key_auth: None,
        error_code: None,
        client_nonce: None,
    };
    write_ts_request(stream, &req1)
        .await
        .map_err(|e| Box::new((format!("CredSSP send negotiate failed: {e}"), diag.clone())))?;

    // 2. Read TSRequest #2 containing NTLM CHALLENGE.
    let resp1 = read_ts_request(stream)
        .await
        .map_err(|e| Box::new((format!("CredSSP read challenge failed: {e}"), diag.clone())))?;
    diag.peer_credssp_version = Some(resp1.version);
    if let Err(e) = resp1.check_error() {
        return Err(Box::new((
            format!("CredSSP server returned error on challenge: {e}"),
            diag,
        )));
    }
    let peer_version = resp1.version;
    let raw_challenge_token = resp1.nego_tokens.ok_or_else(|| {
        Box::new((
            "CredSSP server response missing NTLM challenge token".to_owned(),
            diag.clone(),
        ))
    })?;
    let type2 = if params.use_spnego {
        extract_ntlm_from_spnego_resp(&raw_challenge_token)
            .map_err(|e| Box::new((format!("SPNEGO challenge decode failed: {e}"), diag.clone())))?
    } else {
        raw_challenge_token
    };

    let challenge = parse_challenge_message(&type2, &mut diag)
        .map_err(|e| Box::new((format!("NTLM challenge parse failed: {e}"), diag.clone())))?;

    // Resolve effective domain (explicit, server-advertised, or empty for UPN).
    let effective_domain: String = if let Some(explicit) = params.domain {
        explicit.to_owned()
    } else if params.use_server_domain {
        diag.server_nb_domain
            .clone()
            .or_else(|| diag.server_nb_computer.clone())
            .unwrap_or_default()
    } else {
        String::new()
    };

    // 3. Build NTLM AUTHENTICATE (Type 3) with raw TargetInfo + CBT + TargetName + MIC.
    let auth_out = build_authenticate_message(
        &type1,
        &type2,
        &challenge,
        params.username,
        &effective_domain,
        params.password,
        params.target_host,
        params.channel_binding,
        params.include_target_name,
    )
    .map_err(|e| Box::new((format!("NTLM authenticate build failed: {e}"), diag.clone())))?;

    let mut sec_ctx = auth_out.sec_ctx;
    let auth_token = if params.use_spnego {
        let mic = sec_ctx.compute_spnego_mech_list_mic(DER_MECH_LIST_NTLM);
        encode_spnego_neg_token_resp(&auth_out.message, Some(&mic))
    } else {
        auth_out.message
    };

    // 4. Encrypt client-to-server pubKeyAuth binding hash.
    let mut client_nonce = [0u8; 32];
    rand::rng().fill_bytes(&mut client_nonce);
    let pub_key_auth_client = if peer_version >= 5 {
        let hash = compute_credssp_binding_hash(
            CLIENT_SERVER_HASH_MAGIC,
            &client_nonce,
            params.server_public_key,
        );
        sec_ctx.seal(&hash)
    } else {
        sec_ctx.seal(params.server_public_key)
    };

    let req2 = TsRequest {
        version: 6,
        nego_tokens: Some(auth_token),
        auth_info: None,
        pub_key_auth: Some(pub_key_auth_client),
        error_code: None,
        client_nonce: (peer_version >= 5).then_some(client_nonce),
    };
    write_ts_request(stream, &req2).await.map_err(|e| {
        Box::new((
            format!("CredSSP send authenticate failed: {e}"),
            diag.clone(),
        ))
    })?;

    // 5. Read TSRequest #3: check NTSTATUS error, verify server pubKeyAuth.
    let resp2 = read_ts_request(stream)
        .await
        .map_err(|e| Box::new((format!("CredSSP read auth reply failed: {e}"), diag.clone())))?;
    if let Err(e) = resp2.check_error() {
        return Err(Box::new((format!("[CredSSP] {e}"), diag)));
    }
    // If SPNEGO server included a completion mechListMIC, verify it (advances recv_seq,
    // preserves recv_rc4 per MS-SPNG 3.3.5.1). If the server generated its SPNEGO
    // mechListMIC (consuming seq=0) and omitted nego_tokens alongside pubKeyAuth
    // (MS-CSSP optimization when client piggybacks pubKeyAuth on Type 3), align recv_seq.
    let mut spnego_consumed_srv_seq = false;
    if params.use_spnego
        && let Some(ref srv_nego) = resp2.nego_tokens
        && let Some(srv_mic) = extract_spnego_mech_list_mic(srv_nego)
    {
        sec_ctx
            .verify_spnego_mech_list_mic(&srv_mic, DER_MECH_LIST_NTLM)
            .map_err(|e| {
                Box::new((
                    format!("[CredSSP] SPNEGO server mechListMIC invalid: {e}"),
                    diag.clone(),
                ))
            })?;
        spnego_consumed_srv_seq = true;
    }
    let server_pub_key_auth = resp2.pub_key_auth.ok_or_else(|| {
        Box::new((
            "[CredSSP] server response missing pubKeyAuth binding".to_owned(),
            diag.clone(),
        ))
    })?;
    if params.use_spnego
        && !spnego_consumed_srv_seq
        && server_pub_key_auth.len() >= 16
        && u32::from_le_bytes([
            server_pub_key_auth[12],
            server_pub_key_auth[13],
            server_pub_key_auth[14],
            server_pub_key_auth[15],
        ]) == 1
    {
        sec_ctx.advance_recv_seq_for_omitted_spnego_mic();
    }
    let decrypted_pub = sec_ctx.unseal(&server_pub_key_auth).map_err(|e| {
        Box::new((
            format!("[CredSSP] pubKeyAuth decrypt failed: {e}"),
            diag.clone(),
        ))
    })?;

    if peer_version >= 5 {
        let expected = compute_credssp_binding_hash(
            SERVER_CLIENT_HASH_MAGIC,
            &client_nonce,
            params.server_public_key,
        );
        if decrypted_pub.as_slice() != expected.as_slice() {
            return Err(Box::new((
                "[CredSSP] server pubKeyAuth binding hash mismatch".to_owned(),
                diag,
            )));
        }
    } else {
        let mut decremented = decrypted_pub;
        integer_decrement_le(&mut decremented);
        if decremented.as_slice() != params.server_public_key {
            return Err(Box::new((
                "[CredSSP] server pubKeyAuth echo verification failed".to_owned(),
                diag,
            )));
        }
    }

    // 6. Encrypt and send TSCredentials (TSPasswordCreds).
    let cred_buffers = CredentialsBuffers::AuthIdentity(AuthIdentityBuffers::from_utf8(
        params.username,
        &effective_domain,
        params.password,
    ));
    let ts_creds_plain = Zeroizing::new(
        write_ts_credentials(&cred_buffers, CredSspMode::WithCredentials).map_err(|e| {
            Box::new((
                format!("[CredSSP] encode TSCredentials failed: {e}"),
                diag.clone(),
            ))
        })?,
    );
    let auth_info = sec_ctx.seal(&ts_creds_plain);
    let req3 = TsRequest {
        version: 6,
        nego_tokens: None,
        auth_info: Some(auth_info),
        pub_key_auth: None,
        error_code: None,
        client_nonce: None,
    };
    write_ts_request(stream, &req3).await.map_err(|e| {
        Box::new((
            format!("[CredSSP] send TSCredentials failed: {e}"),
            diag.clone(),
        ))
    })?;

    // 7. If HYBRID_EX was negotiated, read and verify 4-byte EarlyUserAuthResult PDU.
    if params.expect_early_user_auth {
        let mut euar_buf = [0u8; 4];
        stream.read_exact(&mut euar_buf).await.map_err(|e| {
            Box::new((
                format!("[CredSSP] read EarlyUserAuthResult failed: {e}"),
                diag.clone(),
            ))
        })?;
        let euar = EarlyUserAuthResult::from_buffer(&euar_buf[..]).map_err(|e| {
            Box::new((
                format!("[CredSSP] invalid EarlyUserAuthResult PDU: {e}"),
                diag.clone(),
            ))
        })?;
        if !matches!(euar, EarlyUserAuthResult::Success) {
            return Err(Box::new((
                "[CredSSP] EarlyUserAuthResult: AccessDenied (user not authorized for Remote Desktop)"
                    .to_owned(),
                diag,
            )));
        }
    }

    Ok(diag)
}

async fn write_ts_request<S: AsyncWrite + Unpin>(
    stream: &mut S,
    req: &TsRequest,
) -> Result<(), String> {
    let mut buf = Vec::with_capacity(512);
    req.encode_ts_request(&mut buf)
        .map_err(|e| format!("encode TSRequest: {e}"))?;
    stream
        .write_all(&buf)
        .await
        .map_err(|e| format!("write TSRequest: {e}"))?;
    stream
        .flush()
        .await
        .map_err(|e| format!("flush TSRequest: {e}"))?;
    Ok(())
}

async fn read_ts_request<S: AsyncRead + Unpin>(stream: &mut S) -> Result<TsRequest, String> {
    let mut header = Vec::with_capacity(16);
    let total_len = loop {
        if header.len() >= 16 {
            return Err("invalid ASN.1 DER length prefix in TSRequest".to_owned());
        }
        let mut byte = [0u8; 1];
        stream
            .read_exact(&mut byte)
            .await
            .map_err(|e| format!("read TSRequest header: {e}"))?;
        header.push(byte[0]);
        match TsRequest::read_length(&header[..]) {
            Ok(len) => break len,
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => {}
            Err(e) => return Err(format!("invalid TSRequest framing: {e}")),
        }
    };
    if total_len < header.len() || total_len > MAX_TS_REQUEST_BYTES {
        return Err(format!("TSRequest length out of bounds: {total_len}"));
    }
    let mut full = vec![0u8; total_len];
    full[..header.len()].copy_from_slice(&header);
    stream
        .read_exact(&mut full[header.len()..])
        .await
        .map_err(|e| format!("read TSRequest body: {e}"))?;
    TsRequest::from_buffer(&full).map_err(|e| format!("decode TSRequest: {e}"))
}

fn compute_credssp_binding_hash(magic: &[u8], client_nonce: &[u8; 32], pub_key: &[u8]) -> [u8; 32] {
    let mut data = Vec::with_capacity(magic.len() + client_nonce.len() + pub_key.len());
    data.extend_from_slice(magic);
    data.extend_from_slice(client_nonce);
    data.extend_from_slice(pub_key);
    let d = digest(&SHA256, &data);
    let mut out = [0u8; 32];
    out.copy_from_slice(d.as_ref());
    out
}

fn integer_decrement_le(buf: &mut [u8]) {
    for b in buf.iter_mut() {
        let (v, underflow) = b.overflowing_sub(1);
        *b = v;
        if !underflow {
            break;
        }
    }
}

/// Builds an MS-NLMP Type 1 `NEGOTIATE_MESSAGE` (40 bytes including `Version`).
fn build_negotiate_message() -> Vec<u8> {
    let flags = FLAG_UNICODE
        | FLAG_REQUEST_TARGET
        | FLAG_SIGN
        | FLAG_SEAL
        | FLAG_NTLM
        | FLAG_ALWAYS_SIGN
        | FLAG_EXTENDED_SESSION_SECURITY
        | FLAG_TARGET_INFO
        | FLAG_VERSION
        | FLAG_128
        | FLAG_KEY_EXCH
        | FLAG_56;

    let mut out = Vec::with_capacity(40);
    out.extend_from_slice(NTLM_SIGNATURE);
    out.extend_from_slice(&1u32.to_le_bytes()); // MessageType = 1
    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&[0u8; 8]); // DomainNameFields (0, 0, 0)
    out.extend_from_slice(&[0u8; 8]); // WorkstationFields (0, 0, 0)
    out.extend_from_slice(&CLIENT_NTLM_VERSION);
    out
}

/// Parsed fields of a server `CHALLENGE_MESSAGE` (Type 2).
struct ParsedChallenge {
    server_flags: u32,
    server_challenge: [u8; 8],
    raw_av_pairs: Vec<(u16, Vec<u8>)>,
    timestamp: Option<u64>,
}

/// Parses an MS-NLMP Type 2 `CHALLENGE_MESSAGE` without truncating or discarding any AV pair bytes.
#[allow(clippy::too_many_lines)]
fn parse_challenge_message(
    raw: &[u8],
    diag: &mut CredsspWireDiagnostics,
) -> Result<ParsedChallenge, String> {
    if raw.len() < 32 {
        return Err(format!("challenge message too short ({} bytes)", raw.len()));
    }
    if &raw[0..8] != NTLM_SIGNATURE {
        return Err("missing NTLMSSP signature in challenge".to_owned());
    }
    let msg_type = u32::from_le_bytes([raw[8], raw[9], raw[10], raw[11]]);
    if msg_type != 2 {
        return Err(format!(
            "expected NTLM Type 2 challenge, got Type {msg_type}"
        ));
    }

    let target_len = usize::from(u16::from_le_bytes([raw[12], raw[13]]));
    let target_off = usize::try_from(u32::from_le_bytes([raw[16], raw[17], raw[18], raw[19]]))
        .unwrap_or(usize::MAX);
    let server_flags = u32::from_le_bytes([raw[20], raw[21], raw[22], raw[23]]);
    diag.server_flags = Some(server_flags);

    let mut server_challenge = [0u8; 8];
    server_challenge.copy_from_slice(&raw[24..32]);

    if target_len > 0 && target_off.saturating_add(target_len) <= raw.len() {
        let target_bytes = &raw[target_off..target_off + target_len];
        let name = if (server_flags & FLAG_UNICODE) != 0 {
            decode_utf16le(target_bytes)
        } else {
            String::from_utf8_lossy(target_bytes).into_owned()
        };
        if !name.is_empty() {
            diag.server_target_name = Some(name);
        }
    }

    if (server_flags & FLAG_VERSION) != 0 && raw.len() >= 56 {
        let major = raw[48];
        let minor = raw[49];
        let build = u16::from_le_bytes([raw[50], raw[51]]);
        let rev = raw[55];
        diag.server_version = Some(format!("{major}.{minor}.{build} (rev {rev})"));
    }

    let mut raw_av_pairs = Vec::new();
    let mut timestamp = None;

    if (server_flags & FLAG_TARGET_INFO) != 0 && raw.len() >= 48 {
        let ti_len = usize::from(u16::from_le_bytes([raw[40], raw[41]]));
        let ti_off = usize::try_from(u32::from_le_bytes([raw[44], raw[45], raw[46], raw[47]]))
            .unwrap_or(usize::MAX);
        if ti_len > 0 && ti_off.saturating_add(ti_len) <= raw.len() {
            let ti = &raw[ti_off..ti_off + ti_len];
            let mut pos = 0usize;
            while pos + 4 <= ti.len() {
                let av_id = u16::from_le_bytes([ti[pos], ti[pos + 1]]);
                let av_len = usize::from(u16::from_le_bytes([ti[pos + 2], ti[pos + 3]]));
                pos += 4;
                if av_id == AV_EOL {
                    break;
                }
                if pos + av_len > ti.len() {
                    return Err("truncated AV_PAIR inside server TargetInfo".to_owned());
                }
                let val = ti[pos..pos + av_len].to_vec();
                pos += av_len;

                match av_id {
                    AV_NB_COMPUTER_NAME => {
                        let s = decode_utf16le(&val);
                        diag.av_summary.push(format!("NbComputer=\"{s}\""));
                        diag.server_nb_computer = Some(s);
                    }
                    AV_NB_DOMAIN_NAME => {
                        let s = decode_utf16le(&val);
                        diag.av_summary.push(format!("NbDomain=\"{s}\""));
                        diag.server_nb_domain = Some(s);
                    }
                    AV_DNS_COMPUTER_NAME => {
                        let s = decode_utf16le(&val);
                        diag.av_summary.push(format!("DnsComputer=\"{s}\""));
                        diag.server_dns_computer = Some(s);
                    }
                    AV_DNS_DOMAIN_NAME => {
                        let s = decode_utf16le(&val);
                        diag.av_summary.push(format!("DnsDomain=\"{s}\""));
                    }
                    AV_DNS_TREE_NAME => {
                        let s = decode_utf16le(&val);
                        diag.av_summary.push(format!("DnsTree=\"{s}\""));
                    }
                    AV_FLAGS if val.len() == 4 => {
                        let f = u32::from_le_bytes([val[0], val[1], val[2], val[3]]);
                        diag.av_summary.push(format!("Flags=0x{f:x}"));
                    }
                    AV_TIMESTAMP if val.len() == 8 => {
                        let ts = u64::from_le_bytes([
                            val[0], val[1], val[2], val[3], val[4], val[5], val[6], val[7],
                        ]);
                        timestamp = Some(ts);
                        diag.av_summary.push("Timestamp=yes".to_owned());
                    }
                    AV_SINGLE_HOST => {
                        diag.av_summary.push(format!("SingleHost={}B", val.len()));
                    }
                    AV_TARGET_NAME => {
                        let s = decode_utf16le(&val);
                        diag.av_summary.push(format!("TargetName=\"{s}\""));
                    }
                    AV_CHANNEL_BINDINGS => {
                        diag.av_summary
                            .push(format!("ChannelBindings={}B", val.len()));
                    }
                    other => {
                        diag.av_summary.push(format!("Av({other})={}B", val.len()));
                    }
                }
                raw_av_pairs.push((av_id, val));
            }
        }
    }

    Ok(ParsedChallenge {
        server_flags,
        server_challenge,
        raw_av_pairs,
        timestamp,
    })
}

struct AuthenticateBuildResult {
    message: Vec<u8>,
    sec_ctx: NtlmSessionSecurity,
}

/// Builds `NTLMv2_CLIENT_CHALLENGE.TargetInfo` preserving all server AV pairs verbatim.
pub(crate) fn build_client_target_info(
    server_av_pairs: &[(u16, Vec<u8>)],
    target_host: &str,
    channel_binding: Option<&TlsChannelBinding>,
    include_target_name: bool,
) -> Vec<u8> {
    let mut out = Vec::with_capacity(256);
    let mut saw_flags = false;
    let mut saw_target_name = false;
    let mut saw_cbt = false;

    for (av_id, raw_val) in server_av_pairs {
        match *av_id {
            AV_EOL => {}
            AV_FLAGS if raw_val.len() == 4 => {
                saw_flags = true;
                let existing = u32::from_le_bytes([raw_val[0], raw_val[1], raw_val[2], raw_val[3]]);
                let updated = existing | MSV_AV_FLAGS_MIC_PROVIDED;
                write_av_pair(&mut out, AV_FLAGS, &updated.to_le_bytes());
            }
            AV_TARGET_NAME => {
                saw_target_name = true;
                write_av_pair(&mut out, AV_TARGET_NAME, raw_val);
            }
            AV_CHANNEL_BINDINGS => {
                saw_cbt = true;
                if let Some(cbt) = channel_binding {
                    write_av_pair(&mut out, AV_CHANNEL_BINDINGS, &cbt.md5_hash);
                } else {
                    write_av_pair(&mut out, AV_CHANNEL_BINDINGS, raw_val);
                }
            }
            other => {
                // Verbatim copy: preserves 80-byte Win11 MsvAvSingleHost and any future AV pairs.
                write_av_pair(&mut out, other, raw_val);
            }
        }
    }

    if !saw_flags {
        write_av_pair(&mut out, AV_FLAGS, &MSV_AV_FLAGS_MIC_PROVIDED.to_le_bytes());
    }
    if include_target_name && !saw_target_name && !target_host.is_empty() {
        let spn = format!("TERMSRV/{target_host}");
        write_av_pair(&mut out, AV_TARGET_NAME, &encode_utf16le(&spn));
    }
    if !saw_cbt && let Some(cbt) = channel_binding {
        write_av_pair(&mut out, AV_CHANNEL_BINDINGS, &cbt.md5_hash);
    }

    // Terminate AV_PAIR list with MsvAvEOL (4 zero bytes).
    write_av_pair(&mut out, AV_EOL, &[]);
    out
}

fn write_av_pair(out: &mut Vec<u8>, av_id: u16, val: &[u8]) {
    let len = u16::try_from(val.len()).unwrap_or(u16::MAX);
    out.extend_from_slice(&av_id.to_le_bytes());
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&val[..usize::from(len)]);
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn build_authenticate_message(
    type1: &[u8],
    type2: &[u8],
    challenge: &ParsedChallenge,
    username: &str,
    domain: &str,
    password: &str,
    target_host: &str,
    channel_binding: Option<&TlsChannelBinding>,
    include_target_name: bool,
) -> Result<AuthenticateBuildResult, String> {
    let client_target_info = build_client_target_info(
        &challenge.raw_av_pairs,
        target_host,
        channel_binding,
        include_target_name,
    );

    let timestamp = challenge.timestamp.unwrap_or_else(current_windows_filetime);
    let mut client_challenge = [0u8; 8];
    rand::rng().fill_bytes(&mut client_challenge);

    // NTOWFv2 = HMAC-MD5(MD4(UTF16LE(password)), UTF16LE(UPPER(username)) || UTF16LE(domain))
    let nt_hash = Zeroizing::new(compute_nt_hash(password));
    let mut user_dom = encode_utf16le(&username.to_uppercase());
    user_dom.extend_from_slice(&encode_utf16le(domain));
    let ntlm_v2_hash = Zeroizing::new(hmac_md5(&nt_hash[..], &user_dom)?);

    // MS-NLMP 3.1.5.1.2: If MsvAvTimestamp is present and MIC is used, LM response is Z(24).
    let lm_response: [u8; 24] = if challenge.timestamp.is_some() {
        [0u8; 24]
    } else {
        let mut lm_input = [0u8; 16];
        lm_input[0..8].copy_from_slice(&challenge.server_challenge);
        lm_input[8..16].copy_from_slice(&client_challenge);
        let lm_proof = hmac_md5(&ntlm_v2_hash[..], &lm_input)?;
        let mut resp = [0u8; 24];
        resp[0..16].copy_from_slice(&lm_proof);
        resp[16..24].copy_from_slice(&client_challenge);
        resp
    };

    // Build NTLMv2_CLIENT_CHALLENGE (`temp`):
    // RespType(1)=1, HiRespType(1)=1, Reserved1(2)=0, Reserved2(4)=0,
    // TimeStamp(8), ClientChallenge(8), Reserved3(4)=0, AvPairs(ending in MsvAvEOL), Reserved4(4)=0
    let mut temp = Vec::with_capacity(28 + client_target_info.len() + 4);
    temp.extend_from_slice(&[0x01, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
    temp.extend_from_slice(&timestamp.to_le_bytes());
    temp.extend_from_slice(&client_challenge);
    temp.extend_from_slice(&[0x00; 4]); // Reserved3
    temp.extend_from_slice(&client_target_info);
    temp.extend_from_slice(&[0x00; 4]); // Reserved4

    let mut nt_proof_in = Vec::with_capacity(8 + temp.len());
    nt_proof_in.extend_from_slice(&challenge.server_challenge);
    nt_proof_in.extend_from_slice(&temp);
    let nt_proof = hmac_md5(&ntlm_v2_hash[..], &nt_proof_in)?;

    let mut nt_response = Vec::with_capacity(16 + temp.len());
    nt_response.extend_from_slice(&nt_proof);
    nt_response.extend_from_slice(&temp);

    let session_base_key = Zeroizing::new(hmac_md5(&ntlm_v2_hash[..], &nt_proof)?);
    let key_exch = (challenge.server_flags & FLAG_KEY_EXCH) != 0;

    let mut exported_session_key = Zeroizing::new([0u8; 16]);
    let encrypted_session_key: Vec<u8> = if key_exch {
        rand::rng().fill_bytes(&mut exported_session_key[..]);
        let mut rc4 = Rc4::new(&session_base_key[..]);
        let mut enc = exported_session_key.to_vec();
        rc4.apply_keystream(&mut enc);
        enc
    } else {
        exported_session_key.copy_from_slice(&session_base_key[..]);
        Vec::new()
    };

    let domain_bytes = encode_utf16le(domain);
    let user_bytes = encode_utf16le(username);
    let workstation_bytes = encode_utf16le("TERMBASE");

    let mut flags = FLAG_UNICODE
        | FLAG_REQUEST_TARGET
        | FLAG_SIGN
        | FLAG_SEAL
        | FLAG_NTLM
        | FLAG_ALWAYS_SIGN
        | FLAG_EXTENDED_SESSION_SECURITY
        | FLAG_TARGET_INFO
        | FLAG_VERSION
        | FLAG_128
        | FLAG_56;
    if key_exch {
        flags |= FLAG_KEY_EXCH;
    }
    if !domain_bytes.is_empty() {
        flags |= FLAG_DOMAIN_SUPPLIED;
    }
    if !workstation_bytes.is_empty() {
        flags |= FLAG_WORKSTATION_SUPPLIED;
    }

    // Header (64) + Version (8) + MIC (16) = 88 bytes payload start offset.
    let domain_off = 88u32;
    let user_off = domain_off + u32::try_from(domain_bytes.len()).unwrap_or(0);
    let ws_off = user_off + u32::try_from(user_bytes.len()).unwrap_or(0);
    let lm_off = ws_off + u32::try_from(workstation_bytes.len()).unwrap_or(0);
    let nt_off = lm_off + u32::try_from(lm_response.len()).unwrap_or(0);
    let key_off = nt_off + u32::try_from(nt_response.len()).unwrap_or(0);

    let total_len = usize::try_from(key_off).unwrap_or(0) + encrypted_session_key.len();
    let mut msg = Vec::with_capacity(total_len);
    msg.extend_from_slice(NTLM_SIGNATURE); // 0..8
    msg.extend_from_slice(&3u32.to_le_bytes()); // 8..12 MessageType = 3
    write_sec_buf_hdr(&mut msg, lm_response.len(), lm_off); // 12..20
    write_sec_buf_hdr(&mut msg, nt_response.len(), nt_off); // 20..28
    write_sec_buf_hdr(&mut msg, domain_bytes.len(), domain_off); // 28..36
    write_sec_buf_hdr(&mut msg, user_bytes.len(), user_off); // 36..44
    write_sec_buf_hdr(&mut msg, workstation_bytes.len(), ws_off); // 44..52
    write_sec_buf_hdr(&mut msg, encrypted_session_key.len(), key_off); // 52..60
    msg.extend_from_slice(&flags.to_le_bytes()); // 60..64
    msg.extend_from_slice(&CLIENT_NTLM_VERSION); // 64..72
    let mic_offset = msg.len(); // 72..88
    msg.extend_from_slice(&[0u8; 16]); // Zeroed MIC placeholder
    msg.extend_from_slice(&domain_bytes);
    msg.extend_from_slice(&user_bytes);
    msg.extend_from_slice(&workstation_bytes);
    msg.extend_from_slice(&lm_response);
    msg.extend_from_slice(&nt_response);
    msg.extend_from_slice(&encrypted_session_key);

    // MIC = HMAC-MD5(ExportedSessionKey, Type1 || Type2 || Type3_with_zero_MIC)
    let mut mic_input = Vec::with_capacity(type1.len() + type2.len() + msg.len());
    mic_input.extend_from_slice(type1);
    mic_input.extend_from_slice(type2);
    mic_input.extend_from_slice(&msg);
    let mic = hmac_md5(&exported_session_key[..], &mic_input)?;
    msg[mic_offset..mic_offset + 16].copy_from_slice(&mic);

    let sec_ctx = NtlmSessionSecurity::new(&exported_session_key[..], key_exch);
    Ok(AuthenticateBuildResult {
        message: msg,
        sec_ctx,
    })
}

fn write_sec_buf_hdr(out: &mut Vec<u8>, len: usize, offset: u32) {
    let l16 = u16::try_from(len).unwrap_or(u16::MAX);
    out.extend_from_slice(&l16.to_le_bytes());
    out.extend_from_slice(&l16.to_le_bytes());
    out.extend_from_slice(&offset.to_le_bytes());
}

fn compute_nt_hash(password: &str) -> [u8; 16] {
    let pw_utf16 = Zeroizing::new(encode_utf16le(password));
    let mut hasher = Md4::new();
    hasher.update(&pw_utf16[..]);
    let digest = hasher.finalize();
    let mut out = [0u8; 16];
    out.copy_from_slice(&digest);
    out
}

fn hmac_md5(key: &[u8], data: &[u8]) -> Result<[u8; 16], String> {
    let mut mac =
        <Hmac<Md5>>::new_from_slice(key).map_err(|e| format!("HMAC-MD5 key init failed: {e}"))?;
    mac.update(data);
    let res = mac.finalize().into_bytes();
    let mut out = [0u8; 16];
    out.copy_from_slice(&res);
    Ok(out)
}

fn md5_concat(a: &[u8], b: &[u8]) -> [u8; 16] {
    let mut h = Md5::new();
    h.update(a);
    h.update(b);
    let out = h.finalize();
    let mut arr = [0u8; 16];
    arr.copy_from_slice(&out);
    arr
}

fn encode_utf16le(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len().saturating_mul(2));
    for unit in s.encode_utf16() {
        out.extend_from_slice(&unit.to_le_bytes());
    }
    out
}

fn decode_utf16le(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    String::from_utf16_lossy(&units)
}

fn current_windows_filetime() -> u64 {
    // 100ns ticks between 1601-01-01 and 1970-01-01.
    const EPOCH_DIFF_100NS: u64 = 116_444_736_000_000_000;
    let unix_100ns = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| {
        d.as_secs()
            .saturating_mul(10_000_000)
            .saturating_add(u64::from(d.subsec_nanos() / 100))
    });
    EPOCH_DIFF_100NS.saturating_add(unix_100ns)
}

/// Stateful RC4 stream cipher (used solely for MS-NLMP session security per spec).
#[derive(Clone)]
struct Rc4 {
    s: [u8; 256],
    i: u8,
    j: u8,
}

impl Drop for Rc4 {
    fn drop(&mut self) {
        self.s.fill(0);
        self.i = 0;
        self.j = 0;
    }
}

impl Rc4 {
    fn new(key: &[u8]) -> Self {
        let mut s = [0u8; 256];
        for (idx, slot) in s.iter_mut().enumerate() {
            *slot = u8::try_from(idx).unwrap_or(0);
        }
        if !key.is_empty() {
            let mut j: u8 = 0;
            for i in 0..256usize {
                j = j.wrapping_add(s[i]).wrapping_add(key[i % key.len()]);
                s.swap(i, usize::from(j));
            }
        }
        Self { s, i: 0, j: 0 }
    }

    fn apply_keystream(&mut self, data: &mut [u8]) {
        for byte in data.iter_mut() {
            self.i = self.i.wrapping_add(1);
            self.j = self.j.wrapping_add(self.s[usize::from(self.i)]);
            self.s.swap(usize::from(self.i), usize::from(self.j));
            let idx = self.s[usize::from(self.i)].wrapping_add(self.s[usize::from(self.j)]);
            *byte ^= self.s[usize::from(idx)];
        }
    }
}

/// MS-NLMP extended session security state for CredSSP `pubKeyAuth` and `TSCredentials`.
struct NtlmSessionSecurity {
    client_signing_key: Zeroizing<[u8; 16]>,
    server_signing_key: Zeroizing<[u8; 16]>,
    send_rc4: Rc4,
    recv_rc4: Rc4,
    send_seq: u32,
    recv_seq: u32,
    key_exch: bool,
}

impl NtlmSessionSecurity {
    fn new(exported_session_key: &[u8], key_exch: bool) -> Self {
        let client_signing_key =
            Zeroizing::new(md5_concat(exported_session_key, CLIENT_SIGN_MAGIC));
        let server_signing_key =
            Zeroizing::new(md5_concat(exported_session_key, SERVER_SIGN_MAGIC));
        let client_sealing_key =
            Zeroizing::new(md5_concat(exported_session_key, CLIENT_SEAL_MAGIC));
        let server_sealing_key =
            Zeroizing::new(md5_concat(exported_session_key, SERVER_SEAL_MAGIC));
        Self {
            client_signing_key,
            server_signing_key,
            send_rc4: Rc4::new(&client_sealing_key[..]),
            recv_rc4: Rc4::new(&server_sealing_key[..]),
            send_seq: 0,
            recv_seq: 0,
            key_exch,
        }
    }

    /// Computes SPNEGO `mechListMIC` (advances `send_seq`, preserves `send_rc4` per MS-SPNG 3.2.5.1).
    fn compute_spnego_mech_list_mic(&mut self, mech_list_der: &[u8]) -> [u8; 16] {
        let seq = self.send_seq;
        self.send_seq = self.send_seq.wrapping_add(1);
        let digest = ntlm_message_digest(&self.client_signing_key[..], seq, mech_list_der);
        let mut checksum = [0u8; 8];
        checksum.copy_from_slice(&digest[0..8]);
        if self.key_exch {
            let mut rc4_clone = self.send_rc4.clone();
            rc4_clone.apply_keystream(&mut checksum);
        }
        format_ntlm_signature(checksum, seq)
    }

    /// Verifies server SPNEGO `mechListMIC` (advances `recv_seq`, preserves `recv_rc4` per MS-SPNG 3.3.5.1).
    fn verify_spnego_mech_list_mic(
        &mut self,
        sig: &[u8],
        mech_list_der: &[u8],
    ) -> Result<(), String> {
        if sig.len() != 16 {
            return Err("invalid SPNEGO mechListMIC length".to_owned());
        }
        let seq = self.recv_seq;
        self.recv_seq = self.recv_seq.wrapping_add(1);
        let digest = ntlm_message_digest(&self.server_signing_key[..], seq, mech_list_der);
        let mut expected_checksum = [0u8; 8];
        expected_checksum.copy_from_slice(&digest[0..8]);
        if self.key_exch {
            let mut rc4_clone = self.recv_rc4.clone();
            rc4_clone.apply_keystream(&mut expected_checksum);
        }
        let expected_sig = format_ntlm_signature(expected_checksum, seq);
        let mut diff = 0u8;
        for (a, b) in sig.iter().zip(expected_sig.iter()) {
            diff |= a ^ b;
        }
        if diff != 0 {
            return Err("SPNEGO mechListMIC verification failed".to_owned());
        }
        Ok(())
    }

    fn advance_recv_seq_for_omitted_spnego_mic(&mut self) {
        if self.recv_seq == 0 {
            self.recv_seq = 1;
        }
    }

    /// Seals `plaintext` per MS-NLMP 3.4.4.2 and prepends the 16-byte NTLM signature.
    fn seal(&mut self, plaintext: &[u8]) -> Vec<u8> {
        let seq = self.send_seq;
        self.send_seq = self.send_seq.wrapping_add(1);
        let digest = ntlm_message_digest(&self.client_signing_key[..], seq, plaintext);
        let mut ciphertext = plaintext.to_vec();
        self.send_rc4.apply_keystream(&mut ciphertext);
        let mut checksum = [0u8; 8];
        checksum.copy_from_slice(&digest[0..8]);
        if self.key_exch {
            self.send_rc4.apply_keystream(&mut checksum);
        }
        let sig = format_ntlm_signature(checksum, seq);
        let mut out = Vec::with_capacity(16 + ciphertext.len());
        out.extend_from_slice(&sig);
        out.extend_from_slice(&ciphertext);
        out
    }

    /// Unseals and verifies a 16-byte NTLM signature + ciphertext payload per MS-NLMP 3.4.4.2.
    fn unseal(&mut self, sealed: &[u8]) -> Result<Vec<u8>, String> {
        if sealed.len() < 16 {
            return Err("NTLM sealed payload shorter than 16-byte signature".to_owned());
        }
        let sig = &sealed[0..16];
        let mut plaintext = sealed[16..].to_vec();
        let version = u32::from_le_bytes([sig[0], sig[1], sig[2], sig[3]]);
        let seq = u32::from_le_bytes([sig[12], sig[13], sig[14], sig[15]]);
        if version != 1 {
            return Err(format!("unexpected NTLM signature version {version}"));
        }
        if seq != self.recv_seq {
            return Err(format!(
                "unexpected NTLM sequence number {seq} (expected {})",
                self.recv_seq
            ));
        }
        self.recv_seq = self.recv_seq.wrapping_add(1);

        self.recv_rc4.apply_keystream(&mut plaintext);
        let digest = ntlm_message_digest(&self.server_signing_key[..], seq, &plaintext);
        let mut expected_checksum = [0u8; 8];
        expected_checksum.copy_from_slice(&digest[0..8]);
        if self.key_exch {
            self.recv_rc4.apply_keystream(&mut expected_checksum);
        }
        let expected_sig = format_ntlm_signature(expected_checksum, seq);

        let mut diff = 0u8;
        for (a, b) in sig.iter().zip(expected_sig.iter()) {
            diff |= a ^ b;
        }
        if diff != 0 {
            return Err("NTLM signature checksum verification failed".to_owned());
        }
        Ok(plaintext)
    }
}

fn ntlm_message_digest(signing_key: &[u8], seq: u32, data: &[u8]) -> [u8; 16] {
    let mut input = Vec::with_capacity(4 + data.len());
    input.extend_from_slice(&seq.to_le_bytes());
    input.extend_from_slice(data);
    hmac_md5(signing_key, &input).unwrap_or([0u8; 16])
}

fn format_ntlm_signature(checksum: [u8; 8], seq: u32) -> [u8; 16] {
    let mut sig = [0u8; 16];
    sig[0..4].copy_from_slice(&1u32.to_le_bytes());
    sig[4..12].copy_from_slice(&checksum);
    sig[12..16].copy_from_slice(&seq.to_le_bytes());
    sig
}

// ---------------------------------------------------------------------------
// Minimal RFC 4178 SPNEGO DER framing for NTLMSSP
// ---------------------------------------------------------------------------

fn der_tlv(tag: u8, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(5 + body.len());
    out.push(tag);
    if body.len() < 128 {
        out.push(u8::try_from(body.len()).unwrap_or(0));
    } else if body.len() < 256 {
        out.push(0x81);
        out.push(u8::try_from(body.len()).unwrap_or(0));
    } else {
        out.push(0x82);
        let l16 = u16::try_from(body.len()).unwrap_or(u16::MAX);
        out.extend_from_slice(&l16.to_be_bytes());
    }
    out.extend_from_slice(body);
    out
}

/// Encodes `GSS-API Application[0] { OID_SPNEGO, [0] NegTokenInit { [0] mechTypes, [2] mechToken } }`.
fn encode_spnego_neg_token_init(ntlm_negotiate: &[u8]) -> Vec<u8> {
    let mech_types_field = der_tlv(0xA0, DER_MECH_LIST_NTLM);
    let mech_token_octets = der_tlv(0x04, ntlm_negotiate);
    let mech_token_field = der_tlv(0xA2, &mech_token_octets);

    let mut neg_init_seq_body = Vec::with_capacity(mech_types_field.len() + mech_token_field.len());
    neg_init_seq_body.extend_from_slice(&mech_types_field);
    neg_init_seq_body.extend_from_slice(&mech_token_field);
    let neg_init_seq = der_tlv(0x30, &neg_init_seq_body);
    let neg_token_init = der_tlv(0xA0, &neg_init_seq);

    let mut gss_body = Vec::with_capacity(OID_SPNEGO.len() + neg_token_init.len());
    gss_body.extend_from_slice(OID_SPNEGO);
    gss_body.extend_from_slice(&neg_token_init);
    der_tlv(0x60, &gss_body)
}

/// Encodes `[1] NegTokenResp { [2] responseToken, [3] mechListMIC }`.
fn encode_spnego_neg_token_resp(ntlm_authenticate: &[u8], mech_list_mic: Option<&[u8]>) -> Vec<u8> {
    let resp_octets = der_tlv(0x04, ntlm_authenticate);
    let resp_field = der_tlv(0xA2, &resp_octets);
    let mut seq_body = resp_field;
    if let Some(mic) = mech_list_mic {
        let mic_octets = der_tlv(0x04, mic);
        let mic_field = der_tlv(0xA3, &mic_octets);
        seq_body.extend_from_slice(&mic_field);
    }
    let seq = der_tlv(0x30, &seq_body);
    der_tlv(0xA1, &seq)
}

/// Extracts an optional `[3] mechListMIC` octet string from a SPNEGO `NegTokenResp`.
fn extract_spnego_mech_list_mic(token: &[u8]) -> Option<Vec<u8>> {
    let (0xA1, body, _) = read_der_tlv(token).ok()? else {
        return None;
    };
    let (0x30, mut cursor, _) = read_der_tlv(body).ok()? else {
        return None;
    };
    while !cursor.is_empty() {
        let (field_tag, field_val, rest) = read_der_tlv(cursor).ok()?;
        cursor = rest;
        if field_tag == 0xA3
            && let Ok((0x04, mic_bytes, _)) = read_der_tlv(field_val)
        {
            return Some(mic_bytes.to_vec());
        }
    }
    None
}

/// Extracts the inner `NTLMSSP\0` challenge bytes from a SPNEGO `NegTokenResp` (or raw NTLM).
fn extract_ntlm_from_spnego_resp(token: &[u8]) -> Result<Vec<u8>, String> {
    if token.starts_with(NTLM_SIGNATURE) {
        return Ok(token.to_vec());
    }
    // Parse `[1] SEQUENCE { ... [2] OCTET STRING (responseToken) ... }` cleanly.
    let (tag, body, _) = read_der_tlv(token)?;
    if tag != 0xA1 {
        return Err(format!(
            "expected SPNEGO NegTokenResp (0xA1), got 0x{tag:02x}"
        ));
    }
    let (seq_tag, mut cursor, _) = read_der_tlv(body)?;
    if seq_tag != 0x30 {
        return Err(format!(
            "expected SEQUENCE inside NegTokenResp, got 0x{seq_tag:02x}"
        ));
    }
    let mut found_oid: Option<String> = None;
    while !cursor.is_empty() {
        let (field_tag, field_val, rest) = read_der_tlv(cursor)?;
        cursor = rest;
        if field_tag == 0xA1 {
            // supportedMech OID (for diagnostics if responseToken is absent)
            if let Ok((0x06, oid_bytes, _)) = read_der_tlv(field_val) {
                let mut hex = String::new();
                for b in oid_bytes {
                    let _ = write!(&mut hex, "{b:02x}");
                }
                found_oid = Some(hex);
            }
        } else if field_tag == 0xA2 {
            let (oct_tag, oct_val, _) = read_der_tlv(field_val)?;
            if oct_tag == 0x04 {
                return Ok(oct_val.to_vec());
            }
        }
    }
    Err(format!(
        "SPNEGO NegTokenResp contained no responseToken (supportedMech={})",
        found_oid.as_deref().unwrap_or("none")
    ))
}

fn read_der_tlv(input: &[u8]) -> Result<(u8, &[u8], &[u8]), String> {
    if input.len() < 2 {
        return Err("truncated ASN.1 DER TLV".to_owned());
    }
    let tag = input[0];
    let first_len = input[1];
    let (len, hdr_len) = if (first_len & 0x80) == 0 {
        (usize::from(first_len), 2usize)
    } else {
        let num_octets = usize::from(first_len & 0x7F);
        if num_octets == 0 || num_octets > 4 || input.len() < 2 + num_octets {
            return Err("invalid ASN.1 DER indefinite or oversized length".to_owned());
        }
        let mut l = 0usize;
        for &b in &input[2..2 + num_octets] {
            l = (l << 8) | usize::from(b);
        }
        (l, 2 + num_octets)
    };
    let end = hdr_len
        .checked_add(len)
        .ok_or_else(|| "ASN.1 DER length overflow".to_owned())?;
    if end > input.len() {
        return Err("truncated ASN.1 DER value".to_owned());
    }
    Ok((tag, &input[hdr_len..end], &input[end..]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sspi::credssp::{CredSspServer, CredentialsProxy, ServerMode, ServerState};
    use sspi::ntlm::NtlmConfig;
    use sspi::{AuthIdentity, Username};

    struct StaticCreds {
        user: String,
        domain: Option<String>,
        password: String,
    }

    impl CredentialsProxy for StaticCreds {
        type AuthenticationData = AuthIdentity;

        fn auth_data_by_user(&mut self, _username: &Username) -> std::io::Result<AuthIdentity> {
            let username = Username::new(&self.user, self.domain.as_deref())
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e))?;
            Ok(AuthIdentity {
                username,
                password: self.password.clone().into(),
            })
        }

        fn auth_data(&mut self) -> std::io::Result<Vec<AuthIdentity>> {
            let username = Username::new(&self.user, self.domain.as_deref())
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e))?;
            Ok(vec![AuthIdentity {
                username,
                password: self.password.clone().into(),
            }])
        }
    }

    #[test]
    fn rfc5929_cbt_selects_sha256_for_sha1_and_sha384_for_sha384() {
        let cert_der = b"synthetic-leaf-cert-der";
        let (name_sha1, hash_sha1) =
            compute_rfc5929_cert_hash(cert_der, "1.2.840.113549.1.1.5", &[]);
        assert_eq!(name_sha1, "sha256");
        assert_eq!(hash_sha1.len(), 32);

        let (name_sha384, hash_sha384) =
            compute_rfc5929_cert_hash(cert_der, "1.2.840.10045.4.3.3", &[]);
        assert_eq!(name_sha384, "sha384");
        assert_eq!(hash_sha384.len(), 48);

        let (name_sha512, hash_sha512) =
            compute_rfc5929_cert_hash(cert_der, "1.2.840.113549.1.1.13", &[]);
        assert_eq!(name_sha512, "sha512");
        assert_eq!(hash_sha512.len(), 64);

        let cbt_md5 = compute_gss_channel_bindings_md5(&hash_sha1);
        assert_ne!(cbt_md5, [0u8; 16]);
    }

    #[test]
    fn target_info_preserves_80_byte_win11_single_host_and_adds_cbt_and_spn() {
        // Synthetic Windows 11 Build 26200 80-byte SingleHost block with Size=80 header.
        let mut single_host_80 = vec![0xABu8; 80];
        single_host_80[0..4].copy_from_slice(&80u32.to_le_bytes());

        let server_pairs = vec![
            (AV_NB_COMPUTER_NAME, encode_utf16le("ORBIT")),
            (AV_NB_DOMAIN_NAME, encode_utf16le("ORBIT")),
            (
                AV_TIMESTAMP,
                0x01DB_0000_0000_0000u64.to_le_bytes().to_vec(),
            ),
            (AV_SINGLE_HOST, single_host_80.clone()),
        ];
        let cbt = TlsChannelBinding {
            hash_name: "sha256",
            md5_hash: [0x42u8; 16],
        };
        let encoded = build_client_target_info(&server_pairs, "124.195.201.14", Some(&cbt), true);

        // Parse back and verify every pair.
        let mut pos = 0usize;
        let mut saw_single_host_80 = false;
        let mut saw_flags_mic = false;
        let mut saw_target_name = false;
        let mut saw_cbt = false;
        let mut saw_eol = false;
        while pos + 4 <= encoded.len() {
            let id = u16::from_le_bytes([encoded[pos], encoded[pos + 1]]);
            let len = usize::from(u16::from_le_bytes([encoded[pos + 2], encoded[pos + 3]]));
            pos += 4;
            let val = &encoded[pos..pos + len];
            pos += len;
            match id {
                AV_SINGLE_HOST => {
                    assert_eq!(val, single_host_80.as_slice());
                    saw_single_host_80 = true;
                }
                AV_FLAGS => {
                    let f = u32::from_le_bytes([val[0], val[1], val[2], val[3]]);
                    assert_eq!(f & MSV_AV_FLAGS_MIC_PROVIDED, MSV_AV_FLAGS_MIC_PROVIDED);
                    saw_flags_mic = true;
                }
                AV_TARGET_NAME => {
                    assert_eq!(decode_utf16le(val), "TERMSRV/124.195.201.14");
                    saw_target_name = true;
                }
                AV_CHANNEL_BINDINGS => {
                    assert_eq!(val, &[0x42u8; 16]);
                    saw_cbt = true;
                }
                AV_EOL => {
                    assert_eq!(len, 0);
                    saw_eol = true;
                    break;
                }
                _ => {}
            }
        }
        assert!(saw_single_host_80);
        assert!(saw_flags_mic);
        assert!(saw_target_name);
        assert!(saw_cbt);
        assert!(saw_eol);
    }

    #[tokio::test]
    async fn credssp_ntlm_client_round_trips_against_sspi_credssp_server() {
        let server_pub_key = vec![0x30u8, 0x82, 0x01, 0x22, 0x30, 0x0D, 0x06, 0x09, 0xAA, 0xBB];
        let (mut client_io, mut server_io) = tokio::io::duplex(64 * 1024);

        let srv_pub = server_pub_key.clone();
        let server_task = tokio::spawn(async move {
            let creds = StaticCreds {
                user: "mhdnashath@hotmail.com".to_owned(),
                domain: Some("MicrosoftAccount".to_owned()),
                password: "CorrectHorseBatteryStaple!2026".to_owned(),
            };
            let mut server =
                CredSspServer::new(srv_pub, creds, ServerMode::Ntlm(NtlmConfig::default()))
                    .expect("create CredSspServer");

            loop {
                let req = read_ts_request(&mut server_io)
                    .await
                    .expect("server read TSRequest");
                let mut proc_gen = server.process(req);
                let result = proc_gen.resolve_to_result().expect("server process");
                match result {
                    ServerState::ReplyNeeded(reply) => {
                        write_ts_request(&mut server_io, &reply)
                            .await
                            .expect("server write TSRequest");
                    }
                    ServerState::Finished(identity) => {
                        let mut euar = [0u8; 4];
                        EarlyUserAuthResult::Success
                            .to_buffer(&mut euar[..])
                            .expect("encode EUAR");
                        server_io.write_all(&euar).await.expect("write EUAR");
                        server_io.flush().await.expect("flush EUAR");
                        return identity;
                    }
                }
            }
        });

        let cbt = TlsChannelBinding {
            hash_name: "sha256",
            md5_hash: [0x11u8; 16],
        };
        let params = CredsspNtlmParams {
            target_host: "124.195.201.14",
            username: "mhdnashath@hotmail.com",
            domain: Some("MicrosoftAccount"),
            use_server_domain: false,
            password: "CorrectHorseBatteryStaple!2026",
            server_public_key: &server_pub_key,
            channel_binding: Some(&cbt),
            include_target_name: true,
            use_spnego: false,
            expect_early_user_auth: true,
        };

        let diag = perform_credssp_ntlm(&mut client_io, &params)
            .await
            .expect("CredSSP NTLMv2 handshake must succeed");
        assert_eq!(diag.peer_credssp_version, Some(6));
        assert_eq!(diag.cbt_hash, "sha256");

        let authenticated = server_task.await.expect("server task join");
        assert_eq!(
            authenticated.username.inner(),
            "MicrosoftAccount\\mhdnashath@hotmail.com"
        );
    }

    #[tokio::test]
    async fn credssp_spnego_ntlm_client_round_trips_against_sspi_negotiate_server() {
        let server_pub_key = vec![0x30u8, 0x82, 0x01, 0x22, 0x30, 0x0D, 0x06, 0x09, 0xCC, 0xDD];
        let (mut client_io, mut server_io) = tokio::io::duplex(64 * 1024);

        let srv_pub = server_pub_key.clone();
        let server_task = tokio::spawn(async move {
            let creds = StaticCreds {
                user: "mhdnashath@hotmail.com".to_owned(),
                domain: Some("MicrosoftAccount".to_owned()),
                password: "CorrectHorseBatteryStaple!2026".to_owned(),
            };
            let mut server = CredSspServer::new(
                srv_pub,
                creds,
                ServerMode::Negotiate(sspi::NegotiateConfig::new(
                    Box::new(NtlmConfig::default()),
                    None,
                    "124.195.201.14".to_owned(),
                )),
            )
            .expect("create Negotiate CredSspServer");

            loop {
                let req = read_ts_request(&mut server_io)
                    .await
                    .expect("server read TSRequest");
                let mut proc_gen = server.process(req);
                let result = proc_gen.resolve_to_result().expect("server process");
                match result {
                    ServerState::ReplyNeeded(reply) => {
                        write_ts_request(&mut server_io, &reply)
                            .await
                            .expect("server write TSRequest");
                    }
                    ServerState::Finished(identity) => {
                        return identity;
                    }
                }
            }
        });

        let cbt = TlsChannelBinding {
            hash_name: "sha256",
            md5_hash: [0x22u8; 16],
        };
        let params = CredsspNtlmParams {
            target_host: "124.195.201.14",
            username: "mhdnashath@hotmail.com",
            domain: Some("MicrosoftAccount"),
            use_server_domain: false,
            password: "CorrectHorseBatteryStaple!2026",
            server_public_key: &server_pub_key,
            channel_binding: Some(&cbt),
            include_target_name: true,
            use_spnego: true,
            expect_early_user_auth: false,
        };

        let diag = perform_credssp_ntlm(&mut client_io, &params)
            .await
            .expect("SPNEGO CredSSP NTLMv2 handshake must succeed");
        assert_eq!(diag.peer_credssp_version, Some(6));

        let authenticated = server_task.await.expect("server task join");
        assert_eq!(
            authenticated.username.inner(),
            "MicrosoftAccount\\mhdnashath@hotmail.com"
        );
    }
}
