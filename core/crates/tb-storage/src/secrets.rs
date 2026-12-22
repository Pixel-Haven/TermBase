//! Self-contained, zero-OS-dependency AES-256-GCM local secret vault (`secrets.tbvault`).
//!
//! Eliminates reliance on Apple Keychain, Windows Credential Manager, or Linux `libsecret`.
//! Each secret entry `(namespace, account) -> plaintext` is encrypted with a fresh 96-bit
//! CSPRNG nonce under a `0600` 256-bit local master key (`vault.key`) stored alongside
//! `vault.json`, authenticated with AAD `termbase-secret-v1:<namespace>:<account>`, and
//! written atomically via `0600` + `sync_all` + `rename`.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use aws_lc_rs::rand::{SecureRandom, SystemRandom};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};
use tb_core::{ErrorCode, Result, TermBaseError};
use zeroize::Zeroizing;

use crate::RESTRICTED_FILE_MODE;

const SECRET_VAULT_FORMAT_VERSION: u32 = 1;
const SECRET_AAD_PREFIX: &str = "termbase-secret-v1";

#[derive(Debug, Clone, Serialize, Deserialize)]
struct EncryptedSecretEntry {
    nonce_b64: String,
    ciphertext_b64: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct EncryptedSecretFile {
    version: u32,
    cipher: String,
    entries: BTreeMap<String, EncryptedSecretEntry>,
}

impl Default for EncryptedSecretFile {
    fn default() -> Self {
        Self {
            version: SECRET_VAULT_FORMAT_VERSION,
            cipher: "aes-256-gcm".to_owned(),
            entries: BTreeMap::new(),
        }
    }
}

fn secret_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

fn vault_dir_for(vault_path: &Path) -> PathBuf {
    vault_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
}

/// Returns the sibling encrypted secrets file path (`secrets.tbvault`) for `vault_path`.
pub fn secret_vault_path(vault_path: &Path) -> PathBuf {
    vault_dir_for(vault_path).join("secrets.tbvault")
}

/// Returns the sibling `0600` 256-bit master key file path (`vault.key`) for `vault_path`.
pub fn secret_master_key_path(vault_path: &Path) -> PathBuf {
    vault_dir_for(vault_path).join("vault.key")
}

fn composite_key(namespace: &str, account: &str) -> Result<String> {
    let ns = namespace.trim();
    let acct = account.trim();
    if ns.is_empty() || acct.is_empty() {
        return Err(TermBaseError::new(
            ErrorCode::InvalidInput,
            "secret namespace and account must be non-empty",
        ));
    }
    Ok(format!("{ns}:{acct}"))
}

fn write_atomic_0600(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|e| {
            TermBaseError::new(
                ErrorCode::StorageError,
                format!("failed to create secret vault directory: {e}"),
            )
        })?;
    }
    let tmp = path.with_extension("tbvault.tmp");
    let mut file = File::create(&tmp).map_err(|e| {
        TermBaseError::new(
            ErrorCode::StorageError,
            format!("failed to create temp secret file: {e}"),
        )
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(RESTRICTED_FILE_MODE))
            .map_err(|e| {
                TermBaseError::new(
                    ErrorCode::StorageError,
                    format!("failed to apply 0600 mode to secret file: {e}"),
                )
            })?;
    }
    file.write_all(bytes).map_err(|e| {
        TermBaseError::new(
            ErrorCode::StorageError,
            format!("failed to write secret file: {e}"),
        )
    })?;
    file.sync_all().map_err(|e| {
        TermBaseError::new(
            ErrorCode::StorageError,
            format!("failed to fsync secret file: {e}"),
        )
    })?;
    drop(file);
    fs::rename(&tmp, path).map_err(|e| {
        TermBaseError::new(
            ErrorCode::StorageError,
            format!("failed to atomically replace secret file: {e}"),
        )
    })
}

fn load_or_create_master_key(vault_path: &Path) -> Result<Zeroizing<[u8; 32]>> {
    let key_path = secret_master_key_path(vault_path);
    if key_path.exists() {
        let raw = Zeroizing::new(fs::read_to_string(&key_path).map_err(|e| {
            TermBaseError::new(
                ErrorCode::StorageError,
                format!("failed to read local vault master key: {e}"),
            )
        })?);
        let decoded = Zeroizing::new(STANDARD.decode(raw.trim()).map_err(|e| {
            TermBaseError::new(
                ErrorCode::CryptoError,
                format!("corrupted local vault master key encoding: {e}"),
            )
        })?);
        if decoded.len() != 32 {
            return Err(TermBaseError::new(
                ErrorCode::CryptoError,
                "local vault master key must be 32 bytes",
            ));
        }
        let mut key = Zeroizing::new([0u8; 32]);
        key.copy_from_slice(&decoded);
        return Ok(key);
    }

    let rng = SystemRandom::new();
    let mut key = Zeroizing::new([0u8; 32]);
    rng.fill(key.as_mut()).map_err(|_| {
        TermBaseError::new(
            ErrorCode::CryptoError,
            "CSPRNG failed while creating local vault master key",
        )
    })?;
    let encoded = Zeroizing::new(STANDARD.encode(key.as_ref()));
    write_atomic_0600(&key_path, encoded.as_bytes())?;
    Ok(key)
}

