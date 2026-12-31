//! Zero-I/O Suite `v1` (`tb1`) zero-knowledge E2EE cryptography engine over `aws-lc-rs`.
//!
//! Architectural invariant: `tb-keys` performs **ZERO I/O** (no Tokio, no filesystem,
//! no network, no SQLite). Every key buffer is zeroized on drop.

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use aws_lc_rs::agreement::{self, EphemeralPrivateKey, PrivateKey, UnparsedPublicKey, X25519};
use aws_lc_rs::digest::{self, SHA256};
use aws_lc_rs::hkdf::{self, HKDF_SHA256, KeyType};
use aws_lc_rs::rand::{SecureRandom, SystemRandom};
use aws_lc_rs::signature::{ED25519, Ed25519KeyPair, KeyPair, UnparsedPublicKey as SigPublicKey};
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize};
use tb_core::{ErrorCode, Result, TermBaseError};
use zeroize::{Zeroize, Zeroizing};

/// Canonical Suite `v1` identifier embedded in all envelopes and HKDF domain labels.
pub const CRYPTO_SUITE_ID: &str = "tb1";

/// Signature domain prefix for Ed25519 OTA update verification (`termbase-update-v1`).
pub const OTA_SIGNATURE_DOMAIN: &str = "termbase-update-v1";

/// Recovery Key encoded length in Crockford Base32 characters (14 groups of 4 = 56 chars).
pub const RECOVERY_KEY_CROCKFORD_LEN: usize = 56;

/// Minimum ISO/IEC 7816-4 envelope bucket padding size in bytes.
pub const ENVELOPE_BUCKET_MIN_BYTES: usize = 64;
/// Maximum ISO/IEC 7816-4 bucket alignment ceiling for small secret envelopes.
pub const ENVELOPE_BUCKET_MAX_BYTES: usize = 4096;

const CROCKFORD_ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

const SAS_WORDLIST: [&str; 64] = [
    "acorn", "anchor", "anvil", "arch", "atlas", "badge", "basalt", "beacon", "birch", "bolt",
    "brass", "bridge", "cairn", "canyon", "carbon", "cedar", "chisel", "cipher", "cliff", "cobalt",
    "comet", "copper", "coral", "crest", "crown", "delta", "drift", "dune", "ember", "falcon",
    "fjord", "flint", "forge", "frost", "garnet", "glacier", "granite", "harbor", "helix", "iron",
    "jasper", "keel", "keystone", "lantern", "larch", "ledger", "lotus", "magnet", "maple", "mesa",
    "meteor", "nebula", "obsidian", "onyx", "orbit", "osprey", "pebble", "prism", "quartz",
    "ridge", "signal", "spruce", "summit", "vault",
];

struct HkdfOutputLen(usize);

impl KeyType for HkdfOutputLen {
    fn len(&self) -> usize {
        self.0
    }
}

/// Builds canonical length-prefixed HKDF-SHA256 domain separation info:
/// `LP("termbase/v1/<label>") || LP("tb1") || LP(origin)`.
pub fn build_hkdf_domain_info(label: &str, origin: &str) -> Result<Vec<u8>> {
    if label.is_empty() || origin.is_empty() {
        return Err(TermBaseError::new(
            ErrorCode::InvalidInput,
            "HKDF domain label and origin must be non-empty",
        ));
    }
    let prefixed_label = format!("termbase/v1/{label}");
    let mut out =
        Vec::with_capacity(4 + prefixed_label.len() + 4 + CRYPTO_SUITE_ID.len() + 4 + origin.len());
    append_length_prefixed(&mut out, prefixed_label.as_bytes())?;
    append_length_prefixed(&mut out, CRYPTO_SUITE_ID.as_bytes())?;
    append_length_prefixed(&mut out, origin.as_bytes())?;
    Ok(out)
}

fn append_length_prefixed(buf: &mut Vec<u8>, slice: &[u8]) -> Result<()> {
    let len = u32::try_from(slice.len()).map_err(|_| {
        TermBaseError::new(
            ErrorCode::InvalidInput,
            "HKDF domain component exceeds u32::MAX bytes",
        )
    })?;
    buf.extend_from_slice(&len.to_be_bytes());
    buf.extend_from_slice(slice);
    Ok(())
}

/// Derives a 32-byte key using HKDF-SHA256 with TermBase Suite `tb1` domain separation.
pub fn derive_hkdf_key_32(
    ikm: &[u8],
    salt: &[u8],
    label: &str,
    origin: &str,
) -> Result<Zeroizing<[u8; 32]>> {
    let info = build_hkdf_domain_info(label, origin)?;
    let prk = hkdf::Salt::new(HKDF_SHA256, salt).extract(ikm);
    let info_slices = [info.as_slice()];
    let okm = prk
        .expand(&info_slices, HkdfOutputLen(32))
        .map_err(|_| TermBaseError::new(ErrorCode::CryptoError, "HKDF-SHA256 expand failed"))?;
    let mut key = Zeroizing::new([0u8; 32]);
    okm.fill(key.as_mut())
        .map_err(|_| TermBaseError::new(ErrorCode::CryptoError, "HKDF-SHA256 fill failed"))?;
    Ok(key)
}

/// Generates 32 CSPRNG bytes for a 256-bit Vault Key (`VK`) or Recovery Key (`R`).
pub fn generate_random_key_32() -> Result<Zeroizing<[u8; 32]>> {
    let rng = SystemRandom::new();
    let mut key = Zeroizing::new([0u8; 32]);
    rng.fill(key.as_mut())
        .map_err(|_| TermBaseError::new(ErrorCode::CryptoError, "CSPRNG fill failed"))?;
    Ok(key)
}

