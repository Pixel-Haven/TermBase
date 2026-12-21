//! Dedicated Keychain item metadata models (never stores raw plaintext secrets in domain structs).

use serde::{Deserialize, Serialize};

/// Supported SSH key and credential kinds managed by TermBase Keychain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyKind {
    /// Ed25519 SSH private key.
    Ed25519,
    /// RSA (SHA-2) SSH private key.
    Rsa,
    /// ECDSA (NIST P-256/P-384) SSH private key.
    Ecdsa,
    /// OpenSSH signed certificate (`*-cert-v01@openssh.com`).
    OpenSshCertificate,
    /// FIDO2 / WebAuthn hardware security key (`sk-ssh-ed25519` / `sk-ecdsa`).
    Fido2HardwareKey,
    /// Apple Secure Enclave non-exportable hardware key.
    AppleSecureEnclave,
    /// Reusable password identity (stored exclusively in OS Keychain / Suite `tb1` envelope).
    Password,
}

/// Non-secret metadata for a Keychain item stored inside a Vault.
///
/// Raw private key bytes, passphrases, and passwords live strictly inside OS secret stores
/// or encrypted Suite `v1` (`tb1`) destination-bound `secret_envelope` payloads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeychainItem {
    /// Stable keychain item identifier.
    pub id: String,
    /// Owning vault identifier.
    pub vault_id: String,
    /// Human-readable label shown in the Keychain view.
    pub label: String,
    /// Credential / key algorithm kind.
    pub kind: KeyKind,
    /// Optional default SSH username paired with this identity.
    pub default_username: Option<String>,
    /// Public key SHA-256 fingerprint (`SHA256:...`), when applicable.
    pub public_key_fingerprint: Option<String>,
    /// OpenSSH public key line, when applicable.
    pub public_key_openssh: Option<String>,
    /// Whether this item is hardware-backed and non-exportable.
    pub hardware_backed: bool,
    /// Optional reference handle into the local OS secret store (DeviceOnly).
    pub local_secret_handle: Option<String>,
}
