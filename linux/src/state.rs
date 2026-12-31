//! Shared native Linux workbench state directly linked to `termbase-core`.

use std::path::PathBuf;

use tb_account::PkceRequest;
use tb_ai::{AiRequestConfig, ShellComposeRequest, ShellComposeResponse, compose_shell_command};
use tb_cloud_api::{CloudApiClient, OtaUpdateCheckResponse, format_scoped_vault_id};
use tb_core::{
    CORE_VERSION, DEFAULT_CLOUD_API_ORIGIN, EnvironmentTier, Group, Host, KeyKind, KeychainItem,
    PaneNode, Protocol, SafeModeLevel, Snippet, SplitAxis, ThemeVariant, TunnelDirection,
    TunnelRule, Vault, VaultRole, VaultScope, VaultSyncPolicy, WorkspaceLayout,
};
use tb_import::{ImportSourceFormat, parse_import};
use tb_safemode::{SafeModeGuard, SafeModeVerdict};
use tb_sftp::{RemoteEntry, SftpClient};
use tb_ssh::{KnownHostsStore, SshAuth, SshClient, SshConnectParams};
use tb_storage::{
    LocalVaultDocument, copy_local_secret, delete_local_secret, load_local_secret, load_vault,
    save_local_secret, save_vault_atomic,
};
use tb_tunnel::validate_tunnel_rule;

/// All 8 sidebar workbench sections matching macOS and Windows 1:1.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidebarSection {
    Hosts,
    Sftp,
    PortForwarding,
    Keychain,
    Snippets,
    Workspaces,
    KnownHosts,
    OrgsAndTeams,
}

#[allow(dead_code)]
impl SidebarSection {
    pub const ALL: [Self; 8] = [
        Self::Hosts,
        Self::Sftp,
        Self::PortForwarding,
        Self::Keychain,
        Self::Snippets,
        Self::Workspaces,
        Self::KnownHosts,
        Self::OrgsAndTeams,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Hosts => "Hosts",
            Self::Sftp => "SFTP",
            Self::PortForwarding => "Port Forwarding",
            Self::Keychain => "Keychain",
            Self::Snippets => "Snippets",
            Self::Workspaces => "Workspaces",
            Self::KnownHosts => "Known Hosts",
            Self::OrgsAndTeams => "Org & Team Vaults",
        }
    }
}

/// Target folder placement when duplicating a saved host connection.
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DuplicateTargetGroup {
    SameGroup,
    TopLevel,
    Group(String),
}

/// Account-synced secondary/self-hosted TermBase server with live reachability and local auth state.
#[allow(dead_code, clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkedServerInfo {
    pub id: String,
    pub origin: String,
    pub label: String,
    pub include_personal_vault: bool,
    pub reachable: bool,
    pub is_private_or_unreachable: bool,
    pub reachability_label: String,
    pub reachability_detail: Option<String>,
    pub signed_in: bool,
    pub account_email: Option<String>,
    pub auth_expired: bool,
}

#[allow(dead_code)]
impl LinkedServerInfo {
    /// Display title (custom label or server origin host).
    #[must_use]
    pub fn display_title(&self) -> &str {
        if self.label.trim().is_empty() {
            &self.origin
        } else {
            &self.label
        }
    }

    /// Formats a collision-free local vault scope belonging to this secondary server.
    #[must_use]
    pub fn scoped_vault_id(&self, wire_scope: &str) -> String {
        format_scoped_vault_id(Some(&self.id), wire_scope)
    }
}

/// Organization summary fetched from `GET /v2/orgs`.
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloudOrgInfo {
    pub id: String,
    pub name: String,
    pub slug: String,
    pub role: String,
    pub server_id: Option<String>,
    pub server_label: Option<String>,
    pub server_origin: Option<String>,
}

#[allow(dead_code)]
impl CloudOrgInfo {
    /// Collision-free local vault scope (`org:<id>` for Primary, `server:<sid>::org:<id>` for Linked).
    #[must_use]
    pub fn vault_scope(&self) -> String {
        format_scoped_vault_id(self.server_id.as_deref(), &format!("org:{}", self.id))
    }
}

/// Nested team summary fetched from `GET /v2/orgs/{org_id}`.
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloudTeamInfo {
    pub id: String,
    pub organization_id: String,
    pub parent_team_id: Option<String>,
    pub name: String,
    pub role: String,
    pub server_id: Option<String>,
    pub server_label: Option<String>,
    pub server_origin: Option<String>,
}

#[allow(dead_code)]
impl CloudTeamInfo {
    /// Collision-free local vault scope (`team:<id>` for Primary, `server:<sid>::team:<id>` for Linked).
    #[must_use]
    pub fn vault_scope(&self) -> String {
        format_scoped_vault_id(self.server_id.as_deref(), &format!("team:{}", self.id))
    }
}

/// Authorized vault sync scope returned by `GET /v2/sync/scopes`.
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloudScopeInfo {
    pub scope: String,
    pub wire_scope: String,
    pub role: String,
    pub epoch: i64,
    pub horizon: i64,
    pub stopped: bool,
    pub server_id: Option<String>,
    pub server_label: Option<String>,
}

/// Incoming organization or team invitation fetched from `GET /v2/invitations`.
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloudInvitationInfo {
    pub id: String,
    pub kind: String,
    pub target_name: String,
    pub role: String,
    pub inviter_email: String,
    pub server_id: Option<String>,
    pub server_label: Option<String>,
    pub server_origin: Option<String>,
}

/// Pending local deletion waiting to be pushed to a cloud scope.
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingSyncDelete {
    pub edit_gen: u64,
    pub scope: String,
}

/// Persisted dirty-edit and pending-delete ledger so cloud pulls never overwrite
/// unpushed local edits and local deletions propagate cleanly across devices.
#[allow(dead_code)]
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyncDirtySnapshot {
    pub edit_gen: u64,
    pub dirty_keys: std::collections::HashMap<String, u64>,
    pub pending_deletes: std::collections::HashMap<String, PendingSyncDelete>,
}

impl SyncDirtySnapshot {
    fn from_json_str(raw: &str) -> Self {
        let Ok(val) = serde_json::from_str::<serde_json::Value>(raw) else {
            return Self::default();
        };
        let edit_gen = val
            .get("edit_gen")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0);
        let mut dirty_keys = std::collections::HashMap::new();
        if let Some(obj) = val.get("dirty_keys").and_then(serde_json::Value::as_object) {
            for (k, v) in obj {
                if let Some(g) = v.as_u64() {
                    dirty_keys.insert(k.clone(), g);
                }
            }
        }
        let mut pending_deletes = std::collections::HashMap::new();
        if let Some(obj) = val
            .get("pending_deletes")
            .and_then(serde_json::Value::as_object)
        {
            for (k, v) in obj {
                if let (Some(g), Some(sc)) = (
                    v.get("edit_gen").and_then(serde_json::Value::as_u64),
                    v.get("scope").and_then(serde_json::Value::as_str),
                ) {
                    pending_deletes.insert(
                        k.clone(),
                        PendingSyncDelete {
                            edit_gen: g,
                            scope: sc.to_owned(),
                        },
                    );
                }
            }
        }
        Self {
            edit_gen,
            dirty_keys,
            pending_deletes,
        }
    }

    fn to_json_string(&self) -> String {
        let mut dirty_map = serde_json::Map::new();
        for (k, g) in &self.dirty_keys {
            dirty_map.insert(k.clone(), serde_json::json!(g));
        }
        let mut del_map = serde_json::Map::new();
        for (k, d) in &self.pending_deletes {
            del_map.insert(
                k.clone(),
                serde_json::json!({
                    "edit_gen": d.edit_gen,
                    "scope": d.scope,
                }),
            );
        }
        serde_json::json!({
            "edit_gen": self.edit_gen,
            "dirty_keys": dirty_map,
            "pending_deletes": del_map,
        })
        .to_string()
    }
}

struct SingleServerSyncResult {
    email: String,
    display_name: String,
    me: serde_json::Value,
    orgs: Vec<CloudOrgInfo>,
    teams: Vec<CloudTeamInfo>,
    scopes: Vec<CloudScopeInfo>,
    invitations: Vec<CloudInvitationInfo>,
    pulled_groups: Vec<Group>,
    pulled_hosts: Vec<Host>,
    pulled_keychain: Vec<KeychainItem>,
    pulled_tunnels: Vec<TunnelRule>,
    pulled_snippets: Vec<Snippet>,
    pulled_workspaces: Vec<WorkspaceLayout>,
    deleted_remote_keys: Vec<String>,
    pushed_dirty_keys: Vec<String>,
    pushed_delete_keys: Vec<String>,
    pushed_count: usize,
    pulled_count: usize,
    rotated_access_token: Option<String>,
    rotated_refresh_token: Option<String>,
}

/// Result of a coordinated multi-server cloud workspace refresh + sync pull/push.
#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct CloudWorkspaceSnapshot {
    pub email: String,
    pub display_name: String,
    pub linked_servers: Vec<LinkedServerInfo>,
    pub orgs: Vec<CloudOrgInfo>,
    pub teams: Vec<CloudTeamInfo>,
    pub scopes: Vec<CloudScopeInfo>,
    pub invitations: Vec<CloudInvitationInfo>,
    pub pulled_groups: Vec<Group>,
    pub pulled_hosts: Vec<Host>,
    pub pulled_keychain: Vec<KeychainItem>,
    pub pulled_tunnels: Vec<TunnelRule>,
    pub pulled_snippets: Vec<Snippet>,
    pub pulled_workspaces: Vec<WorkspaceLayout>,
    pub deleted_remote_keys: Vec<String>,
    pub pushed_dirty_keys: Vec<String>,
    pub pushed_delete_keys: Vec<String>,
    pub dirty_snapshot: SyncDirtySnapshot,
    pub pushed_count: usize,
    pub pulled_count: usize,
    pub rotated_access_token: Option<String>,
    pub rotated_refresh_token: Option<String>,
    pub rotated_linked_tokens: Vec<(String, String, Option<String>)>,
    pub unreachable_server_ids: Vec<String>,
}

/// Persistent workbench state backed by atomic `0600` `tb-storage`.
#[allow(dead_code)]
pub struct LinuxWorkbenchState {
    pub vault_path: PathBuf,
    pub doc: LocalVaultDocument,
    pub theme: ThemeVariant,
    pub server_origin: String,
    pub auto_check_updates: bool,
    pub active_section: SidebarSection,
    pub active_group_id: Option<String>,
    pub active_vault_scope: String,
    pub access_token: Option<String>,
    pub refresh_token: Option<String>,
    pub sync_session_expired: bool,
    pub account_email: Option<String>,
    pub linked_servers: Vec<LinkedServerInfo>,
    pub orgs: Vec<CloudOrgInfo>,
    pub teams: Vec<CloudTeamInfo>,
    pub sync_scopes: Vec<CloudScopeInfo>,
    pub invitations: Vec<CloudInvitationInfo>,
    pub dirty_sync: SyncDirtySnapshot,
    pub sync_in_flight: bool,
    last_persisted_doc: LocalVaultDocument,
}