/// Formats a 256-bit Recovery Key (`R`) with a 24-bit SHA-256 checksum into
/// 56 Crockford Base32 characters grouped as 14 hyphen-separated groups of 4.
pub fn encode_recovery_key(raw: &[u8; 32]) -> String {
    let sum = digest::digest(&SHA256, raw);
    let mut with_checksum = Zeroizing::new([0u8; 35]);
    with_checksum[..32].copy_from_slice(raw);
    with_checksum[32..35].copy_from_slice(&sum.as_ref()[..3]);

    let mut chars = Vec::with_capacity(RECOVERY_KEY_CROCKFORD_LEN);
    let mut bit_buf: u32 = 0;
    let mut bits: u8 = 0;
    for &byte in with_checksum.iter() {
        bit_buf = (bit_buf << 8) | u32::from(byte);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            let idx = ((bit_buf >> bits) & 0x1F) as usize;
            chars.push(char::from(CROCKFORD_ALPHABET[idx]));
        }
    }

    let mut formatted = String::with_capacity(RECOVERY_KEY_CROCKFORD_LEN + 13);
    for (i, ch) in chars.into_iter().enumerate() {
        if i > 0 && i % 4 == 0 {
            formatted.push('-');
        }
        formatted.push(ch);
    }
    formatted
}

/// Decodes and checksum-verifies a Crockford Base32 Recovery Key string.
pub fn decode_recovery_key(encoded: &str) -> Result<Zeroizing<[u8; 32]>> {
    let mut bit_buf: u32 = 0;
    let mut bits: u8 = 0;
    let mut bytes = Zeroizing::new(Vec::with_capacity(35));

    for ch in encoded.chars() {
        if ch == '-' || ch.is_whitespace() {
            continue;
        }
        let val = crockford_value(ch).ok_or_else(|| {
            TermBaseError::new(
                ErrorCode::InvalidInput,
                "invalid Crockford Base32 character",
            )
        })?;
        bit_buf = (bit_buf << 5) | u32::from(val);
        bits += 5;
        while bits >= 8 {
            bits -= 8;
            bytes.push(((bit_buf >> bits) & 0xFF) as u8);
        }
    }
    if bytes.len() != 35 {
        return Err(TermBaseError::new(
            ErrorCode::InvalidInput,
            "recovery key must decode to 35 bytes (256-bit key + 24-bit checksum)",
        ));
    }
    let mut raw = Zeroizing::new([0u8; 32]);
    raw.copy_from_slice(&bytes[..32]);
    let expected = digest::digest(&SHA256, raw.as_ref());
    if expected.as_ref()[..3] != bytes[32..35] {
        return Err(TermBaseError::new(
            ErrorCode::CryptoError,
            "recovery key checksum verification failed",
        ));
    }
    Ok(raw)
}

fn crockford_value(ch: char) -> Option<u8> {
    let upper = ch.to_ascii_uppercase();
    let normalized = match upper {
        'O' => '0',
        'I' | 'L' => '1',
        other => other,
    };
    CROCKFORD_ALPHABET
        .iter()
        .position(|&b| char::from(b) == normalized)
        .and_then(|pos| u8::try_from(pos).ok())
}

/// Derives the ephemeral Ed25519 Identity Key (`IK`) from Recovery Key `R` for a given origin.
pub fn derive_identity_keypair(recovery_key: &[u8; 32], origin: &str) -> Result<Ed25519KeyPair> {
    let seed = derive_hkdf_key_32(recovery_key, b"termbase-ik-salt", "identity", origin)?;
    Ed25519KeyPair::from_seed_unchecked(seed.as_ref())
        .map_err(|_| TermBaseError::new(ErrorCode::CryptoError, "failed to derive Ed25519 IK"))
}

/// Generates a fresh Ed25519 signing keypair (used for `ASK` or device `DSK`) and returns `(seed_32, pub_32)`.
pub fn generate_ed25519_seed_and_pub() -> Result<(Zeroizing<[u8; 32]>, [u8; 32])> {
    let seed = generate_random_key_32()?;
    let kp = Ed25519KeyPair::from_seed_unchecked(seed.as_ref())
        .map_err(|_| TermBaseError::new(ErrorCode::CryptoError, "failed to build Ed25519 key"))?;
    let mut pub_key = [0u8; 32];
    pub_key.copy_from_slice(kp.public_key().as_ref());
    Ok((seed, pub_key))
}

/// Generates a persistent 32-byte X25519 private seed and its corresponding 32-byte public key.
pub fn generate_x25519_seed_and_pub() -> Result<(Zeroizing<[u8; 32]>, [u8; 32])> {
    let seed = generate_random_key_32()?;
    let priv_key = PrivateKey::from_private_key(&X25519, seed.as_ref())
        .map_err(|_| TermBaseError::new(ErrorCode::CryptoError, "X25519 DEK keygen failed"))?;
    let pub_key = priv_key
        .compute_public_key()
        .map_err(|_| TermBaseError::new(ErrorCode::CryptoError, "X25519 DEK pub compute failed"))?;
    let pub_arr: [u8; 32] = pub_key.as_ref().try_into().map_err(|_| {
        TermBaseError::new(ErrorCode::CryptoError, "X25519 public key must be 32 bytes")
    })?;
    Ok((seed, pub_arr))
}

/// Generates a persistent device key bundle for `POST /v2/devices`, DPoP signing, and Suite `tb1`
/// Vault Key unwrapping: returns `(dsk_seed_b64url, dsk_pub_b64url, dek_seed_b64url, dek_pub_b64url)`.
pub fn generate_device_keys_with_dek_seed_b64()
-> Result<(Zeroizing<String>, String, Zeroizing<String>, String)> {
    let (signing_seed, signing_pub) = generate_ed25519_seed_and_pub()?;
    let (dek_seed, dek_pub) = generate_x25519_seed_and_pub()?;
    Ok((
        Zeroizing::new(URL_SAFE_NO_PAD.encode(signing_seed.as_ref())),
        URL_SAFE_NO_PAD.encode(signing_pub),
        Zeroizing::new(URL_SAFE_NO_PAD.encode(dek_seed.as_ref())),
        URL_SAFE_NO_PAD.encode(dek_pub),
    ))
}

/// Generates a fresh device key bundle for `POST /v2/devices` and DPoP signing:
/// returns `(dsk_seed_b64url, dsk_pub_b64url, dek_pub_b64url)`.
pub fn generate_device_keys_b64() -> Result<(Zeroizing<String>, String, String)> {
    let (signing_seed, signing_pub, _enc_seed, enc_pub) = generate_device_keys_with_dek_seed_b64()?;
    Ok((signing_seed, signing_pub, enc_pub))
}

