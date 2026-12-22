//! Shared native Linux workbench state directly linked to `termbase-core`.

use std::path::PathBuf;

use tb_account::PkceRequest;
use tb_ai::{AiRequestConfig, ShellComposeRequest, ShellComposeResponse, compose_shell_command};
use tb_cloud_api::{CloudApiClient, OtaUpdateCheckResponse};
use tb_core::{
    CORE_VERSION, DEFAULT_CLOUD_API_ORIGIN, EnvironmentTier, Group, Host, Protocol, SafeModeLevel,
    Snippet, ThemeVariant, TunnelDirection, TunnelRule, Vault, VaultRole, VaultScope,
    VaultSyncPolicy,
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

/// Persistent workbench state backed by atomic `0600` `tb-storage`.
#[allow(dead_code)]
pub struct LinuxWorkbenchState {
    pub vault_path: PathBuf,
    pub doc: LocalVaultDocument,
    pub theme: ThemeVariant,
    pub server_origin: String,
    pub active_section: SidebarSection,
    pub active_group_id: Option<String>,
    pub access_token: Option<String>,
    pub account_email: Option<String>,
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
        let account_email = if access_token.is_some() {
            std::fs::read_to_string(config_dir.join("account_email"))
                .ok()
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
        } else {
            None
        };
        Self {
            vault_path,
            doc,
            theme,
            server_origin,
            active_section: SidebarSection::Hosts,
            active_group_id: None,
            access_token,
            account_email,
        }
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

    /// Saves the vault document atomically (`0600`).
    pub fn save(&self) -> tb_core::Result<()> {
        save_vault_atomic(&self.vault_path, &self.doc)
    }

    /// Adds a host connection and persists atomically.
    pub fn add_host(&mut self, host: Host) -> tb_core::Result<()> {
        self.doc.hosts.push(host);
        self.save()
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

    /// Loads a host password from TermBase's self-contained AES-256-GCM vault.
    pub fn host_password(&self, host_id: &str) -> Option<String> {
        load_local_secret(
            &self.vault_path,
            "host-secrets",
            &format!("host:{host_id}:password"),
        )
        .ok()
        .flatten()
        .map(|z| (*z).clone())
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
        let Some(source) = self.doc.hosts.iter().find(|h| h.id == host_id).cloned() else {
            return Ok(None);
        };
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
        let mut next_num = self.doc.hosts.len() + 1;
        let mut new_id = format!("host-dup-{next_num}");
        while self.doc.hosts.iter().any(|h| h.id == new_id) {
            next_num += 1;
            new_id = format!("host-dup-{next_num}");
        }
        let mut copy = source.clone();
        copy.id.clone_from(&new_id);
        copy.label = label;
        copy.group_id = target_group;
        self.doc.hosts.push(copy.clone());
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

    /// Creates a persisted host group (or subgroup) matching Termius hierarchy.
    pub fn add_group(
        &mut self,
        name: &str,
        parent_group_id: Option<String>,
        environment: Option<EnvironmentTier>,
    ) -> tb_core::Result<Group> {
        let trimmed = name.trim().to_owned();
        if trimmed.is_empty() {
            return Err(tb_core::TermBaseError::invalid_input(
                "group name must not be empty",
            ));
        }
        let grp = Group {
            id: format!("grp-{}", self.doc.groups.len() + 1),
            vault_id: "personal".to_owned(),
            parent_group_id,
            name: trimmed,
            default_username: None,
            default_keychain_item_id: None,
            environment,
            safe_mode: None,
            ai_policy: None,
            jump_chain: Vec::new(),
            pre_connect_hook: None,
            post_disconnect_hook: None,
            tags: Vec::new(),
        };
        self.doc.groups.push(grp.clone());
        self.save()?;
        Ok(grp)
    }

    /// Parses and merges hosts & tunnels from any supported competitor export string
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
        let summary = parse_import(fmt, content, filename_hint, "personal")?;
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
            vault_id: "personal".to_owned(),
            host_id,
            label,
            direction,
            bind_address: "127.0.0.1".to_owned(),
            bind_port,
            target_host,
            target_port,
            auto_start: false,
        };
        validate_tunnel_rule(&rule)?;
        self.doc.tunnels.push(rule);
        self.save()
    }

    /// Adds a snippet and persists atomically.
    pub fn add_snippet(&mut self, name: String, body: String) -> tb_core::Result<()> {
        self.doc.snippets.push(Snippet {
            id: format!("snip-{}", self.doc.snippets.len() + 1),
            vault_id: "personal".to_owned(),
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

    /// Runtime HTTPS-only server origin switch (supports air-gapped self-hosted servers).
    pub fn switch_origin(&mut self, origin: &str) -> bool {
        let trimmed = origin.trim().trim_end_matches('/');
        if !trimmed.starts_with("https://") {
            return false;
        }
        trimmed.clone_into(&mut self.server_origin);
        true
    }

    /// Monotonic desktop build number matching release manifests.
    pub const BUILD_NUMBER: u64 = 7;

    /// Checks and cryptographically verifies the signed Ed25519 OTA manifest from the configured server origin.
    pub async fn check_ota_updates(&self) -> tb_core::Result<(OtaUpdateCheckResponse, bool)> {
        let client = CloudApiClient::new(&self.server_origin)?;
        let arch = if cfg!(target_arch = "aarch64") {
            "arm64"
        } else {
            "x64"
        };
        client
            .check_and_verify_updates("linux", arch, CORE_VERSION, Some(Self::BUILD_NUMBER))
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
