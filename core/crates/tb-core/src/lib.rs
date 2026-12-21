//! Core domain models, protocol descriptors, environment classifications,
//! vault RBAC primitives, pure-neutral theme tokens, and stable error codes
//! shared across all `termbase-core` crates.
//!
//! Architectural invariant: `tb-core` depends on **no** other workspace crate.

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

pub mod error;
pub mod host;
pub mod keychain;
pub mod theme;
pub mod tunnel;
pub mod vault;
pub mod workspace;

pub use error::{ErrorCode, Result, TermBaseError};
pub use host::{
    AiPolicy, EnvironmentTier, HookSpec, Host, JumpHop, Protocol, RdpConfig, SafeModeLevel,
    SerialConfig, SerialFlowControl, SerialParity, SerialStopBits,
};
pub use keychain::{KeyKind, KeychainItem};
pub use theme::{EnvironmentChrome, ThemePalette, ThemeVariant};
pub use tunnel::{TunnelDirection, TunnelRule};
pub use vault::{Group, Vault, VaultRole, VaultScope, VaultSyncPolicy};
pub use workspace::{KeymapPreset, PaneNode, Snippet, SplitAxis, WorkspaceLayout};

/// Current TermBase core semantic version.
pub const CORE_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Default managed TermBase Cloud API origin (`PROFILE=saas`).
pub const DEFAULT_CLOUD_API_ORIGIN: &str = "https://api.termbase.app";

/// Default managed TermBase Account / OAuth2 origin (`PROFILE=saas`).
pub const DEFAULT_CLOUD_ACCOUNT_ORIGIN: &str = "https://account.termbase.app";