/// Decodes a base64url (or standard base64) 32-byte key/seed buffer.
pub fn decode_key_32_b64(b64: &str) -> Result<Zeroizing<[u8; 32]>> {
    let raw = Zeroizing::new(
        URL_SAFE_NO_PAD
            .decode(b64.trim())
            .or_else(|_| STANDARD.decode(b64.trim()))
            .map_err(|_| {
                TermBaseError::new(ErrorCode::CryptoError, "invalid 32-byte key base64")
            })?,
    );
    let arr: [u8; 32] = raw
        .as_slice()
        .try_into()
        .map_err(|_| TermBaseError::new(ErrorCode::CryptoError, "key must be exactly 32 bytes"))?;
    Ok(Zeroizing::new(arr))
}

/// Encodes a 32-byte key buffer as unpadded base64url.
#[must_use]
pub fn encode_key_32_b64(raw: &[u8; 32]) -> String {
    URL_SAFE_NO_PAD.encode(raw)
}

/// Decodes a base64url (or standard base64) 32-byte Ed25519 seed for DPoP signing.
pub fn decode_ed25519_seed_b64(seed_b64: &str) -> Result<Zeroizing<[u8; 32]>> {
    let raw = Zeroizing::new(
        URL_SAFE_NO_PAD
            .decode(seed_b64.trim())
            .or_else(|_| STANDARD.decode(seed_b64.trim()))
            .map_err(|_| TermBaseError::new(ErrorCode::CryptoError, "invalid DSK seed base64"))?,
    );
    let arr: [u8; 32] = raw
        .as_slice()
        .try_into()
        .map_err(|_| TermBaseError::new(ErrorCode::CryptoError, "Ed25519 seed must be 32 bytes"))?;
    Ok(Zeroizing::new(arr))
}

/// Computes lowercase hex SHA-256 of `input` (64 hex chars, used for `machine_id_hash`).
pub fn sha256_hex_str(input: &str) -> String {
    let sum = digest::digest(&SHA256, input.as_bytes());
    let mut hex = String::with_capacity(64);
    for b in sum.as_ref() {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

/// Signs an RFC 9449 Ed25519 DPoP proof binding `htm`, `htu`, `iat`, `jti`, and `ath`.
pub fn sign_dpop_proof(
    dsk_seed: &[u8; 32],
    method: &str,
    htu: &str,
    access_token: &str,
    jti: &str,
    iat_unix: i64,
) -> Result<String> {
    let kp = Ed25519KeyPair::from_seed_unchecked(dsk_seed)
        .map_err(|_| TermBaseError::new(ErrorCode::CryptoError, "invalid DSK seed"))?;
    let pub_b64 = URL_SAFE_NO_PAD.encode(kp.public_key().as_ref());
    let header = serde_json::json!({
        "typ": "dpop+jwt",
        "alg": "EdDSA",
        "jwk": {
            "kty": "OKP",
            "crv": "Ed25519",
            "x": pub_b64
        }
    });
    let ath = URL_SAFE_NO_PAD.encode(digest::digest(&SHA256, access_token.as_bytes()).as_ref());
    let payload = serde_json::json!({
        "htm": method,
        "htu": htu,
        "jti": jti,
        "iat": iat_unix,
        "ath": ath
    });
    let h_b64 = URL_SAFE_NO_PAD
        .encode(serde_json::to_vec(&header).map_err(|_| {
            TermBaseError::new(ErrorCode::CryptoError, "DPoP header encode failed")
        })?);
    let p_b64 =
        URL_SAFE_NO_PAD.encode(serde_json::to_vec(&payload).map_err(|_| {
            TermBaseError::new(ErrorCode::CryptoError, "DPoP payload encode failed")
        })?);
    let signing_input = format!("{h_b64}.{p_b64}");
    let sig = kp.sign(signing_input.as_bytes());
    Ok(format!(
        "{signing_input}.{}",
        URL_SAFE_NO_PAD.encode(sig.as_ref())
    ))
}

/// Destination metadata bound inside an encrypted credential `SecretEnvelope`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CredentialDestination {
    /// Protocol (`ssh`, `mosh`, `telnet`, etc.).
    pub protocol: String,
    /// Target hostname or IP address.
    pub host: String,
    /// Target port number.
    pub port: u16,
    /// Login username.
    pub username: String,
    /// SHA-256 hash of the canonical ProxyJump chain (`sha256:...`).
    pub jump_chain_hash: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct SecretPlaintextPayload {
    v: u8,
    secret_kind: String,
    secret: String,
    dest: CredentialDestination,
}

/// Opaque encrypted Suite `v1` (`tb1`) destination-bound secret envelope.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretEnvelope {
    /// Suite identifier (`"tb1"`).
    pub suite: String,
    /// Vault Key version (`kv`) used to seal this envelope.
    pub kv: u32,
    /// Base64url 96-bit AES-256-GCM nonce.
    pub nonce_b64: String,
    /// Base64url AES-256-GCM ciphertext + 128-bit authentication tag.
    pub ciphertext_b64: String,
}

/// Immutable AAD context binding a `SecretEnvelope` to its exact vault location.
#[derive(Debug, Clone, Copy)]
pub struct EnvelopeAadContext<'a> {
    /// Server origin URI (or `"local"`).
    pub origin: &'a str,
    /// Sync scope (`personal`, `org:<id>`, `team:<id>`).
    pub scope: &'a str,
    /// Parent record kind (`host`, `keychain_item`).
    pub parent_kind: &'a str,
    /// Parent record ID.
    pub record_id: &'a str,
    /// Credential kind (`ssh_private_key`, `host_password`, `key_passphrase`).
    pub secret_kind: &'a str,
    /// Vault Key version (`kv`).
    pub kv: u32,
}

fn build_envelope_aad(ctx: EnvelopeAadContext<'_>) -> Result<Vec<u8>> {
    let mut aad = Vec::new();
    append_length_prefixed(&mut aad, CRYPTO_SUITE_ID.as_bytes())?;
    append_length_prefixed(&mut aad, ctx.origin.as_bytes())?;
    append_length_prefixed(&mut aad, ctx.scope.as_bytes())?;
    append_length_prefixed(&mut aad, ctx.parent_kind.as_bytes())?;
    append_length_prefixed(&mut aad, ctx.record_id.as_bytes())?;
    append_length_prefixed(&mut aad, ctx.secret_kind.as_bytes())?;
    aad.extend_from_slice(&ctx.kv.to_be_bytes());
    Ok(aad)
}