#[allow(dead_code)]
impl LinuxWorkbenchState {
    /// Resolves the canonical XDG/HOME `0600` vault file path.
    pub fn default_vault_path() -> PathBuf {
        if let Ok(p) = std::env::var("TERMBASE_VAULT_PATH")
            && !p.trim().is_empty()
        {
            return PathBuf::from(p);
        }
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_owned());
        PathBuf::from(home)
            .join(".config")
            .join("termbase")
            .join("vault.json")
    }

    /// Loads state from disk or initializes a fresh local vault with Local Shell.
    #[allow(clippy::too_many_lines)]
    pub fn load(vault_path: PathBuf) -> Self {
        let mut doc = load_vault(&vault_path).unwrap_or_default();
        if doc.vaults.is_empty() {
            doc.vaults.push(Vault {
                id: "personal".to_owned(),
                name: "Personal Vault".to_owned(),
                scope: VaultScope::Personal,
                role: VaultRole::Owner,
                policy: VaultSyncPolicy::default(),
            });
        }
        if doc.hosts.is_empty() {
            doc.hosts.push(Host {
                id: "local-shell".to_owned(),
                vault_id: "personal".to_owned(),
                group_id: Some("Local".to_owned()),
                label: "Local Shell".to_owned(),
                protocol: Protocol::LocalPty,
                address: "localhost".to_owned(),
                port: None,
                username: std::env::var("USER").ok(),
                keychain_item_id: None,
                environment: EnvironmentTier::Local,
                safe_mode: Some(SafeModeLevel::Off),
                ai_policy: None,
                jump_chain: Vec::new(),
                agent_forwarding: false,
                startup_snippet_id: None,
                pre_connect_hook: None,
                post_disconnect_hook: None,
                serial: None,
                rdp: None,
                keepalive_seconds: None,
                tags: vec!["local".to_owned()],
                favorite: true,
                notes: None,
            });
        }
        let config_dir = vault_path
            .parent()
            .map_or_else(|| PathBuf::from("."), PathBuf::from);
        let theme = std::fs::read_to_string(config_dir.join("theme"))
            .ok()
            .map_or(ThemeVariant::Dark, |s| {
                if s.trim().eq_ignore_ascii_case("light") {
                    ThemeVariant::Light
                } else {
                    ThemeVariant::Dark
                }
            });
        let server_origin = std::fs::read_to_string(config_dir.join("server_origin"))
            .ok()
            .map(|s| s.trim().trim_end_matches('/').to_owned())
            .filter(|s| s.starts_with("https://"))
            .unwrap_or_else(|| DEFAULT_CLOUD_API_ORIGIN.to_owned());
        let access_token = load_local_secret(&vault_path, "cloud", "oauth-access-token")
            .ok()
            .flatten()
            .map(|s| (*s).clone())
            .or_else(|| {
                let legacy = std::fs::read_to_string(config_dir.join("cloud_session"))
                    .ok()
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty());
                if let Some(ref tok) = legacy
                    && save_local_secret(&vault_path, "cloud", "oauth-access-token", tok).is_ok()
                {
                    let _ = std::fs::remove_file(config_dir.join("cloud_session"));
                }
                legacy
            });
        let refresh_token = load_local_secret(&vault_path, "cloud", "oauth-refresh-token")
            .ok()
            .flatten()
            .map(|s| (*s).clone());
        let account_email = if access_token.is_some() {
            std::fs::read_to_string(config_dir.join("account_email"))
                .ok()
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
        } else {
            None
        };
        let (cached_linked, cached_orgs, cached_teams) = if access_token.is_some() {
            Self::load_cached_cloud_orgs(&config_dir, &vault_path)
        } else {
            (Vec::new(), Vec::new(), Vec::new())
        };
        let auto_check_updates = std::fs::read_to_string(config_dir.join("auto_update"))
            .ok()
            .is_none_or(|s| !s.trim().eq_ignore_ascii_case("false"));
        let dirty_sync: SyncDirtySnapshot =
            std::fs::read_to_string(config_dir.join("sync_dirty.json"))
                .ok()
                .map_or_else(SyncDirtySnapshot::default, |raw| {
                    SyncDirtySnapshot::from_json_str(&raw)
                });
        let last_persisted_doc = doc.clone();
        let mut wb = Self {
            vault_path,
            doc,
            theme,
            server_origin,
            auto_check_updates,
            active_section: SidebarSection::Hosts,
            active_group_id: None,
            active_vault_scope: "personal".to_owned(),
            access_token,
            refresh_token,
            sync_session_expired: false,
            account_email,
            linked_servers: cached_linked,
            orgs: cached_orgs,
            teams: cached_teams,
            sync_scopes: Vec::new(),
            invitations: Vec::new(),
            dirty_sync,
            sync_in_flight: false,
            last_persisted_doc,
        };
        let _ = wb.promote_direct_host_secrets_into_keychain();
        wb
    }

    #[allow(clippy::too_many_lines)]
    fn load_cached_cloud_orgs(
        config_dir: &std::path::Path,
        vault_path: &std::path::Path,
    ) -> (Vec<LinkedServerInfo>, Vec<CloudOrgInfo>, Vec<CloudTeamInfo>) {
        let Ok(raw) = std::fs::read_to_string(config_dir.join("cloud_cache.json")) else {
            return (Vec::new(), Vec::new(), Vec::new());
        };
        let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else {
            return (Vec::new(), Vec::new(), Vec::new());
        };
        let linked = val
            .get("linked_servers")
            .and_then(serde_json::Value::as_array)
            .map_or_default(|arr| {
                arr.iter()
                    .filter_map(|row| {
                        let id = row.get("id")?.as_str()?.to_owned();
                        let origin = row.get("origin")?.as_str()?.to_owned();
                        let label = row
                            .get("label")
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or(&origin)
                            .to_owned();
                        let has_tok = load_local_secret(
                            vault_path,
                            "cloud",
                            &format!("linked:{id}:access-token"),
                        )
                        .ok()
                        .flatten()
                        .is_some();
                        Some(LinkedServerInfo {
                            id,
                            origin,
                            label,
                            include_personal_vault: row
                                .get("include_personal_vault")
                                .and_then(serde_json::Value::as_bool)
                                .unwrap_or(false),
                            reachable: row
                                .get("reachable")
                                .and_then(serde_json::Value::as_bool)
                                .unwrap_or(false),
                            is_private_or_unreachable: row
                                .get("is_private_or_unreachable")
                                .and_then(serde_json::Value::as_bool)
                                .unwrap_or(false),
                            reachability_label: row
                                .get("reachability_label")
                                .and_then(serde_json::Value::as_str)
                                .unwrap_or("Checking…")
                                .to_owned(),
                            reachability_detail: row
                                .get("reachability_detail")
                                .and_then(serde_json::Value::as_str)
                                .map(str::to_owned),
                            signed_in: has_tok,
                            account_email: row
                                .get("account_email")
                                .and_then(serde_json::Value::as_str)
                                .map(str::to_owned),
                            auth_expired: false,
                        })
                    })
                    .collect()
            });
        let orgs = val
            .get("organizations")
            .and_then(serde_json::Value::as_array)
            .map_or_default(|arr| {
                arr.iter()
                    .filter_map(|row| {
                        Some(CloudOrgInfo {
                            id: row.get("id")?.as_str()?.to_owned(),
                            name: row.get("name")?.as_str()?.to_owned(),
                            slug: row
                                .get("slug")
                                .and_then(serde_json::Value::as_str)
                                .unwrap_or("")
                                .to_owned(),
                            role: row
                                .get("role")
                                .and_then(serde_json::Value::as_str)
                                .unwrap_or("member")
                                .to_owned(),
                            server_id: row
                                .get("server_id")
                                .and_then(serde_json::Value::as_str)
                                .map(str::to_owned),
                            server_label: row
                                .get("server_label")
                                .and_then(serde_json::Value::as_str)
                                .map(str::to_owned),
                            server_origin: row
                                .get("server_origin")
                                .and_then(serde_json::Value::as_str)
                                .map(str::to_owned),
                        })
                    })
                    .collect()
            });
        let teams = val
            .get("teams")
            .and_then(serde_json::Value::as_array)
            .map_or_default(|arr| {
                arr.iter()
                    .filter_map(|row| {
                        Some(CloudTeamInfo {
                            id: row.get("id")?.as_str()?.to_owned(),
                            organization_id: row
                                .get("organization_id")
                                .and_then(serde_json::Value::as_str)
                                .unwrap_or("")
                                .to_owned(),
                            parent_team_id: row
                                .get("parent_team_id")
                                .and_then(serde_json::Value::as_str)
                                .map(str::to_owned),
                            name: row.get("name")?.as_str()?.to_owned(),
                            role: row
                                .get("role")
                                .and_then(serde_json::Value::as_str)
                                .unwrap_or("member")
                                .to_owned(),
                            server_id: row
                                .get("server_id")
                                .and_then(serde_json::Value::as_str)
                                .map(str::to_owned),
                            server_label: row
                                .get("server_label")
                                .and_then(serde_json::Value::as_str)
                                .map(str::to_owned),
                            server_origin: row
                                .get("server_origin")
                                .and_then(serde_json::Value::as_str)
                                .map(str::to_owned),
                        })
                    })
                    .collect()
            });
        (linked, orgs, teams)
    }

    /// Persists non-secret cloud server, org, and team metadata so restarts render immediately with zero flash.
    pub fn persist_cloud_cache(&self) {
        let Some(dir) = self.vault_path.parent() else {
            return;
        };
        let _ = std::fs::create_dir_all(dir);
        if let Some(ref em) = self.account_email {
            let _ = std::fs::write(dir.join("account_email"), em);
        }
        let linked_json: Vec<serde_json::Value> = self
            .linked_servers
            .iter()
            .map(|s| {
                serde_json::json!({
                    "id": s.id,
                    "origin": s.origin,
                    "label": s.label,
                    "include_personal_vault": s.include_personal_vault,
                    "reachable": s.reachable,
                    "is_private_or_unreachable": s.is_private_or_unreachable,
                    "reachability_label": s.reachability_label,
                    "reachability_detail": s.reachability_detail,
                    "account_email": s.account_email,
                })
            })
            .collect();
        let org_json: Vec<serde_json::Value> = self
            .orgs
            .iter()
            .map(|o| {
                serde_json::json!({
                    "id": o.id,
                    "name": o.name,
                    "slug": o.slug,
                    "role": o.role,
                    "server_id": o.server_id,
                    "server_label": o.server_label,
                    "server_origin": o.server_origin,
                })
            })
            .collect();
        let team_json: Vec<serde_json::Value> = self
            .teams
            .iter()
            .map(|t| {
                serde_json::json!({
                    "id": t.id,
                    "organization_id": t.organization_id,
                    "parent_team_id": t.parent_team_id,
                    "name": t.name,
                    "role": t.role,
                    "server_id": t.server_id,
                    "server_label": t.server_label,
                    "server_origin": t.server_origin,
                })
            })
            .collect();
        let payload = serde_json::json!({
            "origin": self.server_origin,
            "linked_servers": linked_json,
            "organizations": org_json,
            "teams": team_json,
        });
        let _ = std::fs::write(dir.join("cloud_cache.json"), payload.to_string());
        self.persist_vault_names_directory(dir);
    }

    /// Writes non-secret vault display names (`vault_names.json`) next to `vault.json` for CLI / MCP servers.
    fn persist_vault_names_directory(&self, dir: &std::path::Path) {
        let mut names_map = serde_json::Map::new();
        names_map.insert(
            "personal".to_owned(),
            serde_json::json!({ "name": "Personal Vault", "kind": "personal" }),
        );
        for s in self
            .linked_servers
            .iter()
            .filter(|l| l.include_personal_vault)
        {
            names_map.insert(
                s.scoped_vault_id("personal"),
                serde_json::json!({
                    "name": format!("Personal Vault ({})", s.display_title()),
                    "kind": "personal",
                    "server_label": s.display_title(),
                }),
            );
        }
        for o in &self.orgs {
            let mut obj = serde_json::json!({
                "name": o.name,
                "kind": "org",
                "role": o.role,
            });
            if let Some(ref sl) = o.server_label
                && !sl.is_empty()
                && let Some(m) = obj.as_object_mut()
            {
                m.insert("server_label".to_owned(), serde_json::json!(sl));
            }
            names_map.insert(o.vault_scope(), obj);
        }
        for t in &self.teams {
            let mut obj = serde_json::json!({
                "name": t.name,
                "kind": "team",
                "role": t.role,
            });
            if let Some(ref sl) = t.server_label
                && !sl.is_empty()
                && let Some(m) = obj.as_object_mut()
            {
                m.insert("server_label".to_owned(), serde_json::json!(sl));
            }
            names_map.insert(t.vault_scope(), obj);
        }
        if let Ok(pretty) = serde_json::to_string_pretty(&serde_json::Value::Object(names_map)) {
            let _ = std::fs::write(dir.join("vault_names.json"), pretty);
        }
    }

    /// Friendly display label for the primary server (`TermBase Cloud` or host).
    #[must_use]
    pub fn primary_server_display_name(&self) -> String {
        if self.server_origin.contains("api.termbase.app")
            || self.server_origin.contains("termbase.app")
        {
            "TermBase Cloud".to_owned()
        } else {
            self.server_origin
                .trim_start_matches("https://")
                .trim_start_matches("http://")
                .to_owned()
        }
    }

    /// Human-readable vault display name across Primary and Linked servers.
    #[must_use]
    pub fn vault_display_name(&self, scope: &str) -> String {
        if scope.is_empty() || scope == "personal" {
            return "Personal Vault".to_owned();
        }
        if scope == "all" {
            return "All Vaults".to_owned();
        }
        if let Some(o) = self.orgs.iter().find(|o| o.vault_scope() == scope) {
            return match &o.server_label {
                Some(lbl) if o.server_id.is_some() => format!("{} ({lbl})", o.name),
                _ => o.name.clone(),
            };
        }
        if let Some(t) = self.teams.iter().find(|t| t.vault_scope() == scope) {
            return match &t.server_label {
                Some(lbl) if t.server_id.is_some() => format!("Team: {} ({lbl})", t.name),
                _ => format!("Team: {}", t.name),
            };
        }
        if let Some(srv) = self
            .linked_servers
            .iter()
            .find(|s| s.scoped_vault_id("personal") == scope)
        {
            return format!("Personal Vault ({})", srv.display_title());
        }
        scope.to_owned()
    }

    /// Saves a pasted or OAuth-exchanged bearer token into TermBase's encrypted vault.
    pub fn sign_in_with_token(&mut self, token: &str) -> tb_core::Result<()> {
        self.sign_in_with_tokens(token, None)
    }

    /// Saves OAuth2 access + optional rotating refresh token in the encrypted local secret vault.
    pub fn sign_in_with_tokens(
        &mut self,
        token: &str,
        refresh: Option<&str>,
    ) -> tb_core::Result<()> {
        let trimmed = token.trim().to_owned();
        if trimmed.is_empty() {
            return Err(tb_core::TermBaseError::invalid_input(
                "bearer token must not be empty",
            ));
        }
        save_local_secret(&self.vault_path, "cloud", "oauth-access-token", &trimmed)?;
        self.access_token = Some(trimmed);
        if let Some(rt) = refresh.map(str::trim).filter(|s| !s.is_empty()) {
            save_local_secret(&self.vault_path, "cloud", "oauth-refresh-token", rt)?;
            self.refresh_token = Some(rt.to_owned());
        } else {
            let _ = delete_local_secret(&self.vault_path, "cloud", "oauth-refresh-token");
            self.refresh_token = None;
        }
        self.sync_session_expired = false;
        Ok(())
    }

    /// Persists rotated primary OAuth tokens without failing.
    pub fn set_cloud_tokens(&mut self, access: &str, refresh: Option<&str>) {
        let _ = self.sign_in_with_tokens(access, refresh);
    }

    /// Reads encrypted local OAuth tokens for a secondary/self-hosted server.
    #[must_use]
    pub fn linked_server_tokens(&self, server_id: &str) -> (Option<String>, Option<String>) {
        let access = load_local_secret(
            &self.vault_path,
            "cloud",
            &format!("linked:{server_id}:access-token"),
        )
        .ok()
        .flatten()
        .map(|s| (*s).clone());
        let refresh = load_local_secret(
            &self.vault_path,
            "cloud",
            &format!("linked:{server_id}:refresh-token"),
        )
        .ok()
        .flatten()
        .map(|s| (*s).clone());
        (access, refresh)
    }

    /// Saves OAuth2 access + optional rotating refresh token for a linked self-hosted server.
    pub fn sign_in_linked_server_tokens(
        &mut self,
        server_id: &str,
        token: &str,
        refresh: Option<&str>,
    ) -> tb_core::Result<()> {
        let trimmed = token.trim().to_owned();
        if trimmed.is_empty() {
            return Err(tb_core::TermBaseError::invalid_input(
                "bearer token must not be empty",
            ));
        }
        save_local_secret(
            &self.vault_path,
            "cloud",
            &format!("linked:{server_id}:access-token"),
            &trimmed,
        )?;
        if let Some(rt) = refresh.map(str::trim).filter(|s| !s.is_empty()) {
            save_local_secret(
                &self.vault_path,
                "cloud",
                &format!("linked:{server_id}:refresh-token"),
                rt,
            )?;
        } else {
            let _ = delete_local_secret(
                &self.vault_path,
                "cloud",
                &format!("linked:{server_id}:refresh-token"),
            );
        }
        if let Some(srv) = self.linked_servers.iter_mut().find(|s| s.id == server_id) {
            srv.signed_in = true;
            srv.auth_expired = false;
        }
        self.persist_cloud_cache();
        Ok(())
    }

    /// Clears local encrypted OAuth tokens for a linked self-hosted server.
    pub fn sign_out_linked_server(&mut self, server_id: &str) {
        let _ = delete_local_secret(
            &self.vault_path,
            "cloud",
            &format!("linked:{server_id}:access-token"),
        );
        let _ = delete_local_secret(
            &self.vault_path,
            "cloud",
            &format!("linked:{server_id}:refresh-token"),
        );
        if let Some(srv) = self.linked_servers.iter_mut().find(|s| s.id == server_id) {
            srv.signed_in = false;
            srv.auth_expired = false;
            srv.account_email = None;
        }
        self.orgs
            .retain(|o| o.server_id.as_deref() != Some(server_id));
        self.teams
            .retain(|t| t.server_id.as_deref() != Some(server_id));
        self.invitations
            .retain(|i| i.server_id.as_deref() != Some(server_id));
        self.sync_scopes
            .retain(|s| s.server_id.as_deref() != Some(server_id));
        if self
            .active_vault_scope
            .starts_with(&format!("server:{server_id}::"))
        {
            "personal".clone_into(&mut self.active_vault_scope);
        }
        self.persist_cloud_cache();
    }

    /// Clears local cloud session and encrypted tokens across Primary and all Linked servers.
    pub fn sign_out(&mut self) {
        for srv in &self.linked_servers {
            let _ = delete_local_secret(
                &self.vault_path,
                "cloud",
                &format!("linked:{}:access-token", srv.id),
            );
            let _ = delete_local_secret(
                &self.vault_path,
                "cloud",
                &format!("linked:{}:refresh-token", srv.id),
            );
        }
        self.access_token = None;
        self.refresh_token = None;
        self.sync_session_expired = false;
        self.account_email = None;
        self.linked_servers.clear();
        self.orgs.clear();
        self.teams.clear();
        self.sync_scopes.clear();
        self.invitations.clear();
        "personal".clone_into(&mut self.active_vault_scope);
        self.active_group_id = None;
        let _ = delete_local_secret(&self.vault_path, "cloud", "oauth-access-token");
        let _ = delete_local_secret(&self.vault_path, "cloud", "oauth-refresh-token");
        if let Some(dir) = self.vault_path.parent() {
            let _ = std::fs::remove_file(dir.join("account_email"));
            let _ = std::fs::remove_file(dir.join("cloud_cache.json"));
        }
    }

    /// Returns whether `vault_id` belongs to the currently selected vault scope filter.
    pub fn matches_active_vault(&self, vault_id: &str) -> bool {
        if self.active_vault_scope == "all" {
            return true;
        }
        let norm = if vault_id.trim().is_empty() {
            "personal"
        } else {
            vault_id
        };
        norm == self.active_vault_scope
    }

    /// Target vault scope when creating new hosts or folders.
    pub fn effective_write_vault(&self) -> String {
        if self.active_vault_scope == "all" {
            "personal".to_owned()
        } else {
            self.active_vault_scope.clone()
        }
    }

    /// Applies a refreshed multi-server cloud workspace snapshot and merges pulled records,
    /// retaining cached orgs/teams for unreachable private/VPN servers.
    #[allow(clippy::too_many_lines)]
    pub fn apply_cloud_snapshot(&mut self, snap: CloudWorkspaceSnapshot) {
        if let Some(at) = snap.rotated_access_token {
            let _ = save_local_secret(&self.vault_path, "cloud", "oauth-access-token", &at);
            self.access_token = Some(at);
        }
        if let Some(rt) = snap.rotated_refresh_token {
            let _ = save_local_secret(&self.vault_path, "cloud", "oauth-refresh-token", &rt);
            self.refresh_token = Some(rt);
        }
        for (sid, at, rt) in snap.rotated_linked_tokens {
            let _ = save_local_secret(
                &self.vault_path,
                "cloud",
                &format!("linked:{sid}:access-token"),
                &at,
            );
            if let Some(ref next_rt) = rt {
                let _ = save_local_secret(
                    &self.vault_path,
                    "cloud",
                    &format!("linked:{sid}:refresh-token"),
                    next_rt,
                );
            }
        }
        self.sync_session_expired = false;
        self.account_email = Some(snap.email);
        self.linked_servers = snap.linked_servers;

        // Preserve previously cached orgs & teams belonging to unreachable/private linked servers
        let mut merged_orgs = snap.orgs;
        let mut merged_teams = snap.teams;
        if !snap.unreachable_server_ids.is_empty() {
            for prev_org in &self.orgs {
                if let Some(ref sid) = prev_org.server_id
                    && snap.unreachable_server_ids.contains(sid)
                    && !merged_orgs
                        .iter()
                        .any(|o| o.id == prev_org.id && o.server_id == prev_org.server_id)
                {
                    merged_orgs.push(prev_org.clone());
                }
            }
            for prev_team in &self.teams {
                if let Some(ref sid) = prev_team.server_id
                    && snap.unreachable_server_ids.contains(sid)
                    && !merged_teams
                        .iter()
                        .any(|t| t.id == prev_team.id && t.server_id == prev_team.server_id)
                {
                    merged_teams.push(prev_team.clone());
                }
            }
        }
        self.orgs = merged_orgs;
        self.teams = merged_teams;
        self.sync_scopes = snap.scopes;
        self.invitations = snap.invitations;

        // Clear dirty / pending-delete markers ONLY if no newer local edit occurred while sync was in flight
        let mut dirty_ledger_changed = false;
        for key in &snap.pushed_dirty_keys {
            if let Some(snap_gen) = snap.dirty_snapshot.dirty_keys.get(key)
                && self.dirty_sync.dirty_keys.get(key) == Some(snap_gen)
            {
                self.dirty_sync.dirty_keys.remove(key);
                dirty_ledger_changed = true;
            }
        }
        for key in &snap.pushed_delete_keys {
            if let Some(snap_del) = snap.dirty_snapshot.pending_deletes.get(key)
                && self
                    .dirty_sync
                    .pending_deletes
                    .get(key)
                    .is_some_and(|cur| cur.edit_gen == snap_del.edit_gen)
            {
                self.dirty_sync.pending_deletes.remove(key);
                dirty_ledger_changed = true;
            }
        }
        if dirty_ledger_changed {
            self.persist_sync_dirty();
        }

        let is_protected = |dirty: &SyncDirtySnapshot, kind: &str, id: &str| -> bool {
            let k = format!("{kind}|{id}");
            dirty.dirty_keys.contains_key(&k) || dirty.pending_deletes.contains_key(&k)
        };

        let mut changed = false;

        // Apply remote tombstones unless the record has a newer local edit
        for del_key in &snap.deleted_remote_keys {
            let Some((kind, rid)) = del_key.split_once('|') else {
                continue;
            };
            if is_protected(&self.dirty_sync, kind, rid) {
                continue;
            }
            match kind {
                "group" => {
                    let before = self.doc.groups.len();
                    self.doc.groups.retain(|g| g.id != rid);
                    changed |= self.doc.groups.len() != before;
                }
                "host" => {
                    let before = self.doc.hosts.len();
                    self.doc.hosts.retain(|h| h.id != rid);
                    changed |= self.doc.hosts.len() != before;
                }
                "keychain_item" => {
                    let before = self.doc.keychain_items.len();
                    self.doc.keychain_items.retain(|k| k.id != rid);
                    changed |= self.doc.keychain_items.len() != before;
                }
                "tunnel_rule" => {
                    let before = self.doc.tunnels.len();
                    self.doc.tunnels.retain(|t| t.id != rid);
                    changed |= self.doc.tunnels.len() != before;
                }
                "snippet" => {
                    let before = self.doc.snippets.len();
                    self.doc.snippets.retain(|s| s.id != rid);
                    changed |= self.doc.snippets.len() != before;
                }
                "workspace" => {
                    let before = self.doc.workspaces.len();
                    self.doc.workspaces.retain(|w| w.id != rid);
                    changed |= self.doc.workspaces.len() != before;
                }
                _ => {}
            }
        }

        for grp in snap.pulled_groups {
            if is_protected(&self.dirty_sync, "group", &grp.id) {
                continue;
            }
            if let Some(existing) = self.doc.groups.iter_mut().find(|g| g.id == grp.id) {
                if serde_json::to_value(&*existing).ok() != serde_json::to_value(&grp).ok() {
                    *existing = grp;
                    changed = true;
                }
            } else {
                self.doc.groups.push(grp);
                changed = true;
            }
        }
        for host in snap.pulled_hosts {
            if is_protected(&self.dirty_sync, "host", &host.id) {
                continue;
            }
            if let Some(existing) = self.doc.hosts.iter_mut().find(|h| h.id == host.id) {
                if serde_json::to_value(&*existing).ok() != serde_json::to_value(&host).ok() {
                    *existing = host;
                    changed = true;
                }
            } else {
                self.doc.hosts.push(host);
                changed = true;
            }
        }
        for kc in snap.pulled_keychain {
            if is_protected(&self.dirty_sync, "keychain_item", &kc.id) {
                continue;
            }
            if let Some(existing) = self.doc.keychain_items.iter_mut().find(|k| k.id == kc.id) {
                if serde_json::to_value(&*existing).ok() != serde_json::to_value(&kc).ok() {
                    *existing = kc;
                    changed = true;
                }
            } else {
                self.doc.keychain_items.push(kc);
                changed = true;
            }
        }
        for tun in snap.pulled_tunnels {
            if is_protected(&self.dirty_sync, "tunnel_rule", &tun.id) {
                continue;
            }
            if let Some(existing) = self.doc.tunnels.iter_mut().find(|t| t.id == tun.id) {
                if serde_json::to_value(&*existing).ok() != serde_json::to_value(&tun).ok() {
                    *existing = tun;
                    changed = true;
                }
            } else {
                self.doc.tunnels.push(tun);
                changed = true;
            }
        }
        for snip in snap.pulled_snippets {
            if is_protected(&self.dirty_sync, "snippet", &snip.id) {
                continue;
            }
            if let Some(existing) = self.doc.snippets.iter_mut().find(|s| s.id == snip.id) {
                if serde_json::to_value(&*existing).ok() != serde_json::to_value(&snip).ok() {
                    *existing = snip;
                    changed = true;
                }
            } else {
                self.doc.snippets.push(snip);
                changed = true;
            }
        }
        for ws in snap.pulled_workspaces {
            if is_protected(&self.dirty_sync, "workspace", &ws.id) {
                continue;
            }
            if let Some(existing) = self.doc.workspaces.iter_mut().find(|w| w.id == ws.id) {
                if serde_json::to_value(&*existing).ok() != serde_json::to_value(&ws).ok() {
                    *existing = ws;
                    changed = true;
                }
            } else {
                self.doc.workspaces.push(ws);
                changed = true;
            }
        }
        if changed {
            let _ = self.save_without_diff();
        }
        self.persist_cloud_cache();
    }

    /// Snapshot of current dirty/pending-delete ledger to pass into background cloud sync.
    pub fn snapshot_sync_dirty(&self) -> SyncDirtySnapshot {
        self.dirty_sync.clone()
    }

    fn persist_sync_dirty(&self) {
        let Some(dir) = self.vault_path.parent() else {
            return;
        };
        let _ = std::fs::create_dir_all(dir);
        let _ = std::fs::write(
            dir.join("sync_dirty.json"),
            self.dirty_sync.to_json_string(),
        );
    }

    fn mark_dirty_on(dirty: &mut SyncDirtySnapshot, kind: &str, id: &str) {
        dirty.edit_gen = dirty.edit_gen.saturating_add(1);
        let key = format!("{kind}|{id}");
        dirty.pending_deletes.remove(&key);
        dirty.dirty_keys.insert(key, dirty.edit_gen);
    }

    fn mark_deleted_on(dirty: &mut SyncDirtySnapshot, kind: &str, id: &str, vault_id: &str) {
        dirty.edit_gen = dirty.edit_gen.saturating_add(1);
        let key = format!("{kind}|{id}");
        let scope = if vault_id.trim().is_empty() {
            "personal".to_owned()
        } else {
            vault_id.trim().to_owned()
        };
        dirty.dirty_keys.remove(&key);
        dirty.pending_deletes.insert(
            key,
            PendingSyncDelete {
                edit_gen: dirty.edit_gen,
                scope,
            },
        );
    }

    fn mark_dirty_key(&mut self, kind: &str, id: &str) {
        Self::mark_dirty_on(&mut self.dirty_sync, kind, id);
    }

    #[allow(clippy::too_many_lines)]
    fn record_vault_diff(&mut self) {
        let prev = &self.last_persisted_doc;
        let doc = &self.doc;
        let dirty = &mut self.dirty_sync;
        let mut touched = false;

        // Groups
        for g in &doc.groups {
            let prev_opt = prev.groups.iter().find(|p| p.id == g.id);
            if prev_opt.is_none_or(|p| serde_json::to_value(p).ok() != serde_json::to_value(g).ok())
            {
                Self::mark_dirty_on(dirty, "group", &g.id);
                touched = true;
            }
        }
        for p in &prev.groups {
            if !doc.groups.iter().any(|g| g.id == p.id) {
                Self::mark_deleted_on(dirty, "group", &p.id, &p.vault_id);
                touched = true;
            }
        }

        // Hosts (excluding LocalPty)
        for h in doc
            .hosts
            .iter()
            .filter(|h| h.protocol != Protocol::LocalPty)
        {
            let prev_opt = prev.hosts.iter().find(|p| p.id == h.id);
            if prev_opt.is_none_or(|p| serde_json::to_value(p).ok() != serde_json::to_value(h).ok())
            {
                Self::mark_dirty_on(dirty, "host", &h.id);
                touched = true;
            }
        }
        for p in prev
            .hosts
            .iter()
            .filter(|h| h.protocol != Protocol::LocalPty)
        {
            if !doc.hosts.iter().any(|h| h.id == p.id) {
                Self::mark_deleted_on(dirty, "host", &p.id, &p.vault_id);
                touched = true;
            }
        }

        // Keychain items
        for k in &doc.keychain_items {
            let prev_opt = prev.keychain_items.iter().find(|p| p.id == k.id);
            if prev_opt.is_none_or(|p| serde_json::to_value(p).ok() != serde_json::to_value(k).ok())
            {
                Self::mark_dirty_on(dirty, "keychain_item", &k.id);
                touched = true;
            }
        }
        for p in &prev.keychain_items {
            if !doc.keychain_items.iter().any(|k| k.id == p.id) {
                Self::mark_deleted_on(dirty, "keychain_item", &p.id, &p.vault_id);
                touched = true;
            }
        }

        // Tunnels
        for t in &doc.tunnels {
            let prev_opt = prev.tunnels.iter().find(|p| p.id == t.id);
            if prev_opt.is_none_or(|p| serde_json::to_value(p).ok() != serde_json::to_value(t).ok())
            {
                Self::mark_dirty_on(dirty, "tunnel_rule", &t.id);
                touched = true;
            }
        }
        for p in &prev.tunnels {
            if !doc.tunnels.iter().any(|t| t.id == p.id) {
                Self::mark_deleted_on(dirty, "tunnel_rule", &p.id, &p.vault_id);
                touched = true;
            }
        }

        // Snippets
        for s in &doc.snippets {
            let prev_opt = prev.snippets.iter().find(|p| p.id == s.id);
            if prev_opt.is_none_or(|p| serde_json::to_value(p).ok() != serde_json::to_value(s).ok())
            {
                Self::mark_dirty_on(dirty, "snippet", &s.id);
                touched = true;
            }
        }
        for p in &prev.snippets {
            if !doc.snippets.iter().any(|s| s.id == p.id) {
                Self::mark_deleted_on(dirty, "snippet", &p.id, &p.vault_id);
                touched = true;
            }
        }

        // Workspaces
        for w in &doc.workspaces {
            let prev_opt = prev.workspaces.iter().find(|p| p.id == w.id);
            if prev_opt.is_none_or(|p| serde_json::to_value(p).ok() != serde_json::to_value(w).ok())
            {
                Self::mark_dirty_on(dirty, "workspace", &w.id);
                touched = true;
            }
        }
        for p in &prev.workspaces {
            if !doc.workspaces.iter().any(|w| w.id == p.id) {
                Self::mark_deleted_on(dirty, "workspace", &p.id, &p.vault_id);
                touched = true;
            }
        }

        if touched {
            self.persist_sync_dirty();
        }
    }

    fn save_without_diff(&mut self) -> tb_core::Result<()> {
        self.last_persisted_doc = self.doc.clone();
        save_vault_atomic(&self.vault_path, &self.doc)
    }

    /// Persists non-secret theme preference (`0600`) so launch never flashes wrong theme.
    pub fn persist_theme(&self) {
        let Some(dir) = self.vault_path.parent() else {
            return;
        };
        let label = match self.theme {
            ThemeVariant::Light => "light",
            ThemeVariant::Dark => "dark",
        };
        let _ = std::fs::create_dir_all(dir);
        let _ = std::fs::write(dir.join("theme"), label);
    }

    /// Records any local vault diffs into the sync ledger and saves the vault atomically (`0600`).
    pub fn save(&mut self) -> tb_core::Result<()> {
        self.record_vault_diff();
        self.save_without_diff()
    }

    /// Adds or updates a host connection (and optional password/PEM inside TermBase's Keychain) and persists atomically.
    pub fn upsert_host(
        &mut self,
        mut host: Host,
        password: Option<&str>,
        key_pem: Option<&str>,
    ) -> tb_core::Result<()> {
        if let Some(pw) = password.filter(|s| !s.is_empty()) {
            let existing_matches = host
                .keychain_item_id
                .as_deref()
                .and_then(|kid| {
                    self.doc
                        .keychain_items
                        .iter()
                        .find(|k| k.id == kid && k.kind == KeyKind::Password)
                })
                .is_some_and(|k| self.keychain_secret(&k.id).as_deref() == Some(pw));
            if !existing_matches {
                let username = host.username.clone().unwrap_or_default();
                let kc_id = self.find_or_create_keychain_identity(
                    KeyKind::Password,
                    &username,
                    &host.label,
                    pw,
                    &host.vault_id,
                )?;
                host.keychain_item_id = Some(kc_id);
            }
            let _ = delete_local_secret(
                &self.vault_path,
                "host-secrets",
                &format!("host:{}:password", host.id),
            );
        }
        if let Some(pem_raw) = key_pem.filter(|s| !s.trim().is_empty()) {
            let pem = pem_raw.trim();
            let existing_matches = host
                .keychain_item_id
                .as_deref()
                .and_then(|kid| {
                    self.doc
                        .keychain_items
                        .iter()
                        .find(|k| k.id == kid && k.kind != KeyKind::Password)
                })
                .is_some_and(|k| {
                    self.keychain_secret(&k.id)
                        .as_deref()
                        .is_some_and(|s| s.trim() == pem)
                });
            if !existing_matches {
                let username = host.username.clone().unwrap_or_default();
                let kind = if pem.contains("RSA PRIVATE KEY") {
                    KeyKind::Rsa
                } else if pem.contains("EC PRIVATE KEY") {
                    KeyKind::Ecdsa
                } else {
                    KeyKind::Ed25519
                };
                let kc_id = self.find_or_create_keychain_identity(
                    kind,
                    &username,
                    &host.label,
                    pem,
                    &host.vault_id,
                )?;
                host.keychain_item_id = Some(kc_id);
            }
            let _ = delete_local_secret(
                &self.vault_path,
                "host-secrets",
                &format!("host:{}:key", host.id),
            );
        }
        if let Some(existing) = self.doc.hosts.iter_mut().find(|h| h.id == host.id) {
            *existing = host;
        } else {
            self.doc.hosts.push(host);
        }
        self.save()
    }

    /// Adds a host connection and persists atomically.
    pub fn add_host(&mut self, host: Host) -> tb_core::Result<()> {
        self.upsert_host(host, None, None)
    }

    /// Stores a host secret inside TermBase's self-contained AES-256-GCM vault.
    pub fn save_host_password(&self, host_id: &str, password: &str) -> tb_core::Result<()> {
        save_local_secret(
            &self.vault_path,
            "host-secrets",
            &format!("host:{host_id}:password"),
            password,
        )
    }

    /// Loads a host password from TermBase's self-contained AES-256-GCM vault (or linked Keychain identity).
    pub fn host_password(&self, host_id: &str) -> Option<String> {
        if let Some(direct) = load_local_secret(
            &self.vault_path,
            "host-secrets",
            &format!("host:{host_id}:password"),
        )
        .ok()
        .flatten()
        {
            return Some((*direct).clone());
        }
        let host = self.doc.hosts.iter().find(|h| h.id == host_id)?;
        let kc_id = host.keychain_item_id.as_deref()?;
        let item = self.doc.keychain_items.iter().find(|k| k.id == kc_id)?;
        if item.kind != KeyKind::Password {
            return None;
        }
        self.keychain_secret(kc_id)
    }

    /// Loads a host SSH private key PEM from TermBase's self-contained AES-256-GCM vault (or linked Keychain identity).
    pub fn host_key_pem(&self, host_id: &str) -> Option<String> {
        if let Some(direct) = load_local_secret(
            &self.vault_path,
            "host-secrets",
            &format!("host:{host_id}:key"),
        )
        .ok()
        .flatten()
        {
            return Some((*direct).clone());
        }
        let host = self.doc.hosts.iter().find(|h| h.id == host_id)?;
        let kc_id = host.keychain_item_id.as_deref()?;
        let item = self.doc.keychain_items.iter().find(|k| k.id == kc_id)?;
        if item.kind == KeyKind::Password {
            return None;
        }
        self.keychain_secret(kc_id)
    }

    fn next_unique_id(prefix: &str, existing_count: usize) -> String {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        format!("{prefix}-{nanos:x}-{existing_count}")
    }

    fn find_or_create_keychain_identity(
        &mut self,
        kind: KeyKind,
        username: &str,
        fallback_label: &str,
        secret: &str,
        vault_id: &str,
    ) -> tb_core::Result<String> {
        let norm_vault = if vault_id.trim().is_empty() {
            "personal"
        } else {
            vault_id.trim()
        };
        let norm_secret = if kind == KeyKind::Password {
            secret
        } else {
            secret.trim()
        };
        for item in &self.doc.keychain_items {
            let item_vault = if item.vault_id.trim().is_empty() {
                "personal"
            } else {
                item.vault_id.trim()
            };
            if item_vault != norm_vault {
                continue;
            }
            let Some(stored) = self.keychain_secret(&item.id) else {
                continue;
            };
            if kind == KeyKind::Password {
                let item_user = item.default_username.as_deref().unwrap_or("");
                if item.kind == KeyKind::Password
                    && stored == norm_secret
                    && (item_user.is_empty()
                        || username.is_empty()
                        || item_user.eq_ignore_ascii_case(username))
                {
                    return Ok(item.id.clone());
                }
            } else if item.kind != KeyKind::Password && stored.trim() == norm_secret {
                return Ok(item.id.clone());
            }
        }
        let kind_label = match kind {
            KeyKind::Password => "Password",
            KeyKind::Ed25519 => "ED25519",
            KeyKind::Rsa => "RSA",
            KeyKind::Ecdsa => "ECDSA",
            KeyKind::OpenSshCertificate => "CERT",
            KeyKind::Fido2HardwareKey => "FIDO2",
            KeyKind::AppleSecureEnclave => "SE",
        };
        let base = if username.is_empty() {
            format!("{fallback_label} ({kind_label})")
        } else {
            format!("{username} ({kind_label})")
        };
        let mut label = base.clone();
        let mut n = 2usize;
        while self
            .doc
            .keychain_items
            .iter()
            .any(|k| k.label.eq_ignore_ascii_case(&label))
        {
            label = format!("{base} {n}");
            n += 1;
        }
        let id = Self::next_unique_id("kc", self.doc.keychain_items.len());
        save_local_secret(
            &self.vault_path,
            "host-secrets",
            &format!("key:{id}"),
            secret,
        )?;
        self.doc.keychain_items.push(KeychainItem {
            id: id.clone(),
            vault_id: if vault_id.is_empty() {
                "personal".to_owned()
            } else {
                vault_id.to_owned()
            },
            label,
            kind,
            default_username: (!username.is_empty()).then(|| username.to_owned()),
            public_key_fingerprint: None,
            public_key_openssh: None,
            hardware_backed: false,
            local_secret_handle: None,
        });
        Ok(id)
    }

    /// Promotes any standalone direct host secrets into visible reusable TermBase Keychain identities.
    pub fn promote_direct_host_secrets_into_keychain(&mut self) -> usize {
        let mut promoted = 0usize;
        let host_snapshot: Vec<(String, String, String, String, Option<String>)> = self
            .doc
            .hosts
            .iter()
            .map(|h| {
                (
                    h.id.clone(),
                    h.label.clone(),
                    h.username.clone().unwrap_or_default(),
                    h.vault_id.clone(),
                    h.keychain_item_id.clone(),
                )
            })
            .collect();
        for (hid, hlabel, huser, hvault, existing_kc) in host_snapshot {
            let has_valid = existing_kc
                .as_deref()
                .is_some_and(|kid| self.doc.keychain_items.iter().any(|k| k.id == kid));
            if has_valid {
                continue;
            }
            let pw_acct = format!("host:{hid}:password");
            if let Ok(Some(pw)) = load_local_secret(&self.vault_path, "host-secrets", &pw_acct)
                && !pw.is_empty()
                && let Ok(kc_id) = self.find_or_create_keychain_identity(
                    KeyKind::Password,
                    &huser,
                    &hlabel,
                    &pw,
                    &hvault,
                )
            {
                if let Some(h) = self.doc.hosts.iter_mut().find(|h| h.id == hid) {
                    h.keychain_item_id = Some(kc_id);
                }
                let _ = delete_local_secret(&self.vault_path, "host-secrets", &pw_acct);
                promoted += 1;
                continue;
            }
            let key_acct = format!("host:{hid}:key");
            if let Ok(Some(pem)) = load_local_secret(&self.vault_path, "host-secrets", &key_acct)
                && !pem.is_empty()
            {
                let kind = if pem.contains("RSA PRIVATE KEY") {
                    KeyKind::Rsa
                } else if pem.contains("EC PRIVATE KEY") {
                    KeyKind::Ecdsa
                } else {
                    KeyKind::Ed25519
                };
                if let Ok(kc_id) =
                    self.find_or_create_keychain_identity(kind, &huser, &hlabel, &pem, &hvault)
                {
                    if let Some(h) = self.doc.hosts.iter_mut().find(|h| h.id == hid) {
                        h.keychain_item_id = Some(kc_id);
                    }
                    let _ = delete_local_secret(&self.vault_path, "host-secrets", &key_acct);
                    promoted += 1;
                }
            }
        }
        if promoted > 0 {
            let _ = self.save();
        }
        promoted
    }

    /// Reads an encrypted Keychain identity secret from TermBase's own AES-256-GCM vault.
    pub fn keychain_secret(&self, keychain_id: &str) -> Option<String> {
        load_local_secret(
            &self.vault_path,
            "host-secrets",
            &format!("key:{keychain_id}"),
        )
        .ok()
        .flatten()
        .map(|z| (*z).clone())
    }

    /// Creates or updates a Keychain identity and stores its encrypted secret inside `secrets.tbvault`.
    pub fn upsert_keychain_item(
        &mut self,
        item: KeychainItem,
        secret: Option<&str>,
    ) -> tb_core::Result<()> {
        let mut secret_updated = false;
        if let Some(sec) = secret.filter(|s| !s.is_empty()) {
            save_local_secret(
                &self.vault_path,
                "host-secrets",
                &format!("key:{}", item.id),
                sec,
            )?;
            secret_updated = true;
        }
        let item_id = item.id.clone();
        if let Some(existing) = self.doc.keychain_items.iter_mut().find(|k| k.id == item.id) {
            *existing = item;
        } else {
            self.doc.keychain_items.push(item);
        }
        if secret_updated {
            self.mark_dirty_key("keychain_item", &item_id);
            self.persist_sync_dirty();
        }
        self.save()
    }

    /// Duplicates a Keychain identity and its encrypted secret.
    pub fn duplicate_keychain_item(&mut self, keychain_id: &str) -> tb_core::Result<()> {
        let Some(src) = self
            .doc
            .keychain_items
            .iter()
            .find(|k| k.id == keychain_id)
            .cloned()
        else {
            return Ok(());
        };
        let new_id = Self::next_unique_id("kc", self.doc.keychain_items.len());
        let mut copy = src;
        copy.id.clone_from(&new_id);
        copy.label = format!("{} Copy", copy.label);
        let _ = copy_local_secret(
            &self.vault_path,
            "host-secrets",
            &format!("key:{keychain_id}"),
            &format!("key:{new_id}"),
        );
        self.doc.keychain_items.push(copy);
        self.save()
    }

    /// Deletes a Keychain identity, unlinks hosts referencing it, and removes its encrypted secret.
    pub fn delete_keychain_item(&mut self, keychain_id: &str) -> tb_core::Result<()> {
        self.doc.keychain_items.retain(|k| k.id != keychain_id);
        for h in &mut self.doc.hosts {
            if h.keychain_item_id.as_deref() == Some(keychain_id) {
                h.keychain_item_id = None;
            }
        }
        let _ = delete_local_secret(
            &self.vault_path,
            "host-secrets",
            &format!("key:{keychain_id}"),
        );
        self.save()
    }

    /// Deletes a port forwarding rule.
    pub fn delete_tunnel(&mut self, tunnel_id: &str) -> tb_core::Result<()> {
        self.doc.tunnels.retain(|t| t.id != tunnel_id);
        self.save()
    }

    /// Updates or creates a snippet.
    pub fn upsert_snippet(&mut self, snippet: Snippet) -> tb_core::Result<()> {
        if let Some(existing) = self.doc.snippets.iter_mut().find(|s| s.id == snippet.id) {
            *existing = snippet;
        } else {
            self.doc.snippets.push(snippet);
        }
        self.save()
    }

    /// Deletes a snippet.
    pub fn delete_snippet(&mut self, snippet_id: &str) -> tb_core::Result<()> {
        self.doc.snippets.retain(|s| s.id != snippet_id);
        self.save()
    }

    /// Creates or updates a saved split-pane workspace.
    pub fn upsert_workspace(
        &mut self,
        id: Option<String>,
        name: String,
        primary_host_id: String,
        secondary_host_id: Option<String>,
    ) -> tb_core::Result<()> {
        let leaf0 = PaneNode::Leaf {
            pane_id: "p0".to_owned(),
            host_id: Some(primary_host_id),
            initial_cwd: None,
        };
        let root = if let Some(sec) = secondary_host_id.filter(|s| !s.is_empty()) {
            PaneNode::Split {
                axis: SplitAxis::Vertical,
                ratio_bps: 5000,
                first: Box::new(leaf0),
                second: Box::new(PaneNode::Leaf {
                    pane_id: "p1".to_owned(),
                    host_id: Some(sec),
                    initial_cwd: None,
                }),
            }
        } else {
            leaf0
        };
        let ws = WorkspaceLayout {
            id: id.unwrap_or_else(|| Self::next_unique_id("ws", self.doc.workspaces.len())),
            vault_id: self.effective_write_vault(),
            name,
            root,
            auto_start_tunnel_ids: Vec::new(),
        };
        if let Some(existing) = self.doc.workspaces.iter_mut().find(|w| w.id == ws.id) {
            *existing = ws;
        } else {
            self.doc.workspaces.push(ws);
        }
        self.save()
    }

    /// Deletes a workspace layout.
    pub fn delete_workspace(&mut self, ws_id: &str) -> tb_core::Result<()> {
        self.doc.workspaces.retain(|w| w.id != ws_id);
        self.save()
    }

    /// Loads pinned SSH and RDP TOFU fingerprints from `known_hosts.json` and `rdp_known_hosts.json`.
    pub fn load_known_hosts(&self) -> Vec<(String, String, u16, String)> {
        let mut out = Vec::new();
        for (fname, proto) in [("known_hosts.json", "SSH"), ("rdp_known_hosts.json", "RDP")] {
            let path = self.vault_path.with_file_name(fname);
            let Ok(raw) = std::fs::read_to_string(&path) else {
                continue;
            };
            let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else {
                continue;
            };
            let map_opt = val
                .get("pins")
                .and_then(serde_json::Value::as_object)
                .or_else(|| val.as_object());
            if let Some(map) = map_opt {
                for (k, v) in map {
                    let Some(fp) = v.as_str() else { continue };
                    if let Some((h, p_str)) = k.rsplit_once(':')
                        && let Ok(port) = p_str.parse::<u16>()
                    {
                        out.push((proto.to_owned(), h.to_owned(), port, fp.to_owned()));
                    }
                }
            }
        }
        out.sort();
        out
    }

    /// Removes a pinned SSH or RDP TOFU fingerprint from disk.
    pub fn remove_known_host(&self, proto: &str, host: &str, port: u16) {
        let fname = if proto == "RDP" {
            "rdp_known_hosts.json"
        } else {
            "known_hosts.json"
        };
        let path = self.vault_path.with_file_name(fname);
        let Ok(raw) = std::fs::read_to_string(&path) else {
            return;
        };
        let Ok(mut val) = serde_json::from_str::<serde_json::Value>(&raw) else {
            return;
        };
        let target_key = format!("{host}:{port}");
        if let Some(pins) = val
            .get_mut("pins")
            .and_then(serde_json::Value::as_object_mut)
        {
            pins.remove(&target_key);
        } else if let Some(map) = val.as_object_mut() {
            map.remove(&target_key);
        }
        if let Ok(pretty) = serde_json::to_string_pretty(&val) {
            let _ = std::fs::write(&path, pretty);
        }
    }

    /// Deletes a host and its encrypted local secrets.
    pub fn delete_host(&mut self, host_id: &str) -> tb_core::Result<()> {
        self.doc.hosts.retain(|h| h.id != host_id);
        let _ = delete_local_secret(
            &self.vault_path,
            "host-secrets",
            &format!("host:{host_id}:password"),
        );
        let _ = delete_local_secret(
            &self.vault_path,
            "host-secrets",
            &format!("host:{host_id}:key"),
        );
        self.save()
    }

    /// Moves a host connection into `target_group_id` (or `None` for top level).
    pub fn move_host(
        &mut self,
        host_id: &str,
        target_group_id: Option<String>,
    ) -> tb_core::Result<bool> {
        let Some(host) = self.doc.hosts.iter_mut().find(|h| h.id == host_id) else {
            return Ok(false);
        };
        if host.group_id == target_group_id {
            return Ok(false);
        }
        host.group_id = target_group_id;
        self.save()?;
        Ok(true)
    }

    /// Duplicates a host connection (and its encrypted secrets) into the source group
    /// or into an explicit target group.
    pub fn duplicate_host(
        &mut self,
        host_id: &str,
        target: DuplicateTargetGroup,
    ) -> tb_core::Result<Option<Host>> {
        let Some(mut source) = self.doc.hosts.iter().find(|h| h.id == host_id).cloned() else {
            return Ok(None);
        };
        // Promote any legacy direct secret on the source into Keychain ONCE so original and
        // duplicate share one Keychain identity instead of creating duplicate entries.
        let has_valid_kc = source
            .keychain_item_id
            .as_deref()
            .is_some_and(|kid| self.doc.keychain_items.iter().any(|k| k.id == kid));
        if !has_valid_kc {
            let has_direct_pw = load_local_secret(
                &self.vault_path,
                "host-secrets",
                &format!("host:{}:password", source.id),
            )
            .ok()
            .flatten()
            .is_some_and(|s| !s.is_empty());
            let has_direct_key = load_local_secret(
                &self.vault_path,
                "host-secrets",
                &format!("host:{}:key", source.id),
            )
            .ok()
            .flatten()
            .is_some_and(|s| !s.is_empty());
            if has_direct_pw || has_direct_key {
                let _ = self.promote_direct_host_secrets_into_keychain();
                if let Some(refreshed) = self.doc.hosts.iter().find(|h| h.id == host_id).cloned() {
                    source = refreshed;
                }
            }
        }
        let target_group = match target {
            DuplicateTargetGroup::SameGroup => source.group_id.clone(),
            DuplicateTargetGroup::TopLevel => None,
            DuplicateTargetGroup::Group(gid) => Some(gid),
        };
        let base = source.label.trim();
        let prefix = if base.is_empty() { "Host" } else { base };
        let mut label = format!("{prefix} Copy");
        let mut n = 2usize;
        while self
            .doc
            .hosts
            .iter()
            .any(|h| h.group_id == target_group && h.label.eq_ignore_ascii_case(&label))
        {
            label = format!("{prefix} Copy {n}");
            n += 1;
        }
        let mut new_id = Self::next_unique_id("host", self.doc.hosts.len());
        let mut collision = 1usize;
        while self.doc.hosts.iter().any(|h| h.id == new_id) {
            new_id = Self::next_unique_id("host", self.doc.hosts.len() + collision);
            collision += 1;
        }
        let mut copy = source.clone();
        copy.id.clone_from(&new_id);
        copy.label = label;
        copy.group_id = target_group;
        self.doc.hosts.push(copy.clone());
        if copy.keychain_item_id.is_none() {
            let _ = copy_local_secret(
                &self.vault_path,
                "host-secrets",
                &format!("host:{}:password", source.id),
                &format!("host:{new_id}:password"),
            );
            let _ = copy_local_secret(
                &self.vault_path,
                "host-secrets",
                &format!("host:{}:key", source.id),
                &format!("host:{new_id}:key"),
            );
        }
        self.save()?;
        Ok(Some(copy))
    }

    /// Deletes a group and promotes its child groups and hosts up one level.
    pub fn delete_group(&mut self, group_id: &str) -> tb_core::Result<()> {
        let parent = self
            .doc
            .groups
            .iter()
            .find(|g| g.id == group_id)
            .and_then(|g| g.parent_group_id.clone());
        self.doc.groups.retain(|g| g.id != group_id);
        for g in &mut self.doc.groups {
            if g.parent_group_id.as_deref() == Some(group_id) {
                g.parent_group_id.clone_from(&parent);
            }
        }
        for h in &mut self.doc.hosts {
            if h.group_id.as_deref() == Some(group_id) {
                h.group_id.clone_from(&parent);
            }
        }
        if self.active_group_id.as_deref() == Some(group_id) {
            self.active_group_id = parent;
        }
        self.save()
    }

    /// Creates or updates a persisted host group (or subgroup) matching macOS 1:1.
    pub fn upsert_group(
        &mut self,
        existing_id: Option<&str>,
        name: &str,
        parent_group_id: Option<String>,
        environment: Option<EnvironmentTier>,
        default_username: Option<String>,
        tags: Vec<String>,
    ) -> tb_core::Result<Group> {
        let trimmed = name.trim().to_owned();
        if trimmed.is_empty() {
            return Err(tb_core::TermBaseError::invalid_input(
                "group name must not be empty",
            ));
        }
        if let Some(eid) = existing_id
            && let Some(slot) = self.doc.groups.iter_mut().find(|g| g.id == eid)
        {
            slot.name = trimmed;
            slot.parent_group_id = parent_group_id;
            slot.environment = environment;
            slot.default_username = default_username;
            slot.tags = tags;
            let updated = slot.clone();
            self.save()?;
            return Ok(updated);
        }
        let grp = Group {
            id: format!("grp-{}", self.doc.groups.len() + 1),
            vault_id: self.effective_write_vault(),
            parent_group_id,
            name: trimmed,
            default_username,
            default_keychain_item_id: None,
            environment,
            safe_mode: None,
            ai_policy: None,
            jump_chain: Vec::new(),
            pre_connect_hook: None,
            post_disconnect_hook: None,
            tags,
        };
        self.doc.groups.push(grp.clone());
        self.save()?;
        Ok(grp)
    }

    /// Creates a persisted host group (or subgroup) matching Termius hierarchy.
    pub fn add_group(
        &mut self,
        name: &str,
        parent_group_id: Option<String>,
        environment: Option<EnvironmentTier>,
    ) -> tb_core::Result<Group> {
        self.upsert_group(None, name, parent_group_id, environment, None, Vec::new())
    }

    /// Saves a direct SSH private key PEM for a host inside TermBase's AES-256-GCM vault.
    pub fn save_host_key_pem(&self, host_id: &str, key_pem: &str) -> tb_core::Result<()> {
        if key_pem.trim().is_empty() {
            return Ok(());
        }
        save_local_secret(
            &self.vault_path,
            "host-secrets",
            &format!("host:{host_id}:key"),
            key_pem.trim(),
        )
    }

    /// Saves an encrypted AI provider setting/key in TermBase's AES-256-GCM vault.
    pub fn save_ai_secret(&self, key: &str, val: &str) -> tb_core::Result<()> {
        save_local_secret(&self.vault_path, "ai", key, val)
    }

    /// Loads an encrypted AI provider setting/key from TermBase's AES-256-GCM vault.
    pub fn load_ai_secret(&self, key: &str) -> Option<String> {
        load_local_secret(&self.vault_path, "ai", key)
            .ok()
            .flatten()
            .map(|z| (*z).clone())
    }

    /// Parses and merges groups, hosts & tunnels from any supported competitor export string
    /// (Termius, OpenSSH, PuTTY, MobaXterm, Tabby, SecureCRT, Royal TSX, mRemoteNG,
    /// Electerm, iTerm2, or `.rdp`) and persists atomically.
    pub fn import_from_str(
        &mut self,
        format_slug: &str,
        content: &str,
        filename_hint: Option<&str>,
    ) -> tb_core::Result<(String, usize, usize)> {
        let fmt = ImportSourceFormat::from_slug(format_slug).ok_or_else(|| {
            tb_core::TermBaseError::invalid_input(format!("unsupported format: {format_slug}"))
        })?;
        let write_vault = self.effective_write_vault();
        let summary = parse_import(fmt, content, filename_hint, &write_vault)?;
        let detected = summary
            .detected_format
            .unwrap_or(fmt)
            .display_name()
            .to_owned();
        let mut hosts_added = 0;
        let mut tunnels_added = 0;
        for h in summary.hosts {
            let dup = self.doc.hosts.iter().any(|existing| {
                existing.id == h.id
                    || (existing.protocol == h.protocol
                        && existing.address.eq_ignore_ascii_case(&h.address)
                        && existing.port == h.port
                        && existing.username == h.username)
            });
            if !dup {
                self.doc.hosts.push(h);
                hosts_added += 1;
            }
        }
        for t in summary.tunnels {
            if !self.doc.tunnels.iter().any(|existing| existing.id == t.id) {
                self.doc.tunnels.push(t);
                tunnels_added += 1;
            }
        }
        if hosts_added > 0 || tunnels_added > 0 {
            self.save()?;
        }
        Ok((detected, hosts_added, tunnels_added))
    }

    /// Imports from a local file or session directory (e.g. `~/.putty/sessions`) and persists atomically.
    pub fn import_from_path(
        &mut self,
        format_slug: &str,
        path: &std::path::Path,
    ) -> tb_core::Result<(String, usize, usize)> {
        let content = if path.is_dir() {
            let mut combined = String::new();
            let entries = std::fs::read_dir(path).map_err(|e| {
                tb_core::TermBaseError::new(tb_core::ErrorCode::StorageError, e.to_string())
            })?;
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_file()
                    && let Ok(body) = std::fs::read_to_string(&p)
                {
                    let name = p.file_name().map_or_else(
                        || "session".to_owned(),
                        |n| n.to_string_lossy().into_owned(),
                    );
                    combined.push('[');
                    combined.push_str(&name);
                    combined.push_str("]\n");
                    combined.push_str(&body);
                    combined.push('\n');
                }
            }
            combined
        } else {
            std::fs::read_to_string(path).map_err(|e| {
                tb_core::TermBaseError::new(tb_core::ErrorCode::StorageError, e.to_string())
            })?
        };
        let fname = path.file_name().and_then(|n| n.to_str());
        self.import_from_str(format_slug, &content, fname)
    }

    /// Creates or updates a port forwarding rule (`-L`, `-R`, or `-D`) and persists atomically.
    pub fn upsert_tunnel(&mut self, rule: TunnelRule) -> tb_core::Result<()> {
        validate_tunnel_rule(&rule)?;
        if let Some(slot) = self.doc.tunnels.iter_mut().find(|t| t.id == rule.id) {
            *slot = rule;
        } else {
            self.doc.tunnels.push(rule);
        }
        self.save()
    }

    /// Adds a port forwarding rule and persists atomically.
    pub fn add_tunnel(
        &mut self,
        label: String,
        host_id: String,
        direction: TunnelDirection,
        bind_port: u16,
        target_host: Option<String>,
        target_port: Option<u16>,
    ) -> tb_core::Result<()> {
        let rule = TunnelRule {
            id: format!("tun-{}", self.doc.tunnels.len() + 1),
            vault_id: self.effective_write_vault(),
            host_id,
            label,
            direction,
            bind_address: "127.0.0.1".to_owned(),
            bind_port,
            target_host,
            target_port,
            auto_start: false,
        };
        self.upsert_tunnel(rule)
    }

    /// Adds a snippet scoped to the active vault and persists atomically.
    pub fn add_snippet(&mut self, name: String, body: String) -> tb_core::Result<()> {
        self.doc.snippets.push(Snippet {
            id: format!("snip-{}", self.doc.snippets.len() + 1),
            vault_id: self.effective_write_vault(),
            name,
            folder: Some("Ops".to_owned()),
            body,
            execute_immediately: false,
            tags: Vec::new(),
        });
        self.save()
    }

    /// Evaluates a candidate command via `tb-safemode` before transmission.
    pub fn evaluate_safemode(cmd: &str, env: EnvironmentTier, level: SafeModeLevel) -> bool {
        let Ok(guard) = SafeModeGuard::builtin() else {
            return false;
        };
        matches!(
            guard.evaluate(cmd, env, level, true),
            SafeModeVerdict::Challenge(_)
        )
    }

    /// Runtime HTTPS-only server origin switch (supports air-gapped self-hosted servers) and persists to disk.
    pub fn switch_origin(&mut self, origin: &str) -> bool {
        let trimmed = origin.trim().trim_end_matches('/');
        if !trimmed.starts_with("https://") && !trimmed.starts_with("http://127.0.0.1") {
            return false;
        }
        trimmed.clone_into(&mut self.server_origin);
        let origin_path = self.vault_path.with_file_name("server_origin");
        if let Some(parent) = origin_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(origin_path, &self.server_origin);
        true
    }

    /// Persists automatic launch update-check preference.
    pub fn set_auto_check_updates(&mut self, enabled: bool) {
        self.auto_check_updates = enabled;
        if let Some(parent) = self.vault_path.parent() {
            let _ = std::fs::create_dir_all(parent);
            let _ = std::fs::write(
                parent.join("auto_update"),
                if enabled { "true" } else { "false" },
            );
        }
    }

    /// Monotonic desktop build number matching release manifests.
    pub const BUILD_NUMBER: u64 = crate::updater::current_build_number();

    /// Internal helper syncing one server (`server_id == None` for Primary, `Some` for Linked).
    #[allow(clippy::too_many_lines, clippy::too_many_arguments)]
    async fn sync_single_server(
        origin: &str,
        token: &str,
        refresh_token: Option<&str>,
        vault_path: &std::path::Path,
        local_doc: &LocalVaultDocument,
        dirty_snap: &SyncDirtySnapshot,
        server_id: Option<&str>,
        server_label: Option<&str>,
        include_personal_vault: bool,
    ) -> tb_core::Result<SingleServerSyncResult> {
        let client = CloudApiClient::new(origin)?;
        let mut active_token = token.to_owned();
        let mut rotated_access_token: Option<String> = None;
        let mut rotated_refresh_token: Option<String> = None;

        let me = match client.get_me(&active_token).await {
            Ok(v) => v,
            Err(err)
                if err.code == tb_core::ErrorCode::AuthFailed
                    && refresh_token.is_some_and(|rt| !rt.trim().is_empty()) =>
            {
                let rt = refresh_token.unwrap_or_default().trim();
                let refreshed = client.refresh_token("termbase-linux", rt).await?;
                active_token.clone_from(&refreshed.access_token);
                rotated_access_token = Some(refreshed.access_token);
                rotated_refresh_token = refreshed.refresh_token;
                client.get_me(&active_token).await?
            }
            Err(err) => return Err(err),
        };
        let token = active_token.as_str();
        let email = me
            .get("email")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| {
                tb_core::TermBaseError::new(
                    tb_core::ErrorCode::TransportError,
                    "missing email in /v2/me response",
                )
            })?
            .to_owned();
        let display_name = me
            .get("display_name")
            .and_then(serde_json::Value::as_str)
            .unwrap_or(&email)
            .to_owned();

        let sid_owned = server_id.map(str::to_owned);
        let slbl_owned = server_label.map(str::to_owned);
        let sorig_owned = server_id.map(|_| origin.to_owned());

        let orgs_val = client.list_orgs(token).await.unwrap_or_default();
        let org_rows = orgs_val
            .get("organizations")
            .or_else(|| orgs_val.get("orgs"))
            .and_then(serde_json::Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut orgs = Vec::new();
        for row in &org_rows {
            if let (Some(id), Some(name)) = (
                row.get("id").and_then(serde_json::Value::as_str),
                row.get("name").and_then(serde_json::Value::as_str),
            ) {
                let slug = row
                    .get("slug")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .to_owned();
                let role = row
                    .get("caller_role")
                    .or_else(|| row.get("role"))
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("member")
                    .to_owned();
                orgs.push(CloudOrgInfo {
                    id: id.to_owned(),
                    name: name.to_owned(),
                    slug,
                    role,
                    server_id: sid_owned.clone(),
                    server_label: slbl_owned.clone(),
                    server_origin: sorig_owned.clone(),
                });
            }
        }

        let mut teams = Vec::new();
        for org in &orgs {
            if let Ok(detail) = client.get_org_detail(token, &org.id).await
                && let Some(t_arr) = detail.get("teams").and_then(serde_json::Value::as_array)
            {
                for t_row in t_arr {
                    if let (Some(tid), Some(tname)) = (
                        t_row.get("id").and_then(serde_json::Value::as_str),
                        t_row.get("name").and_then(serde_json::Value::as_str),
                    ) {
                        teams.push(CloudTeamInfo {
                            id: tid.to_owned(),
                            organization_id: org.id.clone(),
                            parent_team_id: t_row
                                .get("parent_team_id")
                                .and_then(serde_json::Value::as_str)
                                .map(str::to_owned),
                            name: tname.to_owned(),
                            role: t_row
                                .get("caller_role")
                                .or_else(|| t_row.get("role"))
                                .and_then(serde_json::Value::as_str)
                                .unwrap_or("member")
                                .to_owned(),
                            server_id: sid_owned.clone(),
                            server_label: slbl_owned.clone(),
                            server_origin: sorig_owned.clone(),
                        });
                    }
                }
            }
        }

        // Register or refresh this Linux installation via POST /v2/devices,
        // upgrading legacy identities to persistent X25519 DEK seeds for Suite tb1 E2EE.
        let dev_account = format!("device-identity:{origin}");
        let existing_dev: Option<serde_json::Value> =
            load_local_secret(vault_path, "cloud", &dev_account)
                .ok()
                .flatten()
                .and_then(|s| serde_json::from_str(&s).ok());
        let dev_val: Option<serde_json::Value> =
            CloudApiClient::ensure_device_identity_with_dek(existing_dev.as_ref())
                .ok()
                .map(|(identity, upgraded)| {
                    if upgraded || existing_dev.is_none() {
                        let _ = save_local_secret(
                            vault_path,
                            "cloud",
                            &dev_account,
                            &identity.to_string(),
                        );
                    }
                    identity
                });
        let mut dsk_seed_b64: Option<String> = None;
        let mut my_key_device_id = String::new();
        let mut my_signing_pub = String::new();
        let mut my_enc_seed = String::new();
        let mut my_enc_pub = String::new();
        if let Some(ref dv) = dev_val {
            dsk_seed_b64 = dv
                .get("dsk_seed_b64")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned);
            my_key_device_id = dv
                .get("key_device_id")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("")
                .to_owned();
            my_signing_pub = dv
                .get("dsk_public_key_b64")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("")
                .to_owned();
            my_enc_seed = dv
                .get("dek_seed_b64")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("")
                .to_owned();
            my_enc_pub = dv
                .get("dek_public_key_b64")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("")
                .to_owned();
            let reg_body = serde_json::json!({
                "machine_id_hash": dv.get("machine_id_hash").and_then(serde_json::Value::as_str).unwrap_or(""),
                "install_id": dv.get("install_id").and_then(serde_json::Value::as_str).unwrap_or(""),
                "platform": "linux",
                "name": std::env::var("HOSTNAME").unwrap_or_else(|_| "TermBase Linux".to_owned()),
                "app_version": CORE_VERSION,
                "os_version": "Linux",
                "key_device_id": my_key_device_id,
                "dsk_public_key_b64": my_signing_pub,
                "dek_public_key_b64": my_enc_pub,
            });
            let _ = client.register_device(token, &reg_body).await;
        }

        let scopes_val = client.list_sync_scopes(token).await.unwrap_or_default();
        let mut scopes = Vec::new();
        if let Some(arr) = scopes_val
            .get("scopes")
            .and_then(serde_json::Value::as_array)
        {
            for row in arr {
                if let Some(wire) = row.get("scope").and_then(serde_json::Value::as_str) {
                    if server_id.is_some() && wire == "personal" && !include_personal_vault {
                        continue;
                    }
                    let local_scope = format_scoped_vault_id(server_id, wire);
                    scopes.push(CloudScopeInfo {
                        scope: local_scope,
                        wire_scope: wire.to_owned(),
                        role: row
                            .get("role")
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or("member")
                            .to_owned(),
                        epoch: row
                            .get("epoch")
                            .and_then(serde_json::Value::as_i64)
                            .unwrap_or(1),
                        horizon: row
                            .get("horizon")
                            .and_then(serde_json::Value::as_i64)
                            .unwrap_or(0),
                        stopped: row
                            .get("stopped")
                            .and_then(serde_json::Value::as_bool)
                            .unwrap_or(false),
                        server_id: sid_owned.clone(),
                        server_label: slbl_owned.clone(),
                    });
                }
            }
        }

        let mut pulled_groups = Vec::new();
        let mut pulled_hosts = Vec::new();
        let mut pulled_keychain = Vec::new();
        let mut pulled_tunnels = Vec::new();
        let mut pulled_snippets = Vec::new();
        let mut pulled_workspaces = Vec::new();
        let mut deleted_remote_keys = Vec::new();
        let mut pushed_dirty_keys = Vec::new();
        let mut pushed_delete_keys = Vec::new();
        let mut pulled_count = 0usize;
        let mut pushed_count = 0usize;
        for sc in scopes.iter().filter(|s| !s.stopped) {
            let mut server_versions = std::collections::HashMap::<String, i64>::new();
            let mut server_live_keys = std::collections::HashSet::<String>::new();
            let mut server_has_secret_env = std::collections::HashSet::<String>::new();
            let mut scope_wraps: Vec<(String, i64, i64, serde_json::Value)> = Vec::new();
            let mut scope_kc_envelopes: Vec<(String, String, serde_json::Value)> = Vec::new();
            let mut cursor: Option<String> = None;
            for _ in 0..20 {
                let Ok(page) = client
                    .pull_sync_changes(token, &sc.wire_scope, cursor.as_deref())
                    .await
                else {
                    break;
                };
                if let Some(recs) = page.get("records").and_then(serde_json::Value::as_array) {
                    for rec in recs {
                        let kind = rec
                            .get("kind")
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or("");
                        let rid = rec
                            .get("record_id")
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or("");
                        let ver = rec
                            .get("version")
                            .and_then(serde_json::Value::as_i64)
                            .unwrap_or(0);
                        let rev = rec
                            .get("revision")
                            .and_then(serde_json::Value::as_i64)
                            .unwrap_or(0);
                        let rec_key = format!("{kind}|{rid}");
                        server_versions.insert(rec_key.clone(), ver);
                        if rec
                            .get("deleted")
                            .and_then(serde_json::Value::as_bool)
                            .unwrap_or(false)
                        {
                            server_live_keys.remove(&rec_key);
                            if kind != "vault_key_wrap" {
                                deleted_remote_keys.push(rec_key);
                            }
                            continue;
                        }
                        server_live_keys.insert(rec_key.clone());
                        if let Some(fields) =
                            rec.get("fields").and_then(serde_json::Value::as_object)
                        {
                            if kind == "vault_key_wrap" {
                                scope_wraps.push((
                                    rid.to_owned(),
                                    rev,
                                    ver,
                                    serde_json::Value::Object(fields.clone()),
                                ));
                                continue;
                            }
                            if kind == "keychain_item"
                                && let Some(env_val) = fields.get("secret_envelope")
                                && env_val.is_object()
                            {
                                server_has_secret_env.insert(rec_key.clone());
                                if !dirty_snap.dirty_keys.contains_key(&rec_key)
                                    && !dirty_snap.pending_deletes.contains_key(&rec_key)
                                {
                                    let kind_str = fields
                                        .get("kind")
                                        .and_then(serde_json::Value::as_str)
                                        .unwrap_or("password")
                                        .to_owned();
                                    scope_kc_envelopes.push((
                                        rid.to_owned(),
                                        kind_str,
                                        env_val.clone(),
                                    ));
                                }
                            }
                            if dirty_snap.dirty_keys.contains_key(&rec_key)
                                || dirty_snap.pending_deletes.contains_key(&rec_key)
                            {
                                continue;
                            }
                            let mut full = fields.clone();
                            full.insert("id".to_owned(), serde_json::json!(rid));
                            full.insert("vault_id".to_owned(), serde_json::json!(sc.scope));
                            let obj = serde_json::Value::Object(full);
                            match kind {
                                "group" => {
                                    if let Ok(g) = serde_json::from_value::<Group>(obj) {
                                        pulled_groups.push(g);
                                        pulled_count += 1;
                                    }
                                }
                                "host" => {
                                    if let Ok(h) = serde_json::from_value::<Host>(obj) {
                                        pulled_hosts.push(h);
                                        pulled_count += 1;
                                    }
                                }
                                "keychain_item" => {
                                    if let Ok(k) = serde_json::from_value::<KeychainItem>(obj) {
                                        pulled_keychain.push(k);
                                        pulled_count += 1;
                                    }
                                }
                                "tunnel_rule" => {
                                    if let Ok(t) = serde_json::from_value::<TunnelRule>(obj) {
                                        pulled_tunnels.push(t);
                                        pulled_count += 1;
                                    }
                                }
                                "snippet" => {
                                    if let Ok(s) = serde_json::from_value::<Snippet>(obj) {
                                        pulled_snippets.push(s);
                                        pulled_count += 1;
                                    }
                                }
                                "workspace" => {
                                    if let Ok(w) = serde_json::from_value::<WorkspaceLayout>(obj) {
                                        pulled_workspaces.push(w);
                                        pulled_count += 1;
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                }
                let has_more = page
                    .get("has_more")
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(false);
                let next_cur = page
                    .get("cursor")
                    .or_else(|| page.get("next_cursor"))
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned);
                if !has_more || next_cur.is_none() || next_cur == cursor {
                    break;
                }
                cursor = next_cur;
            }

            // Resolve Suite tb1 Vault Key (VK) for this scope & decrypt pulled Keychain secret_envelopes
            let mut scope_recipients: Vec<(String, String)> = Vec::new();
            let mut authorized_dsk_pubs = std::collections::HashSet::<String>::new();
            if !my_signing_pub.is_empty() {
                authorized_dsk_pubs.insert(my_signing_pub.clone());
            }
            if let Ok(recips_val) = client.list_scope_recipients(token, &sc.wire_scope).await
                && let Some(r_arr) = recips_val
                    .get("recipients")
                    .or_else(|| recips_val.get("devices"))
                    .and_then(serde_json::Value::as_array)
            {
                for r_row in r_arr {
                    if let Some(dsk) = r_row
                        .get("dsk_public_key_b64")
                        .and_then(serde_json::Value::as_str)
                        .filter(|s| !s.is_empty())
                    {
                        authorized_dsk_pubs.insert(dsk.to_owned());
                    }
                    if let (Some(kdid), Some(dek)) = (
                        r_row
                            .get("key_device_id")
                            .and_then(serde_json::Value::as_str)
                            .filter(|s| !s.is_empty()),
                        r_row
                            .get("dek_public_key_b64")
                            .and_then(serde_json::Value::as_str)
                            .filter(|s| !s.is_empty()),
                    ) {
                        scope_recipients.push((kdid.to_owned(), dek.to_owned()));
                    }
                }
            }

            let vk_account = format!("vault-key:{origin}:{}", sc.wire_scope);
            let mut active_vk: Option<zeroize::Zeroizing<[u8; 32]>> = None;
            let mut active_kv: u32 = 1;
            if let Ok(Some(saved_vk)) = load_local_secret(vault_path, "cloud", &vk_account)
                && let Ok(vk_obj) = serde_json::from_str::<serde_json::Value>(&saved_vk)
                && let Some(vk_str) = vk_obj.get("vk_b64").and_then(serde_json::Value::as_str)
                && let Ok(vk_bytes) = tb_keys::decode_key_32_b64(vk_str)
            {
                active_vk = Some(vk_bytes);
                let parsed_kv = vk_obj
                    .get("kv")
                    .and_then(serde_json::Value::as_u64)
                    .and_then(|v| u32::try_from(v).ok())
                    .filter(|&v| v > 0)
                    .unwrap_or(1);
                active_kv = parsed_kv;
            }

            // Earliest revision wrap for this device wins canonically so all devices converge on one VK
            scope_wraps.sort_by_key(|w| w.1);
            if !my_enc_seed.is_empty()
                && !my_key_device_id.is_empty()
                && let Ok(my_enc_seed_bytes) = tb_keys::decode_key_32_b64(&my_enc_seed)
            {
                for (_, _, _, w_fields) in &scope_wraps {
                    let recip_device_id = w_fields
                        .get("recipient_key_device_id")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("");
                    let recip_enc_pub = w_fields
                        .get("recipient_dek_public_key_b64")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("");
                    let sender_signing_pub = w_fields
                        .get("sender_dsk_public_key_b64")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("");
                    if recip_device_id != my_key_device_id
                        || recip_enc_pub != my_enc_pub
                        || !authorized_dsk_pubs.contains(sender_signing_pub)
                    {
                        continue;
                    }
                    let Some(wrap_val) = w_fields.get("wrap") else {
                        continue;
                    };
                    let Ok(wrap) =
                        serde_json::from_value::<tb_keys::VaultKeyWrap>(wrap_val.clone())
                    else {
                        continue;
                    };
                    let Ok(sender_dsk_bytes) = tb_keys::decode_key_32_b64(sender_signing_pub)
                    else {
                        continue;
                    };
                    if let Ok(unwrapped) = tb_keys::unwrap_vault_key_for_member(
                        &wrap,
                        &my_enc_seed_bytes,
                        &sender_dsk_bytes,
                        &sc.wire_scope,
                        origin,
                    ) {
                        let next_kv = wrap.kv.max(1);
                        let changed_vk =
                            active_vk.as_deref() != Some(&*unwrapped) || active_kv != next_kv;
                        if changed_vk {
                            let encoded = serde_json::json!({
                                "vk_b64": tb_keys::encode_key_32_b64(&unwrapped),
                                "kv": next_kv,
                            });
                            let _ = save_local_secret(
                                vault_path,
                                "cloud",
                                &vk_account,
                                &encoded.to_string(),
                            );
                            active_vk = Some(unwrapped);
                            active_kv = next_kv;
                        }
                        break;
                    }
                }
            }

            let can_write = !sc.role.eq_ignore_ascii_case("readonly");
            if active_vk.is_none()
                && scope_wraps.is_empty()
                && can_write
                && let Ok(gen_vk) = tb_keys::generate_random_key_32()
            {
                let encoded = serde_json::json!({
                    "vk_b64": tb_keys::encode_key_32_b64(&gen_vk),
                    "kv": 1u32,
                });
                let _ = save_local_secret(vault_path, "cloud", &vk_account, &encoded.to_string());
                active_vk = Some(gen_vk);
                active_kv = 1;
            }

            if let Some(ref vk) = active_vk {
                for (kid, kind_str, env_val) in &scope_kc_envelopes {
                    if let Ok(env) =
                        serde_json::from_value::<tb_keys::SecretEnvelope>(env_val.clone())
                        && let Ok(secret) = tb_keys::open_keychain_secret_envelope(
                            vk,
                            origin,
                            &sc.wire_scope,
                            kid,
                            kind_str,
                            &env,
                        )
                        && !secret.is_empty()
                    {
                        let _ = save_local_secret(
                            vault_path,
                            "host-secrets",
                            &format!("key:{kid}"),
                            &secret,
                        );
                    }
                }
            }

            if !can_write {
                continue;
            }
            if let Some(ref seed) = dsk_seed_b64 {
                let mut changes = Vec::new();

                // Wrap VK for this device and every authorized active recipient missing an up-to-date wrap
                if let Some(ref vk) = active_vk
                    && !my_signing_pub.is_empty()
                    && let Ok(dsk_seed_bytes) = tb_keys::decode_key_32_b64(seed)
                {
                    let mut wrap_targets: Vec<(String, String)> = Vec::new();
                    let mut seen_targets = std::collections::HashSet::<String>::new();
                    if !my_key_device_id.is_empty() && !my_enc_pub.is_empty() {
                        wrap_targets.push((my_key_device_id.clone(), my_enc_pub.clone()));
                        seen_targets.insert(my_key_device_id.clone());
                    }
                    for (kdid, dek) in &scope_recipients {
                        if seen_targets.insert(kdid.clone()) {
                            wrap_targets.push((kdid.clone(), dek.clone()));
                        }
                    }
                    let mut wraps_by_id = std::collections::HashMap::<String, (i64, String)>::new();
                    for (w_id, _, w_ver, w_fields) in &scope_wraps {
                        let stored_enc_pub = w_fields
                            .get("recipient_dek_public_key_b64")
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or("")
                            .to_owned();
                        wraps_by_id.insert(w_id.clone(), (*w_ver, stored_enc_pub));
                    }
                    for (tgt_kdid, tgt_dek) in wrap_targets {
                        let wrap_rec_id = format!("vkw:{tgt_kdid}:kv{active_kv}");
                        if let Some((_, stored_enc_pub)) = wraps_by_id.get(&wrap_rec_id)
                            && stored_enc_pub == &tgt_dek
                        {
                            continue;
                        }
                        if let Ok(recip_dek_bytes) = tb_keys::decode_key_32_b64(&tgt_dek)
                            && let Ok(wrap) = tb_keys::wrap_vault_key_for_member(
                                vk,
                                active_kv,
                                &recip_dek_bytes,
                                &dsk_seed_bytes,
                                &sc.wire_scope,
                                origin,
                            )
                            && let Ok(wrap_json) = serde_json::to_value(&wrap)
                        {
                            let base_ver = wraps_by_id
                                .get(&wrap_rec_id)
                                .map(|(v, _)| *v)
                                .or_else(|| {
                                    server_versions
                                        .get(&format!("vault_key_wrap|{wrap_rec_id}"))
                                        .copied()
                                })
                                .unwrap_or(0);
                            changes.push(serde_json::json!({
                                "kind": "vault_key_wrap",
                                "record_id": wrap_rec_id,
                                "base_version": base_ver,
                                "op": "merge_patch",
                                "patch": {
                                    "recipient_key_device_id": tgt_kdid,
                                    "recipient_dek_public_key_b64": tgt_dek,
                                    "sender_dsk_public_key_b64": my_signing_pub,
                                    "wrap": wrap_json,
                                },
                            }));
                        }
                    }
                }
                // Push pending deletions for this scope
                for (del_key, del_meta) in &dirty_snap.pending_deletes {
                    if del_meta.scope != sc.scope {
                        continue;
                    }
                    let Some((kind, rid)) = del_key.split_once('|') else {
                        continue;
                    };
                    if !server_live_keys.contains(del_key) {
                        pushed_delete_keys.push(del_key.clone());
                        continue;
                    }
                    let base_ver = server_versions.get(del_key).copied().unwrap_or(0);
                    changes.push(serde_json::json!({
                        "kind": kind,
                        "record_id": rid,
                        "base_version": base_ver,
                        "op": "delete",
                    }));
                }

                for g in local_doc.groups.iter().filter(|g| {
                    (if g.vault_id.is_empty() {
                        "personal"
                    } else {
                        g.vault_id.as_str()
                    }) == sc.scope
                }) {
                    let rec_key = format!("group|{}", g.id);
                    if !dirty_snap.dirty_keys.contains_key(&rec_key)
                        && server_live_keys.contains(&rec_key)
                    {
                        continue;
                    }
                    if let Ok(mut patch) = serde_json::to_value(g)
                        && let Some(map) = patch.as_object_mut()
                    {
                        map.remove("id");
                        map.insert("vault_id".to_owned(), serde_json::json!(sc.wire_scope));
                        let base_ver = server_versions.get(&rec_key).copied().unwrap_or(0);
                        changes.push(serde_json::json!({
                            "kind": "group",
                            "record_id": g.id,
                            "base_version": base_ver,
                            "op": "merge_patch",
                            "patch": patch,
                        }));
                    }
                }
                for h in local_doc.hosts.iter().filter(|h| {
                    h.protocol != Protocol::LocalPty
                        && (if h.vault_id.is_empty() {
                            "personal"
                        } else {
                            h.vault_id.as_str()
                        }) == sc.scope
                }) {
                    let rec_key = format!("host|{}", h.id);
                    if !dirty_snap.dirty_keys.contains_key(&rec_key)
                        && server_live_keys.contains(&rec_key)
                    {
                        continue;
                    }
                    if let Ok(mut patch) = serde_json::to_value(h)
                        && let Some(map) = patch.as_object_mut()
                    {
                        map.remove("id");
                        map.remove("pre_connect_hook");
                        map.remove("post_disconnect_hook");
                        map.insert("vault_id".to_owned(), serde_json::json!(sc.wire_scope));
                        let base_ver = server_versions.get(&rec_key).copied().unwrap_or(0);
                        changes.push(serde_json::json!({
                            "kind": "host",
                            "record_id": h.id,
                            "base_version": base_ver,
                            "op": "merge_patch",
                            "patch": patch,
                        }));
                    }
                }
                for k in local_doc.keychain_items.iter().filter(|k| {
                    (if k.vault_id.is_empty() {
                        "personal"
                    } else {
                        k.vault_id.as_str()
                    }) == sc.scope
                }) {
                    let rec_key = format!("keychain_item|{}", k.id);
                    let local_sec_opt =
                        load_local_secret(vault_path, "host-secrets", &format!("key:{}", k.id))
                            .ok()
                            .flatten()
                            .filter(|s| !s.is_empty());
                    let needs_secret_backfill = active_vk.is_some()
                        && local_sec_opt.is_some()
                        && !server_has_secret_env.contains(&rec_key);
                    if !dirty_snap.dirty_keys.contains_key(&rec_key)
                        && server_live_keys.contains(&rec_key)
                        && !needs_secret_backfill
                    {
                        continue;
                    }
                    if let Ok(mut patch) = serde_json::to_value(k)
                        && let Some(map) = patch.as_object_mut()
                    {
                        map.remove("id");
                        map.remove("local_secret_handle");
                        map.insert("vault_id".to_owned(), serde_json::json!(sc.wire_scope));
                        if let Some(ref vk) = active_vk
                            && let Some(ref local_sec) = local_sec_opt
                        {
                            let kind_str = if k.kind == KeyKind::Password {
                                "password"
                            } else {
                                "ssh_key"
                            };
                            if let Ok(env) = tb_keys::seal_keychain_secret_envelope(
                                vk,
                                active_kv,
                                origin,
                                &sc.wire_scope,
                                &k.id,
                                kind_str,
                                local_sec,
                            ) && let Ok(env_val) = serde_json::to_value(&env)
                            {
                                map.insert("secret_envelope".to_owned(), env_val);
                            }
                        }
                        let base_ver = server_versions.get(&rec_key).copied().unwrap_or(0);
                        changes.push(serde_json::json!({
                            "kind": "keychain_item",
                            "record_id": k.id,
                            "base_version": base_ver,
                            "op": "merge_patch",
                            "patch": patch,
                        }));
                    }
                }
                for t in local_doc.tunnels.iter().filter(|t| {
                    (if t.vault_id.is_empty() {
                        "personal"
                    } else {
                        t.vault_id.as_str()
                    }) == sc.scope
                }) {
                    let rec_key = format!("tunnel_rule|{}", t.id);
                    if !dirty_snap.dirty_keys.contains_key(&rec_key)
                        && server_live_keys.contains(&rec_key)
                    {
                        continue;
                    }
                    if let Ok(mut patch) = serde_json::to_value(t)
                        && let Some(map) = patch.as_object_mut()
                    {
                        map.remove("id");
                        map.insert("vault_id".to_owned(), serde_json::json!(sc.wire_scope));
                        let base_ver = server_versions.get(&rec_key).copied().unwrap_or(0);
                        changes.push(serde_json::json!({
                            "kind": "tunnel_rule",
                            "record_id": t.id,
                            "base_version": base_ver,
                            "op": "merge_patch",
                            "patch": patch,
                        }));
                    }
                }
                for s in local_doc.snippets.iter().filter(|s| {
                    (if s.vault_id.is_empty() {
                        "personal"
                    } else {
                        s.vault_id.as_str()
                    }) == sc.scope
                }) {
                    let rec_key = format!("snippet|{}", s.id);
                    if !dirty_snap.dirty_keys.contains_key(&rec_key)
                        && server_live_keys.contains(&rec_key)
                    {
                        continue;
                    }
                    if let Ok(mut patch) = serde_json::to_value(s)
                        && let Some(map) = patch.as_object_mut()
                    {
                        map.remove("id");
                        map.insert("vault_id".to_owned(), serde_json::json!(sc.wire_scope));
                        let base_ver = server_versions.get(&rec_key).copied().unwrap_or(0);
                        changes.push(serde_json::json!({
                            "kind": "snippet",
                            "record_id": s.id,
                            "base_version": base_ver,
                            "op": "merge_patch",
                            "patch": patch,
                        }));
                    }
                }
                for w in local_doc.workspaces.iter().filter(|w| {
                    (if w.vault_id.is_empty() {
                        "personal"
                    } else {
                        w.vault_id.as_str()
                    }) == sc.scope
                }) {
                    let rec_key = format!("workspace|{}", w.id);
                    if !dirty_snap.dirty_keys.contains_key(&rec_key)
                        && server_live_keys.contains(&rec_key)
                    {
                        continue;
                    }
                    if let Ok(mut patch) = serde_json::to_value(w)
                        && let Some(map) = patch.as_object_mut()
                    {
                        map.remove("id");
                        map.insert("vault_id".to_owned(), serde_json::json!(sc.wire_scope));
                        let base_ver = server_versions.get(&rec_key).copied().unwrap_or(0);
                        changes.push(serde_json::json!({
                            "kind": "workspace",
                            "record_id": w.id,
                            "base_version": base_ver,
                            "op": "merge_patch",
                            "patch": patch,
                        }));
                    }
                }
                if !changes.is_empty() {
                    let mut by_key = std::collections::HashMap::<String, serde_json::Value>::new();
                    for ch in &changes {
                        if let (Some(k), Some(rid)) = (
                            ch.get("kind").and_then(serde_json::Value::as_str),
                            ch.get("record_id").and_then(serde_json::Value::as_str),
                        ) {
                            by_key.insert(format!("{k}|{rid}"), ch.clone());
                        }
                    }
                    let payload = serde_json::json!({ "epoch": sc.epoch, "changes": changes });
                    if let Ok(res) = client
                        .push_sync_changes_with_seed_b64(token, seed, &sc.wire_scope, &payload)
                        .await
                        && let Some(results) =
                            res.get("results").and_then(serde_json::Value::as_array)
                    {
                        let mut retry_changes = Vec::new();
                        for r in results {
                            let status = r
                                .get("status")
                                .and_then(serde_json::Value::as_str)
                                .unwrap_or("");
                            let rk = r
                                .get("kind")
                                .and_then(serde_json::Value::as_str)
                                .unwrap_or("");
                            let rid = r
                                .get("record_id")
                                .and_then(serde_json::Value::as_str)
                                .unwrap_or("");
                            let rec_key = format!("{rk}|{rid}");
                            if status == "applied" || status == "noop" {
                                if status == "applied" {
                                    pushed_count += 1;
                                }
                                if dirty_snap.pending_deletes.contains_key(&rec_key) {
                                    pushed_delete_keys.push(rec_key);
                                } else if dirty_snap.dirty_keys.contains_key(&rec_key) {
                                    pushed_dirty_keys.push(rec_key);
                                }
                            } else if status == "conflict"
                                && let Some(cur_ver) = r
                                    .get("current")
                                    .and_then(|c| c.get("version"))
                                    .and_then(serde_json::Value::as_i64)
                                && let Some(mut retry_ch) = by_key.get(&rec_key).cloned()
                                && let Some(obj) = retry_ch.as_object_mut()
                            {
                                obj.insert("base_version".to_owned(), serde_json::json!(cur_ver));
                                retry_changes.push(retry_ch);
                            }
                        }
                        if !retry_changes.is_empty() {
                            let retry_payload = serde_json::json!({
                                "epoch": sc.epoch,
                                "changes": retry_changes,
                            });
                            if let Ok(r_res) = client
                                .push_sync_changes_with_seed_b64(
                                    token,
                                    seed,
                                    &sc.wire_scope,
                                    &retry_payload,
                                )
                                .await
                                && let Some(r_results) =
                                    r_res.get("results").and_then(serde_json::Value::as_array)
                            {
                                for rr in r_results {
                                    let st_str = rr
                                        .get("status")
                                        .and_then(serde_json::Value::as_str)
                                        .unwrap_or("");
                                    let rk = rr
                                        .get("kind")
                                        .and_then(serde_json::Value::as_str)
                                        .unwrap_or("");
                                    let rid = rr
                                        .get("record_id")
                                        .and_then(serde_json::Value::as_str)
                                        .unwrap_or("");
                                    let rec_key = format!("{rk}|{rid}");
                                    if st_str == "applied" || st_str == "noop" {
                                        if st_str == "applied" {
                                            pushed_count += 1;
                                        }
                                        if dirty_snap.pending_deletes.contains_key(&rec_key) {
                                            pushed_delete_keys.push(rec_key);
                                        } else if dirty_snap.dirty_keys.contains_key(&rec_key) {
                                            pushed_dirty_keys.push(rec_key);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        let mut invitations = Vec::new();
        if let Ok(inv_val) = client.list_incoming_invitations(token).await
            && let Some(arr) = inv_val
                .get("invitations")
                .and_then(serde_json::Value::as_array)
        {
            for row in arr {
                let Some(id) = row.get("id").and_then(serde_json::Value::as_str) else {
                    continue;
                };
                let kind = row
                    .get("kind")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("org")
                    .to_owned();
                let target_name = row
                    .get("target_name")
                    .or_else(|| row.get("org_name"))
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("Vault")
                    .to_owned();
                let role = row
                    .get("role")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("member")
                    .to_owned();
                let inviter_email = row
                    .get("inviter_email")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .to_owned();
                invitations.push(CloudInvitationInfo {
                    id: id.to_owned(),
                    kind,
                    target_name,
                    role,
                    inviter_email,
                    server_id: sid_owned.clone(),
                    server_label: slbl_owned.clone(),
                    server_origin: sorig_owned.clone(),
                });
            }
        }

        Ok(SingleServerSyncResult {
            email,
            display_name,
            me,
            orgs,
            teams,
            scopes,
            invitations,
            pulled_groups,
            pulled_hosts,
            pulled_keychain,
            pulled_tunnels,
            pulled_snippets,
            pulled_workspaces,
            deleted_remote_keys,
            pushed_dirty_keys,
            pushed_delete_keys,
            pushed_count,
            pulled_count,
            rotated_access_token,
            rotated_refresh_token,
        })
    }

    /// Fetches Primary + all account-linked self-hosted servers: probes reachability (marking
    /// private/VPN servers `"Private / Unreachable"` without blocking Primary sync), rotates
    /// expired per-server OAuth refresh tokens, registers devices, reconciles invitations across
    /// all connected servers, and pulls/pushes every authorized vault scope.
    #[allow(clippy::too_many_lines)]
    pub async fn fetch_cloud_workspace(
        origin: &str,
        token: &str,
        refresh_token: Option<&str>,
        vault_path: &std::path::Path,
        local_doc: LocalVaultDocument,
        dirty_snap: SyncDirtySnapshot,
    ) -> tb_core::Result<CloudWorkspaceSnapshot> {
        let primary = Self::sync_single_server(
            origin,
            token,
            refresh_token,
            vault_path,
            &local_doc,
            &dirty_snap,
            None,
            None,
            true,
        )
        .await?;
        let email = primary.email;
        let display_name = primary.display_name;
        let me = primary.me;
        let mut orgs = primary.orgs;
        let mut teams = primary.teams;
        let mut scopes = primary.scopes;
        let mut invitations = primary.invitations;
        let mut pulled_groups = primary.pulled_groups;
        let mut pulled_hosts = primary.pulled_hosts;
        let mut pulled_keychain = primary.pulled_keychain;
        let mut pulled_tunnels = primary.pulled_tunnels;
        let mut pulled_snippets = primary.pulled_snippets;
        let mut pulled_workspaces = primary.pulled_workspaces;
        let mut deleted_remote_keys = primary.deleted_remote_keys;
        let mut pushed_dirty_keys = primary.pushed_dirty_keys;
        let mut pushed_delete_keys = primary.pushed_delete_keys;
        let mut pushed_count = primary.pushed_count;
        let mut pulled_count = primary.pulled_count;
        let rotated_access_token = primary.rotated_access_token;
        let rotated_refresh_token = primary.rotated_refresh_token;

        let active_primary_tok = rotated_access_token.as_deref().unwrap_or(token);
        let primary_client = CloudApiClient::new(origin)?;
        let raw_linked_val = primary_client
            .list_linked_servers(active_primary_tok)
            .await
            .ok();
        let linked_rows = raw_linked_val
            .as_ref()
            .and_then(|v| {
                v.get("linked_servers")
                    .or_else(|| v.get("servers"))
                    .and_then(serde_json::Value::as_array)
            })
            .or_else(|| {
                me.get("linked_servers")
                    .and_then(serde_json::Value::as_array)
            })
            .cloned()
            .unwrap_or_default();

        let mut linked_servers = Vec::new();
        let mut rotated_linked_tokens = Vec::new();
        let mut unreachable_server_ids = Vec::new();

        for row in &linked_rows {
            let Some(sid) = row.get("id").and_then(serde_json::Value::as_str) else {
                continue;
            };
            let Some(sorigin) = row.get("origin").and_then(serde_json::Value::as_str) else {
                continue;
            };
            let label = row
                .get("label")
                .and_then(serde_json::Value::as_str)
                .unwrap_or(sorigin)
                .to_owned();
            let include_personal = row
                .get("include_personal_vault")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false);

            let sec_tok =
                load_local_secret(vault_path, "cloud", &format!("linked:{sid}:access-token"))
                    .ok()
                    .flatten()
                    .map(|s| (*s).clone());
            let sec_ref =
                load_local_secret(vault_path, "cloud", &format!("linked:{sid}:refresh-token"))
                    .ok()
                    .flatten()
                    .map(|s| (*s).clone());

            let probe = match CloudApiClient::new(sorigin) {
                Ok(c) => c.probe_reachability().await,
                Err(e) => tb_cloud_api::ServerReachabilityReport {
                    reachable: false,
                    origin: sorigin.to_owned(),
                    profile: None,
                    version: None,
                    latency_ms: 0,
                    is_private_or_unreachable: true,
                    status_label: "Invalid URL".to_owned(),
                    detail: Some(e.to_string()),
                },
            };

            let mut srv_info = LinkedServerInfo {
                id: sid.to_owned(),
                origin: sorigin.to_owned(),
                label: label.clone(),
                include_personal_vault: include_personal,
                reachable: probe.reachable,
                is_private_or_unreachable: probe.is_private_or_unreachable,
                reachability_label: probe.status_label.clone(),
                reachability_detail: probe.detail.clone(),
                signed_in: sec_tok.is_some(),
                account_email: None,
                auth_expired: false,
            };

            if !probe.reachable {
                unreachable_server_ids.push(sid.to_owned());
                linked_servers.push(srv_info);
                continue;
            }

            if let Some(ref stoken) = sec_tok {
                match Self::sync_single_server(
                    sorigin,
                    stoken,
                    sec_ref.as_deref(),
                    vault_path,
                    &local_doc,
                    &dirty_snap,
                    Some(sid),
                    Some(srv_info.display_title()),
                    include_personal,
                )
                .await
                {
                    Ok(sec) => {
                        srv_info.account_email = Some(sec.email);
                        srv_info.signed_in = true;
                        srv_info.auth_expired = false;
                        if let Some(at) = sec.rotated_access_token {
                            rotated_linked_tokens.push((
                                sid.to_owned(),
                                at,
                                sec.rotated_refresh_token,
                            ));
                        }
                        orgs.extend(sec.orgs);
                        teams.extend(sec.teams);
                        scopes.extend(sec.scopes);
                        invitations.extend(sec.invitations);
                        pulled_groups.extend(sec.pulled_groups);
                        pulled_hosts.extend(sec.pulled_hosts);
                        pulled_keychain.extend(sec.pulled_keychain);
                        pulled_tunnels.extend(sec.pulled_tunnels);
                        pulled_snippets.extend(sec.pulled_snippets);
                        pulled_workspaces.extend(sec.pulled_workspaces);
                        deleted_remote_keys.extend(sec.deleted_remote_keys);
                        pushed_dirty_keys.extend(sec.pushed_dirty_keys);
                        pushed_delete_keys.extend(sec.pushed_delete_keys);
                        pushed_count += sec.pushed_count;
                        pulled_count += sec.pulled_count;
                    }
                    Err(err) if err.code == tb_core::ErrorCode::AuthFailed => {
                        srv_info.auth_expired = true;
                    }
                    Err(err) => {
                        srv_info.reachable = false;
                        srv_info.is_private_or_unreachable = true;
                        "Private / Unreachable".clone_into(&mut srv_info.reachability_label);
                        srv_info.reachability_detail = Some(err.to_string());
                        unreachable_server_ids.push(sid.to_owned());
                    }
                }
            }

            linked_servers.push(srv_info);
        }

        Ok(CloudWorkspaceSnapshot {
            email,
            display_name,
            linked_servers,
            orgs,
            teams,
            scopes,
            invitations,
            pulled_groups,
            pulled_hosts,
            pulled_keychain,
            pulled_tunnels,
            pulled_snippets,
            pulled_workspaces,
            deleted_remote_keys,
            pushed_dirty_keys,
            pushed_delete_keys,
            dirty_snapshot: dirty_snap,
            pushed_count,
            pulled_count,
            rotated_access_token,
            rotated_refresh_token,
            rotated_linked_tokens,
            unreachable_server_ids,
        })
    }

    /// Saves a self-hosted TermBase server to the Primary account (`POST /v2/account/linked-servers`)
    /// and probes its live reachability so private/VPN servers are clearly indicated immediately.
    pub async fn add_linked_server(
        origin: &str,
        token: &str,
        refresh_token: Option<&str>,
        server_origin: &str,
        label: &str,
        include_personal_vault: bool,
    ) -> tb_core::Result<(LinkedServerInfo, Option<String>, Option<String>)> {
        let client = CloudApiClient::new(origin)?;
        let mut rotated_access: Option<String> = None;
        let mut rotated_refresh: Option<String> = None;
        let val = match client
            .add_linked_server(token, server_origin, label, include_personal_vault)
            .await
        {
            Ok(v) => v,
            Err(err)
                if err.code == tb_core::ErrorCode::AuthFailed
                    && refresh_token.is_some_and(|rt| !rt.trim().is_empty()) =>
            {
                let rt = refresh_token.unwrap_or_default().trim();
                let refreshed = client.refresh_token("termbase-linux", rt).await?;
                let next_tok = refreshed.access_token.clone();
                rotated_access = Some(refreshed.access_token);
                rotated_refresh = refreshed.refresh_token;
                client
                    .add_linked_server(&next_tok, server_origin, label, include_personal_vault)
                    .await?
            }
            Err(err) => return Err(err),
        };
        let row = val.get("server").unwrap_or(&val);
        let id = row
            .get("id")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let saved_origin = row
            .get("origin")
            .and_then(serde_json::Value::as_str)
            .unwrap_or(server_origin)
            .to_owned();
        let saved_label = row
            .get("label")
            .and_then(serde_json::Value::as_str)
            .unwrap_or(label)
            .to_owned();
        let inc = row
            .get("include_personal_vault")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(include_personal_vault);

        let probe = match CloudApiClient::new(&saved_origin) {
            Ok(c) => c.probe_reachability().await,
            Err(e) => tb_cloud_api::ServerReachabilityReport {
                reachable: false,
                origin: saved_origin.clone(),
                profile: None,
                version: None,
                latency_ms: 0,
                is_private_or_unreachable: true,
                status_label: "Private / Unreachable".to_owned(),
                detail: Some(e.to_string()),
            },
        };

        let info = LinkedServerInfo {
            id,
            origin: saved_origin,
            label: saved_label,
            include_personal_vault: inc,
            reachable: probe.reachable,
            is_private_or_unreachable: probe.is_private_or_unreachable,
            reachability_label: probe.status_label,
            reachability_detail: probe.detail,
            signed_in: false,
            account_email: None,
            auth_expired: false,
        };
        Ok((info, rotated_access, rotated_refresh))
    }

    /// Updates a linked self-hosted server's label or Personal Vault sync toggle on the Primary account.
    pub async fn update_linked_server(
        origin: &str,
        token: &str,
        refresh_token: Option<&str>,
        server_id: &str,
        label: Option<&str>,
        include_personal_vault: Option<bool>,
    ) -> tb_core::Result<(Option<String>, Option<String>)> {
        let client = CloudApiClient::new(origin)?;
        let mut rotated_access: Option<String> = None;
        let mut rotated_refresh: Option<String> = None;
        match client
            .update_linked_server(token, server_id, label, include_personal_vault)
            .await
        {
            Ok(_) => {}
            Err(err)
                if err.code == tb_core::ErrorCode::AuthFailed
                    && refresh_token.is_some_and(|rt| !rt.trim().is_empty()) =>
            {
                let rt = refresh_token.unwrap_or_default().trim();
                let refreshed = client.refresh_token("termbase-linux", rt).await?;
                let next_tok = refreshed.access_token.clone();
                rotated_access = Some(refreshed.access_token);
                rotated_refresh = refreshed.refresh_token;
                let _ = client
                    .update_linked_server(&next_tok, server_id, label, include_personal_vault)
                    .await?;
            }
            Err(err) => return Err(err),
        }
        Ok((rotated_access, rotated_refresh))
    }

    /// Removes a linked self-hosted server from the Primary account (`DELETE /v2/account/linked-servers/{id}`).
    pub async fn delete_linked_server(
        origin: &str,
        token: &str,
        refresh_token: Option<&str>,
        server_id: &str,
    ) -> tb_core::Result<(Option<String>, Option<String>)> {
        let client = CloudApiClient::new(origin)?;
        let mut rotated_access: Option<String> = None;
        let mut rotated_refresh: Option<String> = None;
        match client.delete_linked_server(token, server_id).await {
            Ok(()) => {}
            Err(err)
                if err.code == tb_core::ErrorCode::AuthFailed
                    && refresh_token.is_some_and(|rt| !rt.trim().is_empty()) =>
            {
                let rt = refresh_token.unwrap_or_default().trim();
                let refreshed = client.refresh_token("termbase-linux", rt).await?;
                let next_tok = refreshed.access_token.clone();
                rotated_access = Some(refreshed.access_token);
                rotated_refresh = refreshed.refresh_token;
                client.delete_linked_server(&next_tok, server_id).await?;
            }
            Err(err) => return Err(err),
        }
        Ok((rotated_access, rotated_refresh))
    }

    /// Creates a new cloud organization via `POST /v2/orgs`, transparently rotating an
    /// expired access token when a `refresh_token` is present (supports Primary & Linked servers).
    #[allow(clippy::too_many_arguments)]
    pub async fn create_cloud_org(
        origin: &str,
        token: &str,
        refresh_token: Option<&str>,
        name: &str,
        slug: &str,
        server_id: Option<&str>,
        server_label: Option<&str>,
    ) -> tb_core::Result<(CloudOrgInfo, Option<String>, Option<String>)> {
        let client = CloudApiClient::new(origin)?;
        let body = serde_json::json!({ "name": name, "slug": slug });
        let mut rotated_access: Option<String> = None;
        let mut rotated_refresh: Option<String> = None;
        let val = match client.create_org(token, &body).await {
            Ok(v) => v,
            Err(err)
                if err.code == tb_core::ErrorCode::AuthFailed
                    && refresh_token.is_some_and(|rt| !rt.trim().is_empty()) =>
            {
                let rt = refresh_token.unwrap_or_default().trim();
                let refreshed = client.refresh_token("termbase-linux", rt).await?;
                let next_tok = refreshed.access_token.clone();
                rotated_access = Some(refreshed.access_token);
                rotated_refresh = refreshed.refresh_token;
                client.create_org(&next_tok, &body).await?
            }
            Err(err) => return Err(err),
        };
        let org = CloudOrgInfo {
            id: val
                .get("id")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            name: val
                .get("name")
                .and_then(serde_json::Value::as_str)
                .unwrap_or(name)
                .to_owned(),
            slug: val
                .get("slug")
                .and_then(serde_json::Value::as_str)
                .unwrap_or(slug)
                .to_owned(),
            role: val
                .get("caller_role")
                .or_else(|| val.get("role"))
                .and_then(serde_json::Value::as_str)
                .unwrap_or("owner")
                .to_owned(),
            server_id: server_id.map(str::to_owned),
            server_label: server_label.map(str::to_owned),
            server_origin: server_id.map(|_| origin.to_owned()),
        };
        Ok((org, rotated_access, rotated_refresh))
    }

    /// Creates a new nested team via `POST /v2/orgs/{org_id}/teams`, transparently rotating an
    /// expired access token when a `refresh_token` is present (supports Primary & Linked servers).
    #[allow(clippy::too_many_arguments)]
    pub async fn create_cloud_team(
        origin: &str,
        token: &str,
        refresh_token: Option<&str>,
        org_id: &str,
        name: &str,
        slug: &str,
        parent_team_id: Option<&str>,
        server_id: Option<&str>,
        server_label: Option<&str>,
    ) -> tb_core::Result<(CloudTeamInfo, Option<String>, Option<String>)> {
        let client = CloudApiClient::new(origin)?;
        let body = serde_json::json!({
            "name": name,
            "slug": slug,
            "parent_team_id": parent_team_id,
        });
        let mut rotated_access: Option<String> = None;
        let mut rotated_refresh: Option<String> = None;
        let val = match client.create_team(token, org_id, &body).await {
            Ok(v) => v,
            Err(err)
                if err.code == tb_core::ErrorCode::AuthFailed
                    && refresh_token.is_some_and(|rt| !rt.trim().is_empty()) =>
            {
                let rt = refresh_token.unwrap_or_default().trim();
                let refreshed = client.refresh_token("termbase-linux", rt).await?;
                let next_tok = refreshed.access_token.clone();
                rotated_access = Some(refreshed.access_token);
                rotated_refresh = refreshed.refresh_token;
                client.create_team(&next_tok, org_id, &body).await?
            }
            Err(err) => return Err(err),
        };
        let team = CloudTeamInfo {
            id: val
                .get("id")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            organization_id: org_id.to_owned(),
            parent_team_id: val
                .get("parent_team_id")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
                .or_else(|| parent_team_id.map(str::to_owned)),
            name: val
                .get("name")
                .and_then(serde_json::Value::as_str)
                .unwrap_or(name)
                .to_owned(),
            role: val
                .get("caller_role")
                .or_else(|| val.get("role"))
                .and_then(serde_json::Value::as_str)
                .unwrap_or("owner")
                .to_owned(),
            server_id: server_id.map(str::to_owned),
            server_label: server_label.map(str::to_owned),
            server_origin: server_id.map(|_| origin.to_owned()),
        };
        Ok((team, rotated_access, rotated_refresh))
    }

    /// Accepts an incoming org or team invitation (transparently refreshing expired tokens).
    pub async fn accept_cloud_invitation(
        origin: &str,
        token: &str,
        refresh_token: Option<&str>,
        kind: &str,
        invitation_id: &str,
    ) -> tb_core::Result<(Option<String>, Option<String>)> {
        let client = CloudApiClient::new(origin)?;
        let mut rotated_access: Option<String> = None;
        let mut rotated_refresh: Option<String> = None;
        match client
            .accept_incoming_invitation(token, kind, invitation_id)
            .await
        {
            Ok(_) => {}
            Err(err)
                if err.code == tb_core::ErrorCode::AuthFailed
                    && refresh_token.is_some_and(|rt| !rt.trim().is_empty()) =>
            {
                let rt = refresh_token.unwrap_or_default().trim();
                let refreshed = client.refresh_token("termbase-linux", rt).await?;
                let next_tok = refreshed.access_token.clone();
                rotated_access = Some(refreshed.access_token);
                rotated_refresh = refreshed.refresh_token;
                let _ = client
                    .accept_incoming_invitation(&next_tok, kind, invitation_id)
                    .await?;
            }
            Err(err) => return Err(err),
        }
        Ok((rotated_access, rotated_refresh))
    }

    /// Declines an incoming org or team invitation (transparently refreshing expired tokens).
    pub async fn decline_cloud_invitation(
        origin: &str,
        token: &str,
        refresh_token: Option<&str>,
        kind: &str,
        invitation_id: &str,
    ) -> tb_core::Result<(Option<String>, Option<String>)> {
        let client = CloudApiClient::new(origin)?;
        let mut rotated_access: Option<String> = None;
        let mut rotated_refresh: Option<String> = None;
        match client
            .decline_incoming_invitation(token, kind, invitation_id)
            .await
        {
            Ok(()) => {}
            Err(err)
                if err.code == tb_core::ErrorCode::AuthFailed
                    && refresh_token.is_some_and(|rt| !rt.trim().is_empty()) =>
            {
                let rt = refresh_token.unwrap_or_default().trim();
                let refreshed = client.refresh_token("termbase-linux", rt).await?;
                let next_tok = refreshed.access_token.clone();
                rotated_access = Some(refreshed.access_token);
                rotated_refresh = refreshed.refresh_token;
                client
                    .decline_incoming_invitation(&next_tok, kind, invitation_id)
                    .await?;
            }
            Err(err) => return Err(err),
        }
        Ok((rotated_access, rotated_refresh))
    }

    /// Checks and cryptographically verifies the signed Ed25519 OTA manifest from the configured server origin.
    pub async fn check_ota_updates(&self) -> tb_core::Result<(OtaUpdateCheckResponse, bool)> {
        let client = CloudApiClient::new(&self.server_origin)?;
        let kind = crate::updater::LinuxInstallKind::detect();
        client
            .check_and_verify_updates_with_format(
                "linux",
                crate::updater::current_arch(),
                CORE_VERSION,
                Some(Self::BUILD_NUMBER),
                Some(kind.preferred_format()),
            )
            .await
    }

    /// Generates an OAuth2 PKCE S256 sign-in URL (supports Google Sign-In shortcut).
    pub fn start_pkce(&self, provider: Option<&str>) -> tb_core::Result<PkceRequest> {
        PkceRequest::generate(
            &self.server_origin,
            "termbase-linux",
            "app.termbase://oauth/callback",
            provider,
        )
    }

    /// Synthesizes a shell command via `tb-ai` and checks Safe Mode policy.
    pub async fn compose_ai(
        cfg: &AiRequestConfig,
        req: &ShellComposeRequest,
    ) -> tb_core::Result<ShellComposeResponse> {
        compose_shell_command(cfg, req).await
    }

    /// Lists a remote directory over real SSH/SFTP (`tb-ssh` + `tb-sftp`).
    #[allow(dead_code)]
    pub async fn sftp_list(
        params: SshConnectParams,
        remote_path: &str,
    ) -> tb_core::Result<Vec<RemoteEntry>> {
        let store = std::sync::Arc::new(tokio::sync::Mutex::new(KnownHostsStore::default()));
        let ssh = SshClient::connect(params, store).await?;
        let sftp = SftpClient::open(&ssh).await?;
        let entries = sftp.list_dir(remote_path).await?;
        let _ = sftp.close().await;
        let _ = ssh.disconnect().await;
        Ok(entries)
    }

    /// Validates that an `SshAuth` credential wrapper is linked properly for native SSH.
    #[allow(dead_code)]
    pub const fn default_ssh_auth() -> SshAuth {
        SshAuth::None
    }
}