fn load_secret_file(path: &Path) -> Result<EncryptedSecretFile> {
    if !path.exists() {
        return Ok(EncryptedSecretFile::default());
    }
    let raw = fs::read(path).map_err(|e| {
        TermBaseError::new(
            ErrorCode::StorageError,
            format!("failed to read secrets.tbvault: {e}"),
        )
    })?;
    serde_json::from_slice(&raw).map_err(|e| {
        TermBaseError::new(
            ErrorCode::StorageError,
            format!("failed to parse secrets.tbvault: {e}"),
        )
    })
}

fn save_secret_file(path: &Path, file: &EncryptedSecretFile) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(file).map_err(|e| {
        TermBaseError::new(
            ErrorCode::StorageError,
            format!("failed to serialize secrets.tbvault: {e}"),
        )
    })?;
    write_atomic_0600(path, &bytes)
}

fn seal_entry(key_bytes: &[u8; 32], id: &str, plaintext: &str) -> Result<EncryptedSecretEntry> {
    let unbound = UnboundKey::new(&AES_256_GCM, key_bytes)
        .map_err(|_| TermBaseError::new(ErrorCode::CryptoError, "invalid AES-256-GCM key"))?;
    let key = LessSafeKey::new(unbound);
    let mut nonce_bytes = [0u8; 12];
    SystemRandom::new().fill(&mut nonce_bytes).map_err(|_| {
        TermBaseError::new(ErrorCode::CryptoError, "CSPRNG nonce generation failed")
    })?;
    let nonce = Nonce::assume_unique_for_key(nonce_bytes);
    let aad_str = format!("{SECRET_AAD_PREFIX}:{id}");
    let mut buf = plaintext.as_bytes().to_vec();
    key.seal_in_place_append_tag(nonce, Aad::from(aad_str.as_bytes()), &mut buf)
        .map_err(|_| TermBaseError::new(ErrorCode::CryptoError, "AES-256-GCM seal failed"))?;
    Ok(EncryptedSecretEntry {
        nonce_b64: STANDARD.encode(nonce_bytes),
        ciphertext_b64: STANDARD.encode(buf),
    })
}

fn open_entry(
    key_bytes: &[u8; 32],
    id: &str,
    entry: &EncryptedSecretEntry,
) -> Result<Zeroizing<String>> {
    let unbound = UnboundKey::new(&AES_256_GCM, key_bytes)
        .map_err(|_| TermBaseError::new(ErrorCode::CryptoError, "invalid AES-256-GCM key"))?;
    let key = LessSafeKey::new(unbound);
    let nonce_vec = STANDARD
        .decode(&entry.nonce_b64)
        .map_err(|_| TermBaseError::new(ErrorCode::CryptoError, "invalid secret nonce"))?;
    let nonce_arr: [u8; 12] = nonce_vec
        .try_into()
        .map_err(|_| TermBaseError::new(ErrorCode::CryptoError, "secret nonce must be 12 bytes"))?;
    let nonce = Nonce::assume_unique_for_key(nonce_arr);
    let mut ct = STANDARD
        .decode(&entry.ciphertext_b64)
        .map_err(|_| TermBaseError::new(ErrorCode::CryptoError, "invalid secret ciphertext"))?;
    let aad_str = format!("{SECRET_AAD_PREFIX}:{id}");
    let pt = key
        .open_in_place(nonce, Aad::from(aad_str.as_bytes()), &mut ct)
        .map_err(|_| {
            TermBaseError::new(
                ErrorCode::CryptoError,
                "secret authentication tag verification failed",
            )
        })?;
    let text = String::from_utf8(pt.to_vec()).map_err(|_| {
        TermBaseError::new(
            ErrorCode::CryptoError,
            "decrypted secret is not valid UTF-8",
        )
    })?;
    Ok(Zeroizing::new(text))
}