/// Applies ISO/IEC 7816-4 bucket padding (`64..=4096` byte alignment) to reduce length leakage.
pub fn iso7816_pad(plaintext: &[u8]) -> Vec<u8> {
    let min_len = plaintext.len() + 1;
    let bucket = if min_len <= ENVELOPE_BUCKET_MIN_BYTES {
        ENVELOPE_BUCKET_MIN_BYTES
    } else if min_len <= ENVELOPE_BUCKET_MAX_BYTES {
        min_len.next_power_of_two()
    } else {
        min_len.div_ceil(ENVELOPE_BUCKET_MAX_BYTES) * ENVELOPE_BUCKET_MAX_BYTES
    };
    let mut padded = Vec::with_capacity(bucket);
    padded.extend_from_slice(plaintext);
    padded.push(0x80);
    padded.resize(bucket, 0x00);
    padded
}

/// Removes ISO/IEC 7816-4 bucket padding.
pub fn iso7816_unpad(padded: &[u8]) -> Result<&[u8]> {
    let pos = padded
        .iter()
        .rposition(|&b| b != 0x00)
        .ok_or_else(|| TermBaseError::new(ErrorCode::CryptoError, "invalid ISO 7816-4 padding"))?;
    if padded[pos] != 0x80 {
        return Err(TermBaseError::new(
            ErrorCode::CryptoError,
            "missing ISO 7816-4 0x80 marker",
        ));
    }
    Ok(&padded[..pos])
}

/// Encrypts a destination-bound SSH key, passphrase, or password under `vault_key` (`VK`).
pub fn seal_secret_envelope(
    vault_key: &[u8; 32],
    ctx: EnvelopeAadContext<'_>,
    secret: &str,
    dest: CredentialDestination,
) -> Result<SecretEnvelope> {
    let payload = SecretPlaintextPayload {
        v: 1,
        secret_kind: ctx.secret_kind.to_owned(),
        secret: secret.to_owned(),
        dest,
    };
    let mut plain_json =
        Zeroizing::new(serde_json::to_vec(&payload).map_err(|_| {
            TermBaseError::new(ErrorCode::CryptoError, "failed to serialize secret")
        })?);
    let mut padded = Zeroizing::new(iso7816_pad(&plain_json));
    plain_json.zeroize();

    let rng = SystemRandom::new();
    let mut nonce_bytes = [0u8; 12];
    rng.fill(&mut nonce_bytes)
        .map_err(|_| TermBaseError::new(ErrorCode::CryptoError, "nonce generation failed"))?;

    let unbound = UnboundKey::new(&AES_256_GCM, vault_key)
        .map_err(|_| TermBaseError::new(ErrorCode::CryptoError, "invalid AES-256-GCM key"))?;
    let key = LessSafeKey::new(unbound);
    let aad = build_envelope_aad(ctx)?;

    key.seal_in_place_append_tag(
        Nonce::assume_unique_for_key(nonce_bytes),
        Aad::from(aad.as_slice()),
        &mut *padded,
    )
    .map_err(|_| TermBaseError::new(ErrorCode::CryptoError, "AES-256-GCM seal failed"))?;

    Ok(SecretEnvelope {
        suite: CRYPTO_SUITE_ID.to_owned(),
        kv: ctx.kv,
        nonce_b64: URL_SAFE_NO_PAD.encode(nonce_bytes),
        ciphertext_b64: URL_SAFE_NO_PAD.encode(padded.as_slice()),
    })
}

/// Decrypts a destination-bound `SecretEnvelope` and **refuses release** if the destination
/// (`protocol`, `host`, `port`, `username`, `jump_chain_hash`) does not match `expected_dest`.
pub fn open_secret_envelope(
    vault_key: &[u8; 32],
    ctx: EnvelopeAadContext<'_>,
    envelope: &SecretEnvelope,
    expected_dest: &CredentialDestination,
) -> Result<Zeroizing<String>> {
    if envelope.suite != CRYPTO_SUITE_ID || envelope.kv != ctx.kv {
        return Err(TermBaseError::new(
            ErrorCode::CryptoError,
            "secret envelope suite or key version mismatch",
        ));
    }
    let nonce_vec = URL_SAFE_NO_PAD
        .decode(&envelope.nonce_b64)
        .map_err(|_| TermBaseError::new(ErrorCode::CryptoError, "invalid envelope nonce base64"))?;
    let nonce_bytes: [u8; 12] = nonce_vec
        .try_into()
        .map_err(|_| TermBaseError::new(ErrorCode::CryptoError, "invalid 96-bit nonce length"))?;
    let mut in_out = Zeroizing::new(URL_SAFE_NO_PAD.decode(&envelope.ciphertext_b64).map_err(
        |_| TermBaseError::new(ErrorCode::CryptoError, "invalid envelope ciphertext base64"),
    )?);

    let unbound = UnboundKey::new(&AES_256_GCM, vault_key)
        .map_err(|_| TermBaseError::new(ErrorCode::CryptoError, "invalid AES-256-GCM key"))?;
    let key = LessSafeKey::new(unbound);
    let aad = build_envelope_aad(ctx)?;

    let decrypted = key
        .open_in_place(
            Nonce::assume_unique_for_key(nonce_bytes),
            Aad::from(aad.as_slice()),
            in_out.as_mut(),
        )
        .map_err(|_| TermBaseError::new(ErrorCode::CryptoError, "AES-256-GCM decrypt failed"))?;

    let unpadded = iso7816_unpad(decrypted)?;
    let payload: SecretPlaintextPayload = serde_json::from_slice(unpadded)
        .map_err(|_| TermBaseError::new(ErrorCode::CryptoError, "corrupt secret payload JSON"))?;

    if &payload.dest != expected_dest {
        return Err(TermBaseError::new(
            ErrorCode::CredentialDestinationMismatch,
            "refusing to release credential: destination host/port/user/jump_chain mismatch",
        ));
    }
    Ok(Zeroizing::new(payload.secret))
}

