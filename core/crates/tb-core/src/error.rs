//! Typed errors and stable machine-readable error codes for TermBase.

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Stable machine-readable error codes shared across core, FFI, CLI, MCP, and cloud APIs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// Input failed validation or invariant check.
    InvalidInput,
    /// Requested resource was not found.
    NotFound,
    /// Operation denied by RBAC, Safe Mode, or policy.
    PermissionDenied,
    /// Authentication credentials were missing or rejected by the remote host or server.
    AuthFailed,
    /// Step-up authentication (`max_age=0`) or biometric verification is required.
    StepUpRequired,
    /// Destructive command intercepted by Production Safe Mode.
    SafeModeBlocked,
    /// Remote host key changed or failed verification.
    HostKeyMismatch,
    /// Destination-bound secret envelope did not match target host/jump chain.
    CredentialDestinationMismatch,
    /// Cryptographic operation, signature, or envelope check failed.
    CryptoError,
    /// Sync cursor expired or belonged to a previous epoch.
    CursorExpired,
    /// Optimistic concurrency version conflict during sync push.
    SyncConflict,
    /// Transport, socket, or protocol failure.
    TransportError,
    /// Local storage or persistence failure.
    StorageError,
    /// Remote API returned an HTTP error or RFC 9457 problem.
    CloudApiError,
    /// Feature is disabled by deployment profile or policy.
    FeatureDisabled,
    /// Feature stub not yet implemented in the current milestone.
    Unsupported,
}

impl ErrorCode {
    /// Returns the canonical snake_case code string.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidInput => "invalid_input",
            Self::NotFound => "not_found",
            Self::PermissionDenied => "permission_denied",
            Self::AuthFailed => "auth_failed",
            Self::StepUpRequired => "step_up_required",
            Self::SafeModeBlocked => "safe_mode_blocked",
            Self::HostKeyMismatch => "host_key_mismatch",
            Self::CredentialDestinationMismatch => "credential_destination_mismatch",
            Self::CryptoError => "crypto_error",
            Self::CursorExpired => "cursor_expired",
            Self::SyncConflict => "sync_conflict",
            Self::TransportError => "transport_error",
            Self::StorageError => "storage_error",
            Self::CloudApiError => "cloud_api_error",
            Self::FeatureDisabled => "feature_disabled",
            Self::Unsupported => "unsupported",
        }
    }
}

/// Canonical error type returned by `termbase-core` crates.
#[derive(Debug, Error)]
#[error("[{code:?}] {message}")]
pub struct TermBaseError {
    /// Stable machine-readable error code.
    pub code: ErrorCode,
    /// Human-readable error detail (must never contain secrets or raw credentials).
    pub message: String,
}

impl TermBaseError {
    /// Creates a new typed error with a stable code and sanitized detail message.
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    /// Shorthand for an `InvalidInput` error.
    pub fn invalid_input(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::InvalidInput, message)
    }

    /// Shorthand for an `Unsupported` error.
    pub fn unsupported(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Unsupported, message)
    }
}

/// Crate-wide convenience `Result` alias.
pub type Result<T> = std::result::Result<T, TermBaseError>;
