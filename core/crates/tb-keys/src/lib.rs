//! Zero-I/O Suite `v1` (`tb1`) zero-knowledge E2EE cryptography specification and helpers.
//!
//! Architectural invariant: `tb-keys` performs **ZERO I/O** (no Tokio, no filesystem,
//! no network, no SQLite). Full `aws-lc-rs` HPKE/AES-256-GCM/Ed25519/HKDF-SHA256
//! implementation and KAT vectors land in Milestone 2.

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use tb_core::{ErrorCode, Result, TermBaseError};

/// Canonical Suite `v1` identifier embedded in all envelopes and HKDF domain labels.
pub const CRYPTO_SUITE_ID: &str = "tb1";

/// Signature domain prefix for Ed25519 OTA update verification (`termbase-update-v1`).
pub const OTA_SIGNATURE_DOMAIN: &str = "termbase-update-v1";

/// Recovery Key encoded length in Crockford Base32 characters (14 groups of 4 = 56 chars).
pub const RECOVERY_KEY_CROCKFORD_LEN: usize = 56;

/// Minimum and maximum ISO/IEC 7816-4 envelope bucket padding sizes in bytes.
pub const ENVELOPE_BUCKET_MIN_BYTES: usize = 64;
/// Maximum ISO/IEC 7816-4 bucket alignment ceiling for small secret envelopes.
pub const ENVELOPE_BUCKET_MAX_BYTES: usize = 4096;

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
    fn hkdf_domain_info_rejects_empty_inputs() {
        assert!(build_hkdf_domain_info("", "https://api.termbase.app").is_err());
        assert!(build_hkdf_domain_info("identity", "").is_err());
    }
}