/// Backward-chaining Vault Key Ring entry sealing `VK_v` under `VK_(v+1)` (12B nonce + 32B key + 16B tag).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyRingEntry {
    /// Older Vault Key version sealed inside this entry.
    pub wrapped_kv: u32,
    /// Newer Vault Key version wrapping this entry (`wrapped_kv + 1`).
    pub wrapping_kv: u32,
    /// Base64url 96-bit nonce.
    pub nonce_b64: String,
    /// Base64url ciphertext + GCM tag.
    pub ciphertext_b64: String,
}

/// Seals `prev_vk` under `next_vk` so newly invited vault members can decrypt historical records.
pub fn seal_key_ring_entry(
    next_vk: &[u8; 32],
    prev_vk: &[u8; 32],
    wrapped_kv: u32,
    scope: &str,
    origin: &str,
) -> Result<KeyRingEntry> {
    let wrapping_kv = wrapped_kv.saturating_add(1);
    let rng = SystemRandom::new();
    let mut nonce_bytes = [0u8; 12];
    rng.fill(&mut nonce_bytes)
        .map_err(|_| TermBaseError::new(ErrorCode::CryptoError, "nonce generation failed"))?;

    let mut aad = build_hkdf_domain_info("keyring", origin)?;
    append_length_prefixed(&mut aad, scope.as_bytes())?;
    aad.extend_from_slice(&wrapped_kv.to_be_bytes());
    aad.extend_from_slice(&wrapping_kv.to_be_bytes());

    let mut buf = Zeroizing::new(prev_vk.to_vec());
    let key = LessSafeKey::new(
        UnboundKey::new(&AES_256_GCM, next_vk)
            .map_err(|_| TermBaseError::new(ErrorCode::CryptoError, "invalid VK"))?,
    );
    key.seal_in_place_append_tag(
        Nonce::assume_unique_for_key(nonce_bytes),
        Aad::from(aad.as_slice()),
        &mut *buf,
    )
    .map_err(|_| TermBaseError::new(ErrorCode::CryptoError, "keyring seal failed"))?;

    Ok(KeyRingEntry {
        wrapped_kv,
        wrapping_kv,
        nonce_b64: URL_SAFE_NO_PAD.encode(nonce_bytes),
        ciphertext_b64: URL_SAFE_NO_PAD.encode(buf.as_slice()),
    })
}

/// Unseals historical `VK_v` using `VK_(v+1)`.
pub fn open_key_ring_entry(
    next_vk: &[u8; 32],
    entry: &KeyRingEntry,
    scope: &str,
    origin: &str,
) -> Result<Zeroizing<[u8; 32]>> {
    let nonce_vec = URL_SAFE_NO_PAD
        .decode(&entry.nonce_b64)
        .map_err(|_| TermBaseError::new(ErrorCode::CryptoError, "invalid keyring nonce"))?;
    let nonce_bytes: [u8; 12] = nonce_vec
        .try_into()
        .map_err(|_| TermBaseError::new(ErrorCode::CryptoError, "invalid keyring nonce len"))?;
    let mut buf =
        Zeroizing::new(URL_SAFE_NO_PAD.decode(&entry.ciphertext_b64).map_err(|_| {
            TermBaseError::new(ErrorCode::CryptoError, "invalid keyring ciphertext")
        })?);

    let mut aad = build_hkdf_domain_info("keyring", origin)?;
    append_length_prefixed(&mut aad, scope.as_bytes())?;
    aad.extend_from_slice(&entry.wrapped_kv.to_be_bytes());
    aad.extend_from_slice(&entry.wrapping_kv.to_be_bytes());

    let key = LessSafeKey::new(
        UnboundKey::new(&AES_256_GCM, next_vk)
            .map_err(|_| TermBaseError::new(ErrorCode::CryptoError, "invalid VK"))?,
    );
    let plain = key
        .open_in_place(
            Nonce::assume_unique_for_key(nonce_bytes),
            Aad::from(aad.as_slice()),
            buf.as_mut(),
        )
        .map_err(|_| TermBaseError::new(ErrorCode::CryptoError, "keyring open failed"))?;

    let arr: [u8; 32] = plain
        .try_into()
        .map_err(|_| TermBaseError::new(ErrorCode::CryptoError, "invalid unwrapped VK length"))?;
    Ok(Zeroizing::new(arr))
}

/// Asymmetric X25519 + HKDF-SHA256 + AES-256-GCM + Ed25519 signed wrap of a Vault Key (`VK`)
/// to a single authorized member's X25519 `AEK`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultKeyWrap {
    /// Suite identifier (`"tb1"`).
    pub suite: String,
    /// Vault Key version.
    pub kv: u32,
    /// Ephemeral X25519 public key (`enc`).
    pub epk_b64: String,
    /// AES-256-GCM wrapped `VK` ciphertext + tag.
    pub ciphertext_b64: String,
    /// Ed25519 signature by sender's `ASK`/`DSK`.
    pub signature_b64: String,
}