/// Encrypts and atomically stores a secret under `(namespace, account)` in TermBase's
/// self-contained AES-256-GCM `secrets.tbvault` store alongside `vault_path`.
pub fn save_local_secret(
    vault_path: &Path,
    namespace: &str,
    account: &str,
    value: &str,
) -> Result<()> {
    let id = composite_key(namespace, account)?;
    let _guard = secret_lock()
        .lock()
        .map_err(|_| TermBaseError::new(ErrorCode::StorageError, "secret vault lock poisoned"))?;
    let key = load_or_create_master_key(vault_path)?;
    let sec_path = secret_vault_path(vault_path);
    let mut doc = load_secret_file(&sec_path)?;
    let sealed = seal_entry(&key, &id, value)?;
    doc.entries.insert(id, sealed);
    save_secret_file(&sec_path, &doc)
}

/// Decrypts and returns a secret from TermBase's self-contained `secrets.tbvault` store,
/// returning `Ok(None)` if no entry exists for `(namespace, account)`.
pub fn load_local_secret(
    vault_path: &Path,
    namespace: &str,
    account: &str,
) -> Result<Option<Zeroizing<String>>> {
    let id = composite_key(namespace, account)?;
    let _guard = secret_lock()
        .lock()
        .map_err(|_| TermBaseError::new(ErrorCode::StorageError, "secret vault lock poisoned"))?;
    let sec_path = secret_vault_path(vault_path);
    if !sec_path.exists() {
        return Ok(None);
    }
    let key_path = secret_master_key_path(vault_path);
    if !key_path.exists() {
        return Ok(None);
    }
    let key = load_or_create_master_key(vault_path)?;
    let doc = load_secret_file(&sec_path)?;
    let Some(entry) = doc.entries.get(&id) else {
        return Ok(None);
    };
    open_entry(&key, &id, entry).map(Some)
}

/// Deletes a secret entry from TermBase's self-contained `secrets.tbvault` store.
pub fn delete_local_secret(vault_path: &Path, namespace: &str, account: &str) -> Result<()> {
    let id = composite_key(namespace, account)?;
    let _guard = secret_lock()
        .lock()
        .map_err(|_| TermBaseError::new(ErrorCode::StorageError, "secret vault lock poisoned"))?;
    let sec_path = secret_vault_path(vault_path);
    if !sec_path.exists() {
        return Ok(());
    }
    let mut doc = load_secret_file(&sec_path)?;
    if doc.entries.remove(&id).is_some() {
        save_secret_file(&sec_path, &doc)?;
    }
    Ok(())
}

/// Copies a secret from `from_account` to `to_account` (re-encrypted under a fresh nonce/AAD).
pub fn copy_local_secret(
    vault_path: &Path,
    namespace: &str,
    from_account: &str,
    to_account: &str,
) -> Result<bool> {
    let Some(secret) = load_local_secret(vault_path, namespace, from_account)? else {
        return Ok(false);
    };
    save_local_secret(vault_path, namespace, to_account, &secret)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aes_gcm_local_secret_vault_roundtrips_copies_deletes_and_rejects_tamper() {
        let dir =
            std::env::temp_dir().join(format!("termbase-secret-vault-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let vault = dir.join("vault.json");

        assert!(
            load_local_secret(&vault, "host-secrets", "host:h1:password")
                .unwrap()
                .is_none()
        );

        save_local_secret(&vault, "host-secrets", "host:h1:password", "s3cr3t-pass!").unwrap();
        let loaded = load_local_secret(&vault, "host-secrets", "host:h1:password")
            .unwrap()
            .unwrap();
        assert_eq!(loaded.as_str(), "s3cr3t-pass!");

        // Raw file must never contain plaintext secret
        let raw = fs::read_to_string(secret_vault_path(&vault)).unwrap();
        assert!(!raw.contains("s3cr3t-pass!"));

        // Copy re-encrypts under a fresh nonce & AAD for the duplicated host
        assert!(
            copy_local_secret(
                &vault,
                "host-secrets",
                "host:h1:password",
                "host:h2:password"
            )
            .unwrap()
        );
        let copied = load_local_secret(&vault, "host-secrets", "host:h2:password")
            .unwrap()
            .unwrap();
        assert_eq!(copied.as_str(), "s3cr3t-pass!");

        // Swapping ciphertext across accounts must fail AAD authentication
        let mut doc = load_secret_file(&secret_vault_path(&vault)).unwrap();
        let h1_entry = doc
            .entries
            .get("host-secrets:host:h1:password")
            .cloned()
            .unwrap();
        doc.entries
            .insert("host-secrets:host:h2:password".to_owned(), h1_entry);
        save_secret_file(&secret_vault_path(&vault), &doc).unwrap();
        assert!(load_local_secret(&vault, "host-secrets", "host:h2:password").is_err());

        // Delete works cleanly
        delete_local_secret(&vault, "host-secrets", "host:h1:password").unwrap();
        assert!(
            load_local_secret(&vault, "host-secrets", "host:h1:password")
                .unwrap()
                .is_none()
        );

        let _ = fs::remove_dir_all(&dir);
    }
}
