//! Clean-room SSHv2 transport descriptors and strict TOFU `known_hosts` SHA-256 verification.

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use std::collections::BTreeMap;

use aws_lc_rs::digest::{self, SHA256};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD_NO_PAD;
use tb_core::{ErrorCode, Protocol, Result, TermBaseError};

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

/// Computes canonical OpenSSH `SHA256:<base64>` host key fingerprint over raw public key wire bytes.
pub fn host_key_fingerprint_sha256(public_key_wire: &[u8]) -> String {
    let sum = digest::digest(&SHA256, public_key_wire);
    format!("SHA256:{}", STANDARD_NO_PAD.encode(sum.as_ref()))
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
#[derive(Debug, Default, Clone)]
pub struct KnownHostsStore {
    pins: BTreeMap<String, String>,
}

impl KnownHostsStore {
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
}

fn canonical_host_key(host: &str, port: u16) -> String {
    if port == 22 {
        host.to_ascii_lowercase()
    } else {
        format!("[{}]:{port}", host.to_ascii_lowercase())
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
}