/// Wraps a 256-bit `VK` to `recipient_x25519_pub` and signs the wrap with `sender_ed25519_seed`.
pub fn wrap_vault_key_for_member(
    vault_key: &[u8; 32],
    kv: u32,
    recipient_x25519_pub: &[u8; 32],
    sender_ed25519_seed: &[u8; 32],
    scope: &str,
    origin: &str,
) -> Result<VaultKeyWrap> {
    let rng = SystemRandom::new();
    let eph = EphemeralPrivateKey::generate(&X25519, &rng).map_err(|_| {
        TermBaseError::new(ErrorCode::CryptoError, "ephemeral X25519 keygen failed")
    })?;
    let epk_bytes = eph
        .compute_public_key()
        .map_err(|_| TermBaseError::new(ErrorCode::CryptoError, "X25519 epk compute failed"))?;

    let mut shared = Zeroizing::new(Vec::new());
    agreement::agree_ephemeral(
        eph,
        UnparsedPublicKey::new(&X25519, recipient_x25519_pub),
        TermBaseError::new(ErrorCode::CryptoError, "X25519 agreement failed"),
        |secret| {
            shared.extend_from_slice(secret);
            Ok(())
        },
    )?;

    let mut salt = Vec::with_capacity(64);
    salt.extend_from_slice(epk_bytes.as_ref());
    salt.extend_from_slice(recipient_x25519_pub);
    let wrap_key = derive_hkdf_key_32(&shared, &salt, "vault-key-wrap", origin)?;

    let mut aad = build_hkdf_domain_info("vault-key-wrap-aad", origin)?;
    append_length_prefixed(&mut aad, scope.as_bytes())?;
    aad.extend_from_slice(&kv.to_be_bytes());
    aad.extend_from_slice(epk_bytes.as_ref());

    let mut ct = Zeroizing::new(vault_key.to_vec());
    let cipher = LessSafeKey::new(
        UnboundKey::new(&AES_256_GCM, wrap_key.as_ref())
            .map_err(|_| TermBaseError::new(ErrorCode::CryptoError, "invalid wrap key"))?,
    );
    // Ephemeral X25519 key guarantees unique per-wrap derived key, allowing deterministic 0-nonce per RFC 9180 single-shot.
    cipher
        .seal_in_place_append_tag(
            Nonce::assume_unique_for_key([0u8; 12]),
            Aad::from(aad.as_slice()),
            &mut *ct,
        )
        .map_err(|_| TermBaseError::new(ErrorCode::CryptoError, "VK wrap seal failed"))?;

    let signer = Ed25519KeyPair::from_seed_unchecked(sender_ed25519_seed)
        .map_err(|_| TermBaseError::new(ErrorCode::CryptoError, "invalid sender Ed25519 seed"))?;
    let mut sig_input = aad;
    sig_input.extend_from_slice(ct.as_slice());
    let sig = signer.sign(&sig_input);

    Ok(VaultKeyWrap {
        suite: CRYPTO_SUITE_ID.to_owned(),
        kv,
        epk_b64: URL_SAFE_NO_PAD.encode(epk_bytes.as_ref()),
        ciphertext_b64: URL_SAFE_NO_PAD.encode(ct.as_slice()),
        signature_b64: URL_SAFE_NO_PAD.encode(sig.as_ref()),
    })
}

/// Verifies the Ed25519 sender signature and unwraps a 256-bit Vault Key (`VK`) using the
/// recipient device's persistent 32-byte X25519 DEK seed.
pub fn unwrap_vault_key_for_member(
    wrap: &VaultKeyWrap,
    recipient_x25519_seed: &[u8; 32],
    sender_ed25519_pub: &[u8; 32],
    scope: &str,
    origin: &str,
) -> Result<Zeroizing<[u8; 32]>> {
    if wrap.suite != CRYPTO_SUITE_ID {
        return Err(TermBaseError::new(
            ErrorCode::CryptoError,
            "unsupported vault key wrap suite",
        ));
    }
    let epk = decode_key_32_b64(&wrap.epk_b64)?;
    let mut ct = Zeroizing::new(
        URL_SAFE_NO_PAD
            .decode(wrap.ciphertext_b64.trim())
            .or_else(|_| STANDARD.decode(wrap.ciphertext_b64.trim()))
            .map_err(|_| {
                TermBaseError::new(ErrorCode::CryptoError, "invalid VK wrap ciphertext base64")
            })?,
    );
    let sig = URL_SAFE_NO_PAD
        .decode(wrap.signature_b64.trim())
        .or_else(|_| STANDARD.decode(wrap.signature_b64.trim()))
        .map_err(|_| {
            TermBaseError::new(ErrorCode::CryptoError, "invalid VK wrap signature base64")
        })?;

    let mut aad = build_hkdf_domain_info("vault-key-wrap-aad", origin)?;
    append_length_prefixed(&mut aad, scope.as_bytes())?;
    aad.extend_from_slice(&wrap.kv.to_be_bytes());
    aad.extend_from_slice(epk.as_ref());

    // Authenticate sender signature BEFORE attempting X25519 ECDH / AES-GCM decryption.
    let mut sig_input = Vec::with_capacity(aad.len() + ct.len());
    sig_input.extend_from_slice(&aad);
    sig_input.extend_from_slice(ct.as_slice());
    let verifier = SigPublicKey::new(&ED25519, sender_ed25519_pub);
    verifier.verify(&sig_input, &sig).map_err(|_| {
        TermBaseError::new(
            ErrorCode::CryptoError,
            "vault key wrap Ed25519 signature verification failed",
        )
    })?;

    let priv_key = PrivateKey::from_private_key(&X25519, recipient_x25519_seed)
        .map_err(|_| TermBaseError::new(ErrorCode::CryptoError, "invalid recipient X25519 seed"))?;
    let recipient_pub = priv_key
        .compute_public_key()
        .map_err(|_| TermBaseError::new(ErrorCode::CryptoError, "X25519 recipient pub failed"))?;

    let mut shared = Zeroizing::new(Vec::new());
    agreement::agree(
        &priv_key,
        UnparsedPublicKey::new(&X25519, epk.as_ref()),
        TermBaseError::new(ErrorCode::CryptoError, "X25519 unwrap agreement failed"),
        |secret| {
            shared.extend_from_slice(secret);
            Ok(())
        },
    )?;

    let mut salt = Vec::with_capacity(64);
    salt.extend_from_slice(epk.as_ref());
    salt.extend_from_slice(recipient_pub.as_ref());
    let wrap_key = derive_hkdf_key_32(&shared, &salt, "vault-key-wrap", origin)?;

    let cipher = LessSafeKey::new(
        UnboundKey::new(&AES_256_GCM, wrap_key.as_ref())
            .map_err(|_| TermBaseError::new(ErrorCode::CryptoError, "invalid unwrap key"))?,
    );
    let plain = cipher
        .open_in_place(
            Nonce::assume_unique_for_key([0u8; 12]),
            Aad::from(aad.as_slice()),
            ct.as_mut(),
        )
        .map_err(|_| TermBaseError::new(ErrorCode::CryptoError, "VK unwrap AES-GCM failed"))?;

    let arr: [u8; 32] = plain
        .try_into()
        .map_err(|_| TermBaseError::new(ErrorCode::CryptoError, "unwrapped VK must be 32 bytes"))?;
    Ok(Zeroizing::new(arr))
}

