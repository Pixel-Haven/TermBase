//! Hierarchical Vault, Group, Sync Scope, Policy, and 4-tier RBAC models.

use serde::{Deserialize, Serialize};

use crate::error::{ErrorCode, Result, TermBaseError};
use crate::host::{AiPolicy, EnvironmentTier, HookSpec, JumpHop, SafeModeLevel};

/// Four-tier RBAC role enforced across Personal, Organization, and Team Vaults.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VaultRole {
    /// Decrypt and connect only; server rejects all sync write mutations with `403`.
    Readonly,
    /// Read, create, and edit vault items.
    Member,
    /// Member capabilities plus member/team management, vault settings, and Vault Key rotation.
    Admin,
    /// Full control including org deletion, billing, and ownership transfer.
    Owner,
}

impl VaultRole {
    /// Returns `true` if this role may create, update, or delete vault records.
    pub const fn can_write_records(self) -> bool {
        matches!(self, Self::Member | Self::Admin | Self::Owner)
    }

    /// Returns `true` if this role may manage members and rotate the E2EE Vault Key.
    pub const fn can_manage_members(self) -> bool {
        matches!(self, Self::Admin | Self::Owner)
    }

    /// Returns `true` if this role may delete an organization or manage billing ownership.
    pub const fn can_delete_org(self) -> bool {
        matches!(self, Self::Owner)
    }
}

/// Sync scope identifier corresponding to `/v2/sync/scopes/{scope}`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "type", content = "id", rename_all = "snake_case")]
pub enum VaultScope {
    /// User's personal E2EE vault (`personal`).
    Personal,
    /// Organization-wide E2EE vault (`org:<uuid>`).
    Org(String),
    /// Isolated Team E2EE vault (`team:<uuid>`).
    Team(String),
}

impl VaultScope {
    /// Formats the scope in canonical `/v2` wire notation (`personal`, `org:<id>`, `team:<id>`).
    pub fn to_wire_id(&self) -> String {
        match self {
            Self::Personal => String::from("personal"),
            Self::Org(id) => format!("org:{id}"),
            Self::Team(id) => format!("team:{id}"),
        }
    }

    /// Parses canonical `/v2` wire notation into a typed `VaultScope`.
    pub fn parse_wire_id(raw: &str) -> Result<Self> {
        if raw == "personal" {
            return Ok(Self::Personal);
        }
        if let Some(id) = raw.strip_prefix("org:")
            && !id.is_empty()
        {
            return Ok(Self::Org(id.to_owned()));
        }
        if let Some(id) = raw.strip_prefix("team:")
            && !id.is_empty()
        {
            return Ok(Self::Team(id.to_owned()));
        }
        Err(TermBaseError::new(
            ErrorCode::InvalidInput,
            format!("invalid vault scope identifier: {raw}"),
        ))
    }
}

/// Organization-level sync policy toggles mirrored by `termbase-cloud`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultSyncPolicy {
    /// Whether SSH private keys and credential envelopes may sync inside this vault.
    pub key_sync: bool,
    /// Whether pre-connect/post-disconnect hooks may sync (still `ApprovalRequired` locally).
    pub hook_sync: bool,
    /// Whether session transcript metadata/logs may sync.
    pub session_log_sync: bool,
}

impl Default for VaultSyncPolicy {
    fn default() -> Self {
        Self {
            key_sync: true,
            hook_sync: false,
            session_log_sync: false,
        }
    }
}

/// Top-level Vault container (`Personal`, `Org`, or `Team`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Vault {
    /// Stable vault identifier.
    pub id: String,
    /// Human-readable vault display name.
    pub name: String,
    /// Associated E2EE sync scope.
    pub scope: VaultScope,
    /// Effective RBAC role of the current user in this vault.
    pub role: VaultRole,
    /// Sync policy toggles for this vault.
    pub policy: VaultSyncPolicy,
}

/// Nested Group inside a Vault supporting inherited host defaults.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    /// Stable group identifier.
    pub id: String,
    /// Owning vault identifier.
    pub vault_id: String,
    /// Optional parent group identifier for nested hierarchies.
    pub parent_group_id: Option<String>,
    /// Display name of the group.
    pub name: String,
    /// Inherited default username for child hosts.
    pub default_username: Option<String>,
    /// Inherited Keychain identity identifier.
    pub default_keychain_item_id: Option<String>,
    /// Inherited environment tier.
    pub environment: Option<EnvironmentTier>,
    /// Inherited Production Safe Mode guard level.
    pub safe_mode: Option<SafeModeLevel>,
    /// Inherited AI privacy policy.
    pub ai_policy: Option<AiPolicy>,
    /// Inherited jump-host chain.
    pub jump_chain: Vec<JumpHop>,
    /// Inherited pre-connect hook specification.
    pub pre_connect_hook: Option<HookSpec>,
    /// Inherited post-disconnect hook specification.
    pub post_disconnect_hook: Option<HookSpec>,
    /// Free-form organizational tags.
    pub tags: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vault_scope_wire_roundtrip() {
        assert_eq!(VaultScope::Personal.to_wire_id(), "personal");
        assert_eq!(
            VaultScope::parse_wire_id("personal").unwrap(),
            VaultScope::Personal
        );
        let org = VaultScope::Org("0196f1a2-0000-7000-8000-000000000001".to_owned());
        assert_eq!(VaultScope::parse_wire_id(&org.to_wire_id()).unwrap(), org);
        let team = VaultScope::Team("0196f1a2-0000-7000-8000-000000000002".to_owned());
        assert_eq!(VaultScope::parse_wire_id(&team.to_wire_id()).unwrap(), team);
        assert!(VaultScope::parse_wire_id("unknown:123").is_err());
        assert!(VaultScope::parse_wire_id("org:").is_err());
    }

    #[test]
    fn vault_role_permissions_match_rbac_matrix() {
        assert!(!VaultRole::Readonly.can_write_records());
        assert!(!VaultRole::Readonly.can_manage_members());
        assert!(!VaultRole::Readonly.can_delete_org());

        assert!(VaultRole::Member.can_write_records());
        assert!(!VaultRole::Member.can_manage_members());
        assert!(!VaultRole::Member.can_delete_org());

        assert!(VaultRole::Admin.can_write_records());
        assert!(VaultRole::Admin.can_manage_members());
        assert!(!VaultRole::Admin.can_delete_org());

        assert!(VaultRole::Owner.can_write_records());
        assert!(VaultRole::Owner.can_manage_members());
        assert!(VaultRole::Owner.can_delete_org());
    }
}