/// Canonical destination binding for reusable vault-wide Keychain items (`keychain_item`).
#[must_use]
pub fn keychain_canonical_destination() -> CredentialDestination {
    CredentialDestination {
        protocol: "keychain".to_owned(),
        host: "*".to_owned(),
        port: 0,
        username: String::new(),
        jump_chain_hash: String::new(),
    }
}

/// Maps a Keychain item's `kind` (`password`, `ed25519`, `rsa`, `ecdsa`, etc.) to its canonical
/// Suite `tb1` AAD `secret_kind` label.
#[must_use]
pub fn keychain_secret_kind_label(kind: &str) -> &'static str {
    if kind.eq_ignore_ascii_case("password") {
        "host_password"
    } else {
        "ssh_private_key"
    }
}

/// Encrypts a reusable Keychain item's password or private key into a Suite `tb1` `SecretEnvelope`.
pub fn seal_keychain_secret_envelope(
    vault_key: &[u8; 32],
    kv: u32,
    origin: &str,
    scope: &str,
    record_id: &str,
    kind: &str,
    secret: &str,
) -> Result<SecretEnvelope> {
    let ctx = EnvelopeAadContext {
        origin,
        scope,
        parent_kind: "keychain_item",
        record_id,
        secret_kind: keychain_secret_kind_label(kind),
        kv,
    };
    seal_secret_envelope(vault_key, ctx, secret, keychain_canonical_destination())
}

/// Decrypts a reusable Keychain item's Suite `tb1` `SecretEnvelope` using `vault_key`.
pub fn open_keychain_secret_envelope(
    vault_key: &[u8; 32],
    origin: &str,
    scope: &str,
    record_id: &str,
    kind: &str,
    envelope: &SecretEnvelope,
) -> Result<Zeroizing<String>> {
    let ctx = EnvelopeAadContext {
        origin,
        scope,
        parent_kind: "keychain_item",
        record_id,
        secret_kind: keychain_secret_kind_label(kind),
        kv: envelope.kv,
    };
    open_secret_envelope(vault_key, ctx, envelope, &keychain_canonical_destination())
}

/// Computes a deterministic 5-word SAS verification phrase from a commit-then-reveal transcript.
pub fn derive_sas_5_words(transcript: &[u8]) -> [String; 5] {
    let sum = digest::digest(&SHA256, transcript);
    let bytes = sum.as_ref();
    std::array::from_fn(|i| {
        let idx = usize::from(bytes[i]) % SAS_WORDLIST.len();
        SAS_WORDLIST[idx].to_owned()
    })
}

/// Formats a teammate's scannable `TBF1:` verification QR code and 6-word fingerprint phrase.
pub fn teammate_verification_qr_and_words(
    account_id: &str,
    signing_pub: &[u8; 32],
    enc_pub: &[u8; 32],
) -> (String, [String; 6]) {
    let mut material = Vec::with_capacity(account_id.len() + 64);
    material.extend_from_slice(account_id.as_bytes());
    material.extend_from_slice(signing_pub);
    material.extend_from_slice(enc_pub);
    let sum = digest::digest(&SHA256, &material);
    let qr = format!(
        "TBF1:{}:{}",
        account_id,
        URL_SAFE_NO_PAD.encode(&sum.as_ref()[..20])
    );
    let words = std::array::from_fn(|i| {
        let idx = usize::from(sum.as_ref()[i]) % SAS_WORDLIST.len();
        SAS_WORDLIST[idx].to_owned()
    });
    (qr, words)
}

/// Decodes a base64url (or standard base64) Ed25519 JWK `x` parameter into a 32-byte public key.
pub fn decode_ed25519_jwk_x(x_b64: &str) -> Result<[u8; 32]> {
    let raw = URL_SAFE_NO_PAD
        .decode(x_b64)
        .or_else(|_| STANDARD.decode(x_b64))
        .map_err(|_| {
            TermBaseError::new(ErrorCode::CryptoError, "invalid Ed25519 JWK x encoding")
        })?;
    raw.try_into().map_err(|_| {
        TermBaseError::new(
            ErrorCode::CryptoError,
            "Ed25519 public key must be 32 bytes",
        )
    })
}

/// Verifies an Ed25519-signed OTA manifest payload (`termbase-update-v1`).
pub fn verify_ota_signature(
    public_key_bytes: &[u8; 32],
    canonical_payload: &str,
    signature_b64: &str,
) -> Result<()> {
    if !canonical_payload.starts_with(OTA_SIGNATURE_DOMAIN) {
        return Err(TermBaseError::new(
            ErrorCode::CryptoError,
            "OTA payload missing termbase-update-v1 domain prefix",
        ));
    }
    let sig = STANDARD
        .decode(signature_b64)
        .or_else(|_| URL_SAFE_NO_PAD.decode(signature_b64))
        .map_err(|_| TermBaseError::new(ErrorCode::CryptoError, "invalid OTA signature base64"))?;
    let verifier = SigPublicKey::new(&ED25519, public_key_bytes);
    verifier
        .verify(canonical_payload.as_bytes(), &sig)
        .map_err(|_| TermBaseError::new(ErrorCode::CryptoError, "OTA Ed25519 signature invalid"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hkdf_domain_info_uses_deterministic_length_prefixing() {
        let info = build_hkdf_domain_info("identity", "https://api.termbase.app").unwrap();
        let expected_label = b"termbase/v1/identity";
        let expected_suite = b"tb1";
        let expected_origin = b"https://api.termbase.app";

        let mut expected = Vec::new();
        expected.extend_from_slice(&u32::try_from(expected_label.len()).unwrap().to_be_bytes());
        expected.extend_from_slice(expected_label);
        expected.extend_from_slice(&u32::try_from(expected_suite.len()).unwrap().to_be_bytes());
        expected.extend_from_slice(expected_suite);
        expected.extend_from_slice(&u32::try_from(expected_origin.len()).unwrap().to_be_bytes());
        expected.extend_from_slice(expected_origin);

        assert_eq!(info, expected);
    }

    #[test]
    fn recovery_key_crockford_roundtrip_and_tamper_detection() {
        let key = [0x42u8; 32];
        let encoded = encode_recovery_key(&key);
        assert_eq!(encoded.replace('-', "").len(), RECOVERY_KEY_CROCKFORD_LEN);
        let decoded = decode_recovery_key(&encoded).unwrap();
        assert_eq!(*decoded, key);

        // Corrupt a single character -> checksum must reject.
        let mut tampered = encoded.into_bytes();
        tampered[0] = if tampered[0] == b'A' { b'B' } else { b'A' };
        assert!(decode_recovery_key(&String::from_utf8(tampered).unwrap()).is_err());
    }

    #[test]
    fn destination_bound_secret_envelope_blocks_host_redirection() {
        let vk = [0x11u8; 32];
        let ctx = EnvelopeAadContext {
            origin: "https://api.termbase.app",
            scope: "org:0196f1a2-0000-7000-8000-000000000001",
            parent_kind: "keychain_item",
            record_id: "key-prod-01",
            secret_kind: "ssh_private_key",
            kv: 1,
        };
        let dest = CredentialDestination {
            protocol: "ssh".to_owned(),
            host: "10.0.4.12".to_owned(),
            port: 22,
            username: "deploy".to_owned(),
            jump_chain_hash: "sha256:bastion-sg".to_owned(),
        };
        let env = seal_secret_envelope(&vk, ctx, "OPENSSH-TEST-SECRET", dest.clone()).unwrap();
        let opened = open_secret_envelope(&vk, ctx, &env, &dest).unwrap();
        assert_eq!(opened.as_str(), "OPENSSH-TEST-SECRET");

        // Compromised server redirects host IP -> MUST refuse credential release!
        let mut attacker_dest = dest;
        attacker_dest.host = "evil.attacker.example".to_owned();
        let err = open_secret_envelope(&vk, ctx, &env, &attacker_dest).unwrap_err();
        assert_eq!(err.code, ErrorCode::CredentialDestinationMismatch);
    }

    #[test]
    fn backward_chaining_key_ring_rotates_and_unseals_history() {
        let vk1 = [0x01u8; 32];
        let vk2 = [0x02u8; 32];
        let entry =
            seal_key_ring_entry(&vk2, &vk1, 1, "team:sre", "https://api.termbase.app").unwrap();
        let recovered =
            open_key_ring_entry(&vk2, &entry, "team:sre", "https://api.termbase.app").unwrap();
        assert_eq!(*recovered, vk1);
        // Removed member holding only vk1 cannot open entry encrypted under vk2!
        assert!(open_key_ring_entry(&vk1, &entry, "team:sre", "https://api.termbase.app").is_err());
    }

    #[test]
    fn ota_ed25519_signature_and_teammate_qr_verify() {
        let (seed, pub_key) = generate_ed25519_seed_and_pub().unwrap();
        let kp = Ed25519KeyPair::from_seed_unchecked(seed.as_ref()).unwrap();
        let payload = "termbase-update-v1|macos|arm64|1.0.1|42";
        let sig_b64 = STANDARD.encode(kp.sign(payload.as_bytes()).as_ref());
        assert!(verify_ota_signature(&pub_key, payload, &sig_b64).is_ok());
        assert!(verify_ota_signature(&pub_key, "tampered", &sig_b64).is_err());

        let (qr, words) = teammate_verification_qr_and_words("acc-1", &pub_key, &[0x99u8; 32]);
        assert!(qr.starts_with("TBF1:acc-1:"));
        assert_eq!(words.len(), 6);
        assert_eq!(derive_sas_5_words(b"commit-reveal-transcript").len(), 5);
    }

    #[test]
    fn vault_key_wrap_unwrap_and_keychain_secret_envelope_roundtrip() {
        let (sender_dsk_seed, sender_dsk_pub) = generate_ed25519_seed_and_pub().unwrap();
        let (recip_dek_seed, recip_dek_pub) = generate_x25519_seed_and_pub().unwrap();
        let vk = generate_random_key_32().unwrap();
        let origin = "https://api.termbase.app";
        let scope = "org:01a2cc2c-2b2d-79f4-8a63-f7b092e1c96b";

        let wrap =
            wrap_vault_key_for_member(&vk, 1, &recip_dek_pub, &sender_dsk_seed, scope, origin)
                .unwrap();
        let unwrapped =
            unwrap_vault_key_for_member(&wrap, &recip_dek_seed, &sender_dsk_pub, scope, origin)
                .unwrap();
        assert_eq!(*unwrapped, *vk);

        // Wrong recipient DEK or wrong scope MUST fail
        let (other_dek_seed, _) = generate_x25519_seed_and_pub().unwrap();
        assert!(
            unwrap_vault_key_for_member(&wrap, &other_dek_seed, &sender_dsk_pub, scope, origin)
                .is_err()
        );
        assert!(
            unwrap_vault_key_for_member(
                &wrap,
                &recip_dek_seed,
                &sender_dsk_pub,
                "personal",
                origin
            )
            .is_err()
        );

        // Seal & open RSA private key for reusable Keychain item
        let pem = "-----BEGIN OPENSSH PRIVATE KEY-----\nTEST-KEY-MATERIAL\n-----END OPENSSH PRIVATE KEY-----";
        let env = seal_keychain_secret_envelope(
            &unwrapped,
            1,
            origin,
            scope,
            "08986dff-cd03-401e-b72a-ac693f8c4451",
            "rsa",
            pem,
        )
        .unwrap();
        let decrypted = open_keychain_secret_envelope(
            &unwrapped,
            origin,
            scope,
            "08986dff-cd03-401e-b72a-ac693f8c4451",
            "rsa",
            &env,
        )
        .unwrap();
        assert_eq!(decrypted.as_str(), pem);

        // Wrong record_id or scope MUST fail AAD verification
        assert!(
            open_keychain_secret_envelope(&unwrapped, origin, scope, "wrong-id", "rsa", &env)
                .is_err()
        );
        assert!(
            open_keychain_secret_envelope(
                &unwrapped,
                origin,
                "personal",
                "08986dff-cd03-401e-b72a-ac693f8c4451",
                "rsa",
                &env
            )
            .is_err()
        );
    }
}
