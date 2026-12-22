//! Clean-room importers for Termius, OpenSSH `~/.ssh/config`, PuTTY, MobaXterm, Tabby,
//! SecureCRT, Royal TSX/TS, mRemoteNG, Electerm, iTerm2, and Microsoft `.rdp` files.

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

mod competitors;

use std::collections::HashMap;
use std::env;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tb_core::{
    EnvironmentTier, Host, JumpHop, Protocol, RdpConfig, Result, TermBaseError, TunnelDirection,
    TunnelRule,
};

pub use competitors::{
    parse_electerm_json, parse_iterm2_profiles, parse_mobaxterm_sessions, parse_mremoteng_xml,
    parse_putty_sessions, parse_royal_tsx, parse_securecrt, parse_tabby_config,
};

/// Supported external import formats across all popular terminal, SSH, and RDP clients.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ImportSourceFormat {
    /// Automatically detect the competitor format from filename and file contents.
    Auto,
    /// Termius JSON export (hosts, groups, tags, jump hosts, and port forwardings).
    TermiusJson,
    /// Termius CSV export (RFC 4180 quoted CSV with labels, hosts, groups, tags).
    TermiusCsv,
    /// OpenSSH `~/.ssh/config` (`Host`, `HostName`, `User`, `Port`, `ProxyJump`, forwards).
    OpenSshConfig,
    /// PuTTY saved sessions (Windows `.reg` exports or Unix `~/.putty/sessions/*`).
    PuttySessions,
    /// MobaXterm `.mxtsessions` bookmarks (SSH, Telnet, RDP, Serial).
    MobaXterm,
    /// Tabby (`config.yaml` or JSON exports).
    Tabby,
    /// SecureCRT (`SecureCRT.xml` or standalone `.ini` session files).
    SecureCrt,
    /// Royal TSX / Royal TS (`.rtsx` XML or JSON exports).
    RoyalTsx,
    /// mRemoteNG (`confCons.xml` hierarchical SSH, RDP, and Telnet connections).
    MRemoteNg,
    /// Electerm (`electerm-bookmarks.json` with folder groups).
    Electerm,
    /// iTerm2 Dynamic Profiles JSON (`Profiles` extracting `ssh`/`mosh`/`telnet`).
    ITerm2,
    /// Microsoft Remote Desktop (`.rdp`) connection files.
    MicrosoftRdp,
}

impl ImportSourceFormat {
    /// Canonical lowercase CLI / API slug for this importer format.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::TermiusJson => "termius-json",
            Self::TermiusCsv => "termius-csv",
            Self::OpenSshConfig => "ssh-config",
            Self::PuttySessions => "putty",
            Self::MobaXterm => "mobaxterm",
            Self::Tabby => "tabby",
            Self::SecureCrt => "securecrt",
            Self::RoyalTsx => "royaltsx",
            Self::MRemoteNg => "mremoteng",
            Self::Electerm => "electerm",
            Self::ITerm2 => "iterm2",
            Self::MicrosoftRdp => "rdp",
        }
    }

    /// Human-readable display label for native apps and CLI summaries.
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Auto => "Auto-Detect",
            Self::TermiusJson => "JSON Host List (Generic / termius-export)",
            Self::TermiusCsv => "CSV Host List (RFC 4180)",
            Self::OpenSshConfig => "OpenSSH (~/.ssh/config)",
            Self::PuttySessions => "PuTTY (.reg / ~/.putty/sessions)",
            Self::MobaXterm => "MobaXterm (.mxtsessions)",
            Self::Tabby => "Tabby (config.yaml)",
            Self::SecureCrt => "SecureCRT (XML / INI)",
            Self::RoyalTsx => "Royal TSX / TS (.rtsx / XML / JSON)",
            Self::MRemoteNg => "mRemoteNG (confCons.xml)",
            Self::Electerm => "Electerm (JSON)",
            Self::ITerm2 => "iTerm2 (Exported Profiles JSON)",
            Self::MicrosoftRdp => "Microsoft Remote Desktop (.rdp)",
        }
    }

    /// Parses a CLI or FFI slug (including common aliases like `json`, `csv`, `ssh`, `moba`).
    pub fn from_slug(slug: &str) -> Option<Self> {
        match slug.trim().to_ascii_lowercase().as_str() {
            "auto" | "" => Some(Self::Auto),
            "json" | "generic-json" | "termius" | "termius-json" => Some(Self::TermiusJson),
            "csv" | "generic-csv" | "termius-csv" => Some(Self::TermiusCsv),
            "ssh" | "ssh-config" | "openssh" | "openssh-config" => Some(Self::OpenSshConfig),
            "putty" | "putty-sessions" | "putty-reg" => Some(Self::PuttySessions),
            "moba" | "mobaxterm" | "mxtsessions" => Some(Self::MobaXterm),
            "tabby" | "tabby-yaml" | "tabby-json" => Some(Self::Tabby),
            "securecrt" | "crt" | "vandyke" => Some(Self::SecureCrt),
            "royal" | "royalts" | "royaltsx" | "rtsx" => Some(Self::RoyalTsx),
            "mremoteng" | "mremote" => Some(Self::MRemoteNg),
            "electerm" => Some(Self::Electerm),
            "iterm" | "iterm2" => Some(Self::ITerm2),
            "rdp" | "microsoft-rdp" | "mstsc" => Some(Self::MicrosoftRdp),
            _ => None,
        }
    }
}

/// UI metadata describing a supported competitor importer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImporterDescriptor {
    /// Canonical format identifier (`termius-json`, `putty`, etc.).
    pub id: String,
    /// Display name shown in native UI pickers.
    pub name: String,
    /// UI grouping category (`Popular SSH Clients`, `Cross-Platform`, `Enterprise & Windows`, `System Configs`).
    pub category: String,
    /// Typical file extensions accepted by this format.
    pub extensions: Vec<String>,
    /// Brief description of what gets imported (hosts, groups, tunnels, protocols).
    pub description: String,
    /// Quick tip telling the user where to export from the competitor app.
    pub export_hint: String,
}

/// A discovered local configuration file that can be imported with one click.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetectedLocalSource {
    /// Canonical importer format ID (`ssh-config`, `tabby`, `putty`, `iterm2`).
    pub format_id: String,
    /// Human-readable competitor name.
    pub format_name: String,
    /// Absolute path on disk.
    pub path: String,
    /// Short label displayed in the native import picker.
    pub label: String,
}

/// Summary of a dry-run or committed host & tunnel import operation.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportSummary {
    /// Format that parsed this input (useful when running in `Auto` mode).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detected_format: Option<ImportSourceFormat>,
    /// Parsed candidate hosts.
    pub hosts: Vec<Host>,
    /// Parsed port-forwarding rules (`LocalForward`, `RemoteForward`, `DynamicForward`).
    pub tunnels: Vec<TunnelRule>,
    /// Non-fatal warnings encountered during parsing.
    pub warnings: Vec<String>,
}

/// Returns the ordered catalog of verified external importers (only clients with real native exports or config files).
pub fn supported_importers() -> Vec<ImporterDescriptor> {
    vec![
        ImporterDescriptor {
            id: "auto".to_owned(),
            name: "Auto-Detect".to_owned(),
            category: "Recommended".to_owned(),
            extensions: vec![
                "config", "reg", "mxtsessions", "yaml", "yml", "xml", "rtsx", "ini", "json", "csv",
                "rdp",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect(),
            description: "Automatically detects any verified export format from file extension and contents.".to_owned(),
            export_hint: "Drop or paste files from OpenSSH, PuTTY, MobaXterm, Tabby, SecureCRT, Royal TSX/TS, mRemoteNG, Electerm, iTerm2, Microsoft .rdp, or CSV/JSON.".to_owned(),
        },
        ImporterDescriptor {
            id: "ssh-config".to_owned(),
            name: "OpenSSH (~/.ssh/config)".to_owned(),
            category: "System Configs".to_owned(),
            extensions: vec!["config".to_owned(), "conf".to_owned()],
            description: "Imports Host blocks, ProxyJump chains, ForwardAgent, ServerAliveInterval, and Local/Remote/Dynamic forwards.".to_owned(),
            export_hint: "Select ~/.ssh/config or any included OpenSSH config fragment.".to_owned(),
        },
        ImporterDescriptor {
            id: "putty".to_owned(),
            name: "PuTTY (.reg / ~/.putty/sessions)".to_owned(),
            category: "Verified SSH Clients".to_owned(),
            extensions: vec!["reg".to_owned(), "ini".to_owned()],
            description: "Imports Windows Registry (.reg) PuTTY session exports and Unix ~/.putty/sessions files including port forwards and Serial.".to_owned(),
            export_hint: "Windows: reg export HKCU\\Software\\SimonTatham\\PuTTY\\Sessions putty.reg — or select ~/.putty/sessions/* on macOS/Linux.".to_owned(),
        },
        ImporterDescriptor {
            id: "mobaxterm".to_owned(),
            name: "MobaXterm (.mxtsessions)".to_owned(),
            category: "Verified SSH Clients".to_owned(),
            extensions: vec!["mxtsessions".to_owned()],
            description: "Imports MobaXterm folder hierarchies (`SubRep`) and SSH, RDP, Telnet, and Serial sessions.".to_owned(),
            export_hint: "MobaXterm -> User sessions sidebar -> Right-click folder -> Export sessions to file (.mxtsessions).".to_owned(),
        },
        ImporterDescriptor {
            id: "tabby".to_owned(),
            name: "Tabby (config.yaml)".to_owned(),
            category: "Verified SSH Clients".to_owned(),
            extensions: vec!["yaml".to_owned(), "yml".to_owned(), "json".to_owned()],
            description: "Imports Tabby SSH, Serial, Telnet, and RDP profiles along with profile groups and jump hosts.".to_owned(),
            export_hint: "Tabby -> Settings -> Config file -> Show config file (`config.yaml`).".to_owned(),
        },
        ImporterDescriptor {
            id: "securecrt".to_owned(),
            name: "SecureCRT (XML / INI)".to_owned(),
            category: "Enterprise & Windows".to_owned(),
            extensions: vec!["xml".to_owned(), "ini".to_owned()],
            description: "Imports VanDyke SecureCRT XML exports (`SecureCRT.xml`) with nested folders and standalone `.ini` session files.".to_owned(),
            export_hint: "SecureCRT -> Tools -> Export Settings… -> Save as SecureCRT.xml (or Config/Sessions/*.ini).".to_owned(),
        },
        ImporterDescriptor {
            id: "royaltsx".to_owned(),
            name: "Royal TSX / TS (.rtsx / XML / JSON)".to_owned(),
            category: "Cross-Platform".to_owned(),
            extensions: vec!["rtsx".to_owned(), "xml".to_owned(), "json".to_owned()],
            description: "Imports Royal TSX / Royal TS folders, SSH/Terminal connections, and Remote Desktop (RDP) entries.".to_owned(),
            export_hint: "Royal TSX / TS -> Right-click document or folder -> Export -> XML / JSON (unencrypted).".to_owned(),
        },
        ImporterDescriptor {
            id: "mremoteng".to_owned(),
            name: "mRemoteNG (confCons.xml)".to_owned(),
            category: "Enterprise & Windows".to_owned(),
            extensions: vec!["xml".to_owned()],
            description: "Imports mRemoteNG folder containers and SSH1/SSH2, RDP (with AD Domain), and Telnet connections.".to_owned(),
            export_hint: "mRemoteNG -> File -> Export to File -> mRemoteNG XML (`confCons.xml`).".to_owned(),
        },
        ImporterDescriptor {
            id: "electerm".to_owned(),
            name: "Electerm (JSON Backup)".to_owned(),
            category: "Cross-Platform".to_owned(),
            extensions: vec!["json".to_owned()],
            description: "Imports Electerm bookmarks and `bookmarkGroups` folders across SSH, RDP, Telnet, and Serial.".to_owned(),
            export_hint: "Electerm -> Settings -> Backup / Export bookmarks as JSON.".to_owned(),
        },
        ImporterDescriptor {
            id: "iterm2".to_owned(),
            name: "iTerm2 (Exported Profiles JSON)".to_owned(),
            category: "Cross-Platform".to_owned(),
            extensions: vec!["json".to_owned()],
            description: "Extracts SSH, Mosh, and Telnet connections and tags from iTerm2 exported profile JSON.".to_owned(),
            export_hint: "iTerm2 -> Settings -> Profiles -> select profiles -> Other Actions -> Export Selected Profiles… (.json).".to_owned(),
        },
        ImporterDescriptor {
            id: "rdp".to_owned(),
            name: "Microsoft Remote Desktop (.rdp)".to_owned(),
            category: "System Configs".to_owned(),
            extensions: vec!["rdp".to_owned()],
            description: "Imports standard `.rdp` files including custom port, username, AD domain, resolution, NLA, and clipboard settings.".to_owned(),
            export_hint: "Select any Windows / macOS Microsoft Remote Desktop `.rdp` file.".to_owned(),
        },
        ImporterDescriptor {
            id: "csv".to_owned(),
            name: "CSV Host List (Generic)".to_owned(),
            category: "Generic & Extractors".to_owned(),
            extensions: vec!["csv".to_owned()],
            description: "Imports RFC 4180 CSV host lists (Label, Address, Port, Username, Group, Tags, Protocol).".to_owned(),
            export_hint: "Use for spreadsheet exports or CSV generated by third-party extractors (Termius has no built-in GUI export).".to_owned(),
        },
        ImporterDescriptor {
            id: "json".to_owned(),
            name: "JSON Host List (Generic / termius-export)".to_owned(),
            category: "Generic & Extractors".to_owned(),
            extensions: vec!["json".to_owned()],
            description: "Imports normalized JSON host/group/tunnel lists from scripts or open-source extractors like `termius-export`.".to_owned(),
            export_hint: "Termius has no built-in GUI export — load JSON from `termius-export` or any `{hosts:[…]}` export.".to_owned(),
        },
    ]
}

/// Discovers well-known local config files on the user's machine for one-click import.
/// Read-only inspection of standard config locations; never reads private keys or secrets.
pub fn discover_local_sources() -> Vec<DetectedLocalSource> {
    let mut found = Vec::new();
    let Some(home) = env::var_os("HOME")
        .or_else(|| env::var_os("USERPROFILE"))
        .map(PathBuf::from)
    else {
        return found;
    };

    let candidates: Vec<(&str, &str, &str, PathBuf)> = vec![
        (
            "ssh-config",
            "OpenSSH (~/.ssh/config)",
            "~/.ssh/config",
            home.join(".ssh").join("config"),
        ),
        (
            "tabby",
            "Tabby (macOS)",
            "Tabby config.yaml",
            home.join("Library")
                .join("Application Support")
                .join("tabby")
                .join("config.yaml"),
        ),
        (
            "tabby",
            "Tabby (Linux)",
            "~/.config/tabby/config.yaml",
            home.join(".config").join("tabby").join("config.yaml"),
        ),
        (
            "tabby",
            "Tabby (Windows)",
            "%APPDATA%\\tabby\\config.yaml",
            home.join("AppData")
                .join("Roaming")
                .join("tabby")
                .join("config.yaml"),
        ),
    ];

    for (format_id, format_name, label, path) in candidates {
        if path.is_file() {
            found.push(DetectedLocalSource {
                format_id: format_id.to_owned(),
                format_name: format_name.to_owned(),
                path: path.to_string_lossy().into_owned(),
                label: label.to_owned(),
            });
        }
    }

    // Check iTerm2 DynamicProfiles JSON files on macOS
    let iterm_dir = home
        .join("Library")
        .join("Application Support")
        .join("iTerm2")
        .join("DynamicProfiles");
    if let Ok(entries) = std::fs::read_dir(&iterm_dir) {
        for entry in entries.flatten().take(5) {
            let p = entry.path();
            if p.is_file()
                && p.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("json"))
            {
                let fname = p.file_name().map_or_else(
                    || "DynamicProfile.json".to_owned(),
                    |n| n.to_string_lossy().into_owned(),
                );
                found.push(DetectedLocalSource {
                    format_id: "iterm2".to_owned(),
                    format_name: "iTerm2 (Dynamic Profiles)".to_owned(),
                    path: p.to_string_lossy().into_owned(),
                    label: format!("iTerm2 / {fname}"),
                });
            }
        }
    }

    // Check Unix ~/.putty/sessions directory
    let putty_dir = home.join(".putty").join("sessions");
    if let Ok(entries) = std::fs::read_dir(&putty_dir) {
        for entry in entries.flatten().take(5) {
            let p = entry.path();
            if p.is_file() {
                let fname = p.file_name().map_or_else(
                    || "session".to_owned(),
                    |n| n.to_string_lossy().into_owned(),
                );
                if fname.eq_ignore_ascii_case("Default%20Settings") {
                    continue;
                }
                found.push(DetectedLocalSource {
                    format_id: "putty".to_owned(),
                    format_name: "PuTTY Session".to_owned(),
                    path: p.to_string_lossy().into_owned(),
                    label: format!("PuTTY / {fname}"),
                });
            }
        }
    }

    found
}

/// Detects the most likely competitor import format from filename extension and content signatures.
#[allow(clippy::too_many_lines)]
pub fn detect_format(input: &str, filename_hint: Option<&str>) -> ImportSourceFormat {
    let ext = filename_hint
        .and_then(|f| Path::new(f).extension())
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    let fname_lower = filename_hint
        .and_then(|f| Path::new(f).file_name())
        .and_then(|n| n.to_str())
        .map_or_default(str::to_ascii_lowercase);

    let trimmed = input.trim_start_matches('\u{feff}').trim();

    // Strong extension matches first
    match ext.as_deref() {
        Some("mxtsessions") => return ImportSourceFormat::MobaXterm,
        Some("rtsx") => return ImportSourceFormat::RoyalTsx,
        Some("rdp") => return ImportSourceFormat::MicrosoftRdp,
        Some("reg") => return ImportSourceFormat::PuttySessions,
        Some("csv") => return ImportSourceFormat::TermiusCsv,
        Some("yaml" | "yml") => return ImportSourceFormat::Tabby,
        _ => {}
    }

    // Content-based sniffing for XML
    if trimmed.starts_with('<') {
        if trimmed.contains("<VanDyke") || trimmed.contains("<key name=\"Sessions\"") {
            return ImportSourceFormat::SecureCrt;
        }
        if trimmed.contains("<RoyalDocument")
            || trimmed.contains("<RoyalObject")
            || trimmed.contains("<RoyalFolder")
            || trimmed.contains("RoyalSSHConnection")
            || trimmed.contains("RoyalRDSConnection")
        {
            return ImportSourceFormat::RoyalTsx;
        }
        if trimmed.contains("<Connections")
            || trimmed.contains("mrng:")
            || (trimmed.contains("<Node ") && trimmed.contains("Hostname="))
        {
            return ImportSourceFormat::MRemoteNg;
        }
    }

    // Content-based sniffing for JSON
    if trimmed.starts_with('{') || trimmed.starts_with('[') {
        if let Ok(val) = serde_json::from_str::<Value>(trimmed) {
            if val.get("bookmarks").is_some() || val.get("bookmarkGroups").is_some() {
                return ImportSourceFormat::Electerm;
            }
            if val.get("Profiles").is_some() {
                return ImportSourceFormat::ITerm2;
            }
            if val.get("profiles").is_some() && val.get("hosts").is_none() {
                return ImportSourceFormat::Tabby;
            }
            if val.get("Objects").is_some()
                || val
                    .get("Type")
                    .and_then(Value::as_str)
                    .is_some_and(|t| t.contains("Royal") || t.eq_ignore_ascii_case("Folder"))
            {
                return ImportSourceFormat::RoyalTsx;
            }
            if val.get("hosts").is_some() {
                return ImportSourceFormat::TermiusJson;
            }
            // Inspect array element shape
            if let Some(first) = val.as_array().and_then(|a| a.first()) {
                if first.get("Command").is_some() && first.get("Name").is_some() {
                    return ImportSourceFormat::ITerm2;
                }
                if first.get("options").is_some() && first.get("type").is_some() {
                    return ImportSourceFormat::Tabby;
                }
                if first.get("URI").is_some() || first.get("ComputerName").is_some() {
                    return ImportSourceFormat::RoyalTsx;
                }
                if first.get("title").is_some() && first.get("host").is_some() {
                    return ImportSourceFormat::Electerm;
                }
                return ImportSourceFormat::TermiusJson;
            }
        }
        return ImportSourceFormat::TermiusJson;
    }

    // Content-based sniffing for plain text / INI / YAML / CSV / SSH config
    if trimmed.contains("SimonTatham\\PuTTY")
        || trimmed.contains("Windows Registry Editor")
        || (trimmed.contains("HostName=") && trimmed.contains("PortNumber="))
    {
        return ImportSourceFormat::PuttySessions;
    }
    if trimmed.contains("[Bookmarks") && trimmed.contains("ImgNum=") {
        return ImportSourceFormat::MobaXterm;
    }
    if trimmed.contains("S:\"Hostname\"=") || trimmed.contains("D:\"[SSH2] Port\"=") {
        return ImportSourceFormat::SecureCrt;
    }
    if trimmed.to_ascii_lowercase().contains("full address:s:") {
        return ImportSourceFormat::MicrosoftRdp;
    }
    if trimmed.contains("profiles:") && trimmed.contains("options:") {
        return ImportSourceFormat::Tabby;
    }
    if fname_lower == "config"
        || trimmed.lines().any(|l| {
            let t = l.trim_start();
            t.starts_with("Host ") || t.starts_with("Host\t")
        })
    {
        return ImportSourceFormat::OpenSshConfig;
    }
    if let Some(first_line) = trimmed.lines().next() {
        let low = first_line.to_ascii_lowercase();
        if low.contains(',')
            && (low.contains("address") || low.contains("hostname") || low.contains("label"))
        {
            return ImportSourceFormat::TermiusCsv;
        }
    }

    ImportSourceFormat::OpenSshConfig
}

/// Parses an import payload using either an explicit format or `ImportSourceFormat::Auto`.
pub fn parse_import(
    format: ImportSourceFormat,
    input: &str,
    filename_hint: Option<&str>,
    vault_id: &str,
) -> Result<ImportSummary> {
    let resolved = if format == ImportSourceFormat::Auto {
        detect_format(input, filename_hint)
    } else {
        format
    };

    let mut summary = match resolved {
        ImportSourceFormat::Auto | ImportSourceFormat::OpenSshConfig => {
            parse_ssh_config(input, vault_id)
        }
        ImportSourceFormat::TermiusJson => parse_termius_json(input, vault_id)?,
        ImportSourceFormat::TermiusCsv => parse_termius_csv(input, vault_id),
        ImportSourceFormat::PuttySessions => parse_putty_sessions(input, vault_id),
        ImportSourceFormat::MobaXterm => parse_mobaxterm_sessions(input, vault_id),
        ImportSourceFormat::Tabby => parse_tabby_config(input, vault_id)?,
        ImportSourceFormat::SecureCrt => parse_securecrt(input, vault_id),
        ImportSourceFormat::RoyalTsx => parse_royal_tsx(input, vault_id)?,
        ImportSourceFormat::MRemoteNg => parse_mremoteng_xml(input, vault_id),
        ImportSourceFormat::Electerm => parse_electerm_json(input, vault_id)?,
        ImportSourceFormat::ITerm2 => parse_iterm2_profiles(input, vault_id)?,
        ImportSourceFormat::MicrosoftRdp => {
            let stem = filename_hint
                .and_then(|f| Path::new(f).file_stem())
                .and_then(|s| s.to_str())
                .unwrap_or("");
            parse_rdp_file(input, stem, vault_id)?
        }
    };
    summary.detected_format = Some(resolved);
    Ok(summary)
}

/// Convenience helper equivalent to `parse_import(ImportSourceFormat::Auto, ...)`.
pub fn parse_auto(
    input: &str,
    filename_hint: Option<&str>,
    vault_id: &str,
) -> Result<ImportSummary> {
    parse_import(ImportSourceFormat::Auto, input, filename_hint, vault_id)
}

/// Parses an OpenSSH `~/.ssh/config` document cleanly without executing external processes.
#[allow(clippy::too_many_lines)]
pub fn parse_ssh_config(input: &str, vault_id: &str) -> ImportSummary {
    let mut summary = ImportSummary {
        detected_format: Some(ImportSourceFormat::OpenSshConfig),
        ..ImportSummary::default()
    };
    let mut current: Option<Host> = None;
    let mut host_idx: usize = 0;

    let flush = |cur: &mut Option<Host>, out: &mut Vec<Host>| {
        if let Some(h) = cur.take()
            && !h.address.is_empty()
        {
            out.push(h);
        }
    };

    for raw_line in input.trim_start_matches('\u{feff}').lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let mut parts = line.splitn(2, |c: char| c.is_whitespace() || c == '=');
        let key = parts.next().unwrap_or("").trim().to_ascii_lowercase();
        let val = parts.next().unwrap_or("").trim().trim_matches('"').trim();
        if val.is_empty() {
            continue;
        }

        if key == "host" {
            flush(&mut current, &mut summary.hosts);
            let alias = val.split_whitespace().next().unwrap_or("");
            if alias.is_empty() || alias.contains('*') || alias.contains('?') {
                summary
                    .warnings
                    .push(format!("skipped wildcard Host block: {val}"));
                continue;
            }
            host_idx += 1;
            current = Some(Host {
                id: format!("imp-ssh-{}-{host_idx}", sanitize_id_part(alias)),
                vault_id: vault_id.to_owned(),
                group_id: Some("OpenSSH".to_owned()),
                label: alias.to_owned(),
                protocol: Protocol::Ssh,
                address: alias.to_owned(),
                port: Some(22),
                username: None,
                keychain_item_id: None,
                environment: infer_env_from_label(alias),
                safe_mode: None,
                ai_policy: None,
                jump_chain: Vec::new(),
                agent_forwarding: false,
                startup_snippet_id: None,
                pre_connect_hook: None,
                post_disconnect_hook: None,
                serial: None,
                rdp: None,
                keepalive_seconds: None,
                tags: vec!["imported:ssh-config".to_owned()],
                favorite: false,
                notes: None,
            });
            continue;
        }

        let Some(host) = current.as_mut() else {
            continue;
        };
        match key.as_str() {
            "hostname" => val.clone_into(&mut host.address),
            "user" => host.username = Some(val.to_owned()),
            "port" => {
                if let Ok(p) = val.parse::<u16>() {
                    host.port = Some(p);
                }
            }
            "forwardagent" => host.agent_forwarding = val.eq_ignore_ascii_case("yes"),
            "serveraliveinterval" => {
                if let Ok(sec) = val.parse::<u16>() {
                    host.keepalive_seconds = Some(sec);
                }
            }
            "proxyjump" => {
                for hop_str in val.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                    let (user, host_port) = match hop_str.split_once('@') {
                        Some((u, hp)) => (Some(u.to_owned()), hp),
                        None => (None, hop_str),
                    };
                    let (h_name, h_port) = match host_port.rsplit_once(':') {
                        Some((hn, hp)) => (hn, hp.parse::<u16>().unwrap_or(22)),
                        None => (host_port, 22),
                    };
                    host.jump_chain.push(JumpHop {
                        host_id: None,
                        hostname: h_name.to_owned(),
                        port: h_port,
                        username: user,
                    });
                }
            }
            "localforward" | "remoteforward" => {
                let dir = if key == "localforward" {
                    TunnelDirection::Local
                } else {
                    TunnelDirection::Remote
                };
                let toks: Vec<&str> = val.split_whitespace().collect();
                if toks.len() == 2 {
                    let (bind_addr, bind_port) = split_host_port(toks[0], "127.0.0.1");
                    let (target_host, target_port) = split_host_port(toks[1], "127.0.0.1");
                    if bind_port > 0 && target_port > 0 {
                        summary.tunnels.push(TunnelRule {
                            id: format!("imp-tun-{}", summary.tunnels.len() + 1),
                            vault_id: vault_id.to_owned(),
                            host_id: host.id.clone(),
                            label: format!("{} {}", host.label, toks[1]),
                            direction: dir,
                            bind_address: bind_addr,
                            bind_port,
                            target_host: Some(target_host),
                            target_port: Some(target_port),
                            auto_start: false,
                        });
                    }
                }
            }
            "dynamicforward" => {
                let (bind_addr, bind_port) = split_host_port(val, "127.0.0.1");
                if bind_port > 0 {
                    summary.tunnels.push(TunnelRule {
                        id: format!("imp-tun-{}", summary.tunnels.len() + 1),
                        vault_id: vault_id.to_owned(),
                        host_id: host.id.clone(),
                        label: format!("{} SOCKS5", host.label),
                        direction: TunnelDirection::DynamicSocks5,
                        bind_address: bind_addr,
                        bind_port,
                        target_host: None,
                        target_port: None,
                        auto_start: false,
                    });
                }
            }
            _ => {}
        }
    }

    flush(&mut current, &mut summary.hosts);
    summary
}

/// Parses a Termius-format JSON export (hosts, groups, tags, jump hosts, notes, and port forwardings).
#[allow(clippy::too_many_lines)]
pub fn parse_termius_json(input: &str, vault_id: &str) -> Result<ImportSummary> {
    let root: Value = serde_json::from_str(input.trim_start_matches('\u{feff}'))
        .map_err(|e| TermBaseError::invalid_input(format!("invalid Termius JSON export: {e}")))?;
    let mut summary = ImportSummary {
        detected_format: Some(ImportSourceFormat::TermiusJson),
        ..ImportSummary::default()
    };

    // Build optional group id -> label lookup map (`groups` array or object)
    let mut group_labels: HashMap<String, String> = HashMap::new();
    if let Some(groups_arr) = root.get("groups").and_then(Value::as_array) {
        for g in groups_arr {
            let id = g
                .get("id")
                .or_else(|| g.get("uuid"))
                .and_then(value_as_string_id);
            let name = g
                .get("label")
                .or_else(|| g.get("name"))
                .or_else(|| g.get("title"))
                .and_then(Value::as_str);
            if let (Some(id), Some(name)) = (id, name) {
                group_labels.insert(id, name.to_owned());
            }
        }
    } else if let Some(groups_obj) = root.get("groups").and_then(Value::as_object) {
        for (k, v) in groups_obj {
            if let Some(name) = v
                .as_str()
                .or_else(|| v.get("label").and_then(Value::as_str))
                .or_else(|| v.get("name").and_then(Value::as_str))
            {
                group_labels.insert(k.clone(), name.to_owned());
            }
        }
    }

    let items = root
        .get("hosts")
        .and_then(Value::as_array)
        .or_else(|| root.as_array())
        .ok_or_else(|| {
            TermBaseError::invalid_input("Termius JSON must be an array or object with `hosts`")
        })?;

    let mut source_id_to_termbase_id: HashMap<String, String> = HashMap::new();

    for (idx, item) in items.iter().enumerate() {
        let ssh_cfg = item.get("ssh_config");
        let Some(addr) = item
            .get("address")
            .or_else(|| item.get("hostname"))
            .or_else(|| item.get("ip"))
            .or_else(|| item.get("host"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            summary.warnings.push(format!(
                "skipped Termius host entry #{idx}: missing address"
            ));
            continue;
        };
        let label = item
            .get("label")
            .or_else(|| item.get("name"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(addr);
        let port = item
            .get("port")
            .or_else(|| ssh_cfg.and_then(|c| c.get("port")))
            .and_then(Value::as_u64)
            .and_then(|p| u16::try_from(p).ok())
            .filter(|&p| p > 0)
            .unwrap_or(22);
        let protocol = match item
            .get("protocol")
            .and_then(Value::as_str)
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("rdp") => Protocol::Rdp,
            Some("telnet") => Protocol::Telnet,
            Some("mosh") => Protocol::Mosh,
            Some("serial") => Protocol::Serial,
            _ if port == 3389 => Protocol::Rdp,
            _ => Protocol::Ssh,
        };
        let username = item
            .get("username")
            .or_else(|| item.get("user"))
            .or_else(|| ssh_cfg.and_then(|c| c.get("username")))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);

        let group_id = item
            .get("group")
            .or_else(|| item.get("group_id"))
            .and_then(value_as_string_id)
            .map(|g| group_labels.get(&g).cloned().unwrap_or(g))
            .or_else(|| {
                item.get("group")
                    .and_then(|g| g.get("label").or_else(|| g.get("name")))
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            })
            .or_else(|| Some("Termius".to_owned()));

        let mut tags: Vec<String> =
            item.get("tags")
                .and_then(Value::as_array)
                .map_or_default(|arr| {
                    arr.iter()
                        .filter_map(|t| {
                            t.as_str()
                                .or_else(|| t.get("label").and_then(Value::as_str))
                                .or_else(|| t.get("name").and_then(Value::as_str))
                        })
                        .map(str::to_owned)
                        .collect()
                });
        if !tags.iter().any(|t| t == "imported:termius") {
            tags.push("imported:termius".to_owned());
        }

        let agent_forwarding = item
            .get("agent_forwarding")
            .or_else(|| item.get("forward_agent"))
            .or_else(|| ssh_cfg.and_then(|c| c.get("agent_forwarding")))
            .and_then(Value::as_bool)
            .unwrap_or(false);

        let keepalive_seconds = item
            .get("keepalive_interval")
            .or_else(|| ssh_cfg.and_then(|c| c.get("keepalive_interval")))
            .and_then(Value::as_u64)
            .and_then(|v| u16::try_from(v).ok())
            .filter(|&v| v > 0);

        let mut jump_chain = Vec::new();
        if let Some(jh) = item
            .get("jump_host")
            .or_else(|| item.get("proxy_jump"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            jump_chain.push(JumpHop {
                host_id: None,
                hostname: jh.to_owned(),
                port: 22,
                username: None,
            });
        }

        let notes = item
            .get("notes")
            .or_else(|| item.get("comment"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);

        let tb_id = format!("imp-termius-{}-{}", sanitize_id_part(label), idx + 1);
        if let Some(src_id) = item
            .get("id")
            .or_else(|| item.get("uuid"))
            .and_then(value_as_string_id)
        {
            source_id_to_termbase_id.insert(src_id, tb_id.clone());
        }

        summary.hosts.push(Host {
            id: tb_id,
            vault_id: vault_id.to_owned(),
            group_id,
            label: label.to_owned(),
            protocol,
            address: addr.to_owned(),
            port: Some(port),
            username,
            keychain_item_id: None,
            environment: infer_env_from_label(label),
            safe_mode: None,
            ai_policy: None,
            jump_chain,
            agent_forwarding,
            startup_snippet_id: None,
            pre_connect_hook: None,
            post_disconnect_hook: None,
            serial: None,
            rdp: (protocol == Protocol::Rdp).then(RdpConfig::default),
            keepalive_seconds,
            tags,
            favorite: false,
            notes,
        });
    }

    // Parse optional top-level Termius `port_forwardings` or `tunnels` array
    if let Some(pfs) = root
        .get("port_forwardings")
        .or_else(|| root.get("tunnels"))
        .and_then(Value::as_array)
    {
        for (idx, pf) in pfs.iter().enumerate() {
            let pf_type = pf
                .get("type")
                .or_else(|| pf.get("direction"))
                .and_then(Value::as_str)
                .unwrap_or("local")
                .to_ascii_lowercase();
            let direction = match pf_type.as_str() {
                "remote" | "r" => TunnelDirection::Remote,
                "dynamic" | "socks" | "socks5" | "d" => TunnelDirection::DynamicSocks5,
                _ => TunnelDirection::Local,
            };
            let bind_port = pf
                .get("local_port")
                .or_else(|| pf.get("bind_port"))
                .and_then(Value::as_u64)
                .and_then(|p| u16::try_from(p).ok())
                .unwrap_or(0);
            if bind_port == 0 {
                continue;
            }
            let bind_address = pf
                .get("local_address")
                .or_else(|| pf.get("bind_address"))
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .unwrap_or("127.0.0.1")
                .to_owned();
            let target_host = pf
                .get("destination_address")
                .or_else(|| pf.get("target_host"))
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .map(str::to_owned);
            let target_port = pf
                .get("destination_port")
                .or_else(|| pf.get("target_port"))
                .and_then(Value::as_u64)
                .and_then(|p| u16::try_from(p).ok())
                .filter(|&p| p > 0);
            let host_id = pf
                .get("host_id")
                .or_else(|| pf.get("host"))
                .and_then(value_as_string_id)
                .and_then(|id| source_id_to_termbase_id.get(&id).cloned())
                .or_else(|| summary.hosts.first().map(|h| h.id.clone()))
                .unwrap_or_else(|| "imp-termius-1".to_owned());
            let label = pf
                .get("label")
                .or_else(|| pf.get("name"))
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .map_or_else(|| format!("Termius Tunnel #{}", idx + 1), str::to_owned);

            summary.tunnels.push(TunnelRule {
                id: format!("imp-termius-tun-{}", idx + 1),
                vault_id: vault_id.to_owned(),
                host_id,
                label,
                direction,
                bind_address,
                bind_port,
                target_host,
                target_port,
                auto_start: false,
            });
        }
    }

    Ok(summary)
}

/// Parses a Termius-format RFC 4180 CSV host export (`label,address,port,username,group,tags,protocol`).
#[allow(clippy::too_many_lines)]
pub fn parse_termius_csv(input: &str, vault_id: &str) -> ImportSummary {
    let mut summary = ImportSummary {
        detected_format: Some(ImportSourceFormat::TermiusCsv),
        ..ImportSummary::default()
    };
    let mut lines = input
        .trim_start_matches('\u{feff}')
        .lines()
        .filter(|l| !l.trim().is_empty());
    let Some(header_line) = lines.next() else {
        return summary;
    };
    let headers: Vec<String> = parse_csv_row(header_line)
        .into_iter()
        .map(|h| h.trim().to_ascii_lowercase())
        .collect();

    let col_idx = |names: &[&str]| -> Option<usize> {
        headers.iter().position(|h| names.iter().any(|n| h == n))
    };
    let label_i = col_idx(&["label", "name", "title"]);
    let addr_i = col_idx(&["address", "hostname", "ip", "host"]);
    let port_i = col_idx(&["port"]);
    let user_i = col_idx(&["username", "user"]);
    let group_i = col_idx(&["group", "groups", "folder"]);
    let tags_i = col_idx(&["tags", "tag"]);
    let proto_i = col_idx(&["protocol", "type"]);
    let notes_i = col_idx(&["notes", "comment", "description"]);

    for (idx, line) in lines.enumerate() {
        let cols = parse_csv_row(line);
        let Some(addr) = addr_i
            .and_then(|i| cols.get(i))
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let label = label_i
            .and_then(|i| cols.get(i))
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .unwrap_or(addr);
        let port = port_i
            .and_then(|i| cols.get(i))
            .and_then(|p| p.trim().parse::<u16>().ok())
            .filter(|&p| p > 0)
            .unwrap_or(22);
        let username = user_i
            .and_then(|i| cols.get(i))
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let group_id = group_i
            .and_then(|i| cols.get(i))
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .or_else(|| Some("Termius".to_owned()));

        let protocol = match proto_i
            .and_then(|i| cols.get(i))
            .map(|s| s.trim().to_ascii_lowercase())
            .as_deref()
        {
            Some("rdp") => Protocol::Rdp,
            Some("telnet") => Protocol::Telnet,
            Some("mosh") => Protocol::Mosh,
            Some("serial") => Protocol::Serial,
            _ if port == 3389 => Protocol::Rdp,
            _ => Protocol::Ssh,
        };

        let mut tags: Vec<String> = tags_i.and_then(|i| cols.get(i)).map_or_default(|raw| {
            raw.split([';', ',', '|'])
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect()
        });
        if !tags.iter().any(|t| t == "imported:termius-csv") {
            tags.push("imported:termius-csv".to_owned());
        }

        let notes = notes_i
            .and_then(|i| cols.get(i))
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(str::to_owned);

        summary.hosts.push(Host {
            id: format!("imp-csv-{}-{}", sanitize_id_part(label), idx + 1),
            vault_id: vault_id.to_owned(),
            group_id,
            label: label.to_owned(),
            protocol,
            address: addr.to_owned(),
            port: Some(port),
            username,
            keychain_item_id: None,
            environment: infer_env_from_label(label),
            safe_mode: None,
            ai_policy: None,
            jump_chain: Vec::new(),
            agent_forwarding: false,
            startup_snippet_id: None,
            pre_connect_hook: None,
            post_disconnect_hook: None,
            serial: None,
            rdp: (protocol == Protocol::Rdp).then(RdpConfig::default),
            keepalive_seconds: None,
            tags,
            favorite: false,
            notes,
        });
    }
    summary
}

/// Parses a standard Microsoft `.rdp` connection file into a TermBase `Protocol::Rdp` host.
pub fn parse_rdp_file(input: &str, label: &str, vault_id: &str) -> Result<ImportSummary> {
    let mut address = String::new();
    let mut port: u16 = 3389;
    let mut username: Option<String> = None;
    let mut rdp_cfg = RdpConfig::default();

    for line in input.trim_start_matches('\u{feff}').lines() {
        let mut parts = line.trim().splitn(3, ':');
        let Some(key) = parts.next() else { continue };
        let Some(_kind) = parts.next() else { continue };
        let Some(val) = parts.next() else { continue };
        let v = val.trim();
        match key.trim().to_ascii_lowercase().as_str() {
            "full address" => {
                if let Some((h, p_str)) = v.rsplit_once(':')
                    && let Ok(p) = p_str.parse::<u16>()
                {
                    h.trim_matches(['[', ']']).clone_into(&mut address);
                    port = p;
                } else {
                    v.clone_into(&mut address);
                }
            }
            "username" if !v.is_empty() => username = Some(v.to_owned()),
            "domain" if !v.is_empty() => rdp_cfg.domain = Some(v.to_owned()),
            "desktopwidth" => {
                if let Ok(w) = v.parse::<u16>() {
                    rdp_cfg.width = w;
                }
            }
            "desktopheight" => {
                if let Ok(h) = v.parse::<u16>() {
                    rdp_cfg.height = h;
                }
            }
            "enablecredsspsupport" => rdp_cfg.enable_nla = v != "0",
            "redirectclipboard" => rdp_cfg.clipboard_enabled = v != "0",
            _ => {}
        }
    }

    if address.is_empty() {
        return Err(TermBaseError::invalid_input(
            "RDP file is missing `full address:s:...`",
        ));
    }

    let mut summary = ImportSummary {
        detected_format: Some(ImportSourceFormat::MicrosoftRdp),
        ..ImportSummary::default()
    };
    let host_label = if label.trim().is_empty() {
        address.clone()
    } else {
        label.trim().to_owned()
    };
    summary.hosts.push(Host {
        id: format!("imp-rdp-{}", sanitize_id_part(&host_label)),
        vault_id: vault_id.to_owned(),
        group_id: Some("Remote Desktop".to_owned()),
        environment: infer_env_from_label(&host_label),
        label: host_label,
        protocol: Protocol::Rdp,
        address,
        port: Some(port),
        username,
        keychain_item_id: None,
        safe_mode: None,
        ai_policy: None,
        jump_chain: Vec::new(),
        agent_forwarding: false,
        startup_snippet_id: None,
        pre_connect_hook: None,
        post_disconnect_hook: None,
        serial: None,
        rdp: Some(rdp_cfg),
        keepalive_seconds: None,
        tags: vec!["imported:rdp".to_owned()],
        favorite: false,
        notes: None,
    });
    Ok(summary)
}

fn value_as_string_id(v: &Value) -> Option<String> {
    v.as_str()
        .map(str::to_owned)
        .or_else(|| v.as_i64().map(|n| n.to_string()))
        .or_else(|| v.as_u64().map(|n| n.to_string()))
}

fn parse_csv_row(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if in_quotes => {
                if chars.peek() == Some(&'"') {
                    let _ = chars.next();
                    cur.push('"');
                } else {
                    in_quotes = false;
                }
            }
            '"' if !in_quotes && cur.trim().is_empty() => {
                cur.clear();
                in_quotes = true;
            }
            ',' if !in_quotes => {
                fields.push(std::mem::take(&mut cur));
            }
            _ => cur.push(c),
        }
    }
    fields.push(cur);
    fields
}

fn split_host_port(raw: &str, default_host: &str) -> (String, u16) {
    if let Ok(port) = raw.parse::<u16>() {
        return (default_host.to_owned(), port);
    }
    if let Some((host, port_str)) = raw.rsplit_once(':')
        && let Ok(port) = port_str.parse::<u16>()
    {
        return (host.to_owned(), port);
    }
    (default_host.to_owned(), 0)
}

pub(crate) fn sanitize_id_part(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(32));
    for ch in raw.chars() {
        if out.len() >= 32 {
            break;
        }
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches('-');
    if trimmed.is_empty() {
        "host".to_owned()
    } else {
        trimmed.to_owned()
    }
}

pub(crate) fn infer_env_from_label(label: &str) -> EnvironmentTier {
    let low = label.to_ascii_lowercase();
    if low.contains("prod") || low.contains("prd") {
        EnvironmentTier::Production
    } else if low.contains("stag") || low.contains("stg") {
        EnvironmentTier::Staging
    } else if low.contains("local") || low.contains("dev") {
        EnvironmentTier::Local
    } else {
        EnvironmentTier::Default
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_openssh_config_with_proxyjump_and_forwards() {
        let cfg = r"
Host *
    ServerAliveInterval 60

Host prod-api-01
    HostName 10.0.4.12
    User deploy
    Port 2222
    ProxyJump ops@bastion-sg:22
    LocalForward 127.0.0.1:5432 db.internal:5432
    DynamicForward 1080
";
        let res = parse_auto(cfg, Some("config"), "personal").unwrap();
        assert_eq!(res.detected_format, Some(ImportSourceFormat::OpenSshConfig));
        assert_eq!(res.hosts.len(), 1);
        assert_eq!(res.hosts[0].label, "prod-api-01");
        assert_eq!(res.hosts[0].address, "10.0.4.12");
        assert_eq!(res.hosts[0].port, Some(2222));
        assert_eq!(res.hosts[0].environment, EnvironmentTier::Production);
        assert_eq!(res.hosts[0].jump_chain.len(), 1);
        assert_eq!(res.hosts[0].jump_chain[0].hostname, "bastion-sg");
        assert_eq!(res.tunnels.len(), 2);
        assert_eq!(res.tunnels[0].direction, TunnelDirection::Local);
        assert_eq!(res.tunnels[1].direction, TunnelDirection::DynamicSocks5);
    }

    #[test]
    fn parses_termius_json_with_groups_tunnels_and_quoted_csv() {
        let json = r#"{
            "groups": [{"id": "g1", "label": "Singapore Prod"}],
            "hosts": [{
                "id": "h1",
                "label": "prod-sg-api",
                "address": "159.65.13.32",
                "port": 2222,
                "username": "ops",
                "group": "g1",
                "agent_forwarding": true,
                "jump_host": "bastion.pixelhaven.mv",
                "tags": ["web", {"label": "tier-1"}],
                "notes": "Primary API node"
            }],
            "port_forwardings": [{
                "label": "Postgres Tunnel",
                "type": "local",
                "host_id": "h1",
                "local_port": 15432,
                "destination_address": "127.0.0.1",
                "destination_port": 5432
            }]
        }"#;
        let j = parse_auto(json, Some("termius-export.json"), "org-1").unwrap();
        assert_eq!(j.detected_format, Some(ImportSourceFormat::TermiusJson));
        assert_eq!(j.hosts.len(), 1);
        assert_eq!(j.hosts[0].group_id.as_deref(), Some("Singapore Prod"));
        assert_eq!(j.hosts[0].environment, EnvironmentTier::Production);
        assert!(j.hosts[0].agent_forwarding);
        assert_eq!(j.hosts[0].jump_chain.len(), 1);
        assert_eq!(j.tunnels.len(), 1);
        assert_eq!(j.tunnels[0].host_id, j.hosts[0].id);

        let csv = "label,address,port,username,group,tags\n\"prod-db, primary\",10.0.4.20,22,postgres,\"Core DB\",\"db;critical\"\n";
        let c = parse_auto(csv, Some("hosts.csv"), "org-1").unwrap();
        assert_eq!(c.detected_format, Some(ImportSourceFormat::TermiusCsv));
        assert_eq!(c.hosts.len(), 1);
        assert_eq!(c.hosts[0].label, "prod-db, primary");
        assert_eq!(c.hosts[0].group_id.as_deref(), Some("Core DB"));
        assert!(c.hosts[0].tags.iter().any(|t| t == "critical"));
    }

    #[test]
    fn parses_putty_reg_with_hex_ports_and_forwards() {
        let reg = r#"Windows Registry Editor Version 5.00

[HKEY_CURRENT_USER\Software\SimonTatham\PuTTY\Sessions\Default%20Settings]
"HostName"=""

[HKEY_CURRENT_USER\Software\SimonTatham\PuTTY\Sessions\Prod%20Edge%2001]
"HostName"="deploy@10.20.0.5"
"PortNumber"=dword:000008ae
"Protocol"="ssh"
"AgentFwd"=dword:00000001
"PortForwardings"="L5432=127.0.0.1:5432,D1080"

[HKEY_CURRENT_USER\Software\SimonTatham\PuTTY\Sessions\Cisco%20Console]
"Protocol"="serial"
"SerialLine"="COM4"
"SerialSpeed"=dword:0001c200
"#;
        let res = parse_auto(reg, Some("putty-sessions.reg"), "personal").unwrap();
        assert_eq!(res.detected_format, Some(ImportSourceFormat::PuttySessions));
        assert_eq!(res.hosts.len(), 2);
        assert_eq!(res.hosts[0].label, "Prod Edge 01");
        assert_eq!(res.hosts[0].address, "10.20.0.5");
        assert_eq!(res.hosts[0].username.as_deref(), Some("deploy"));
        assert_eq!(res.hosts[0].port, Some(2222));
        assert!(res.hosts[0].agent_forwarding);
        assert_eq!(res.tunnels.len(), 2);
        assert_eq!(res.hosts[1].protocol, Protocol::Serial);
        assert_eq!(res.hosts[1].address, "COM4");
        assert_eq!(res.hosts[1].serial.as_ref().unwrap().baud_rate, 115_200);
    }

    #[test]
    fn parses_mobaxterm_mxtsessions() {
        let mxt = r"
[Bookmarks]
SubRep=
ImgNum=42
[Bookmarks_1]
SubRep=Production\Singapore
ImgNum=41
prod-k8s=#109#0%10.10.1.5%2222%ubuntu%0%-1%
win-prod-dc=#91#4%10.10.2.9%3389%Administrator%0%-1%
switch-uart=#131#8%COM3%115200%%0%-1%
";
        let res = parse_auto(mxt, Some("team.mxtsessions"), "org-1").unwrap();
        assert_eq!(res.detected_format, Some(ImportSourceFormat::MobaXterm));
        assert_eq!(res.hosts.len(), 3);
        assert_eq!(
            res.hosts[0].group_id.as_deref(),
            Some("Production / Singapore")
        );
        assert_eq!(res.hosts[0].protocol, Protocol::Ssh);
        assert_eq!(res.hosts[0].port, Some(2222));
        assert_eq!(res.hosts[1].protocol, Protocol::Rdp);
        assert_eq!(res.hosts[1].port, Some(3389));
        assert_eq!(res.hosts[2].protocol, Protocol::Serial);
        assert_eq!(res.hosts[2].serial.as_ref().unwrap().baud_rate, 115_200);
    }

    #[test]
    fn parses_tabby_yaml_and_json() {
        let yaml = r"
groups:
  - id: grp-prod
    name: Production Fleet
profiles:
  - type: ssh
    name: prod-worker-01
    group: grp-prod
    options:
      host: 10.5.0.10
      port: 2200
      user: sre
      agentForward: true
      jumpHost: bastion.internal
  - type: serial
    name: Router Console
    options:
      port: /dev/ttyUSB0
      baudrate: 9600
";
        let res = parse_auto(yaml, Some("config.yaml"), "personal").unwrap();
        assert_eq!(res.detected_format, Some(ImportSourceFormat::Tabby));
        assert_eq!(res.hosts.len(), 2);
        assert_eq!(res.hosts[0].group_id.as_deref(), Some("Production Fleet"));
        assert_eq!(res.hosts[0].port, Some(2200));
        assert!(res.hosts[0].agent_forwarding);
        assert_eq!(res.hosts[0].jump_chain.len(), 1);
        assert_eq!(res.hosts[1].protocol, Protocol::Serial);
        assert_eq!(res.hosts[1].address, "/dev/ttyUSB0");
        assert_eq!(res.hosts[1].serial.as_ref().unwrap().baud_rate, 9600);
    }

    #[test]
    fn parses_securecrt_xml_and_ini() {
        let xml = r#"<VanDyke version="3.0">
  <key name="Sessions">
    <key name="Prod">
      <key name="prod-edge-sg">
        <string name="Hostname">198.51.100.10</string>
        <string name="Username">ops</string>
        <string name="Protocol Name">SSH2</string>
        <dword name="[SSH2] Port">2222</dword>
      </key>
    </key>
  </key>
</VanDyke>"#;
        let res = parse_auto(xml, Some("SecureCRT.xml"), "personal").unwrap();
        assert_eq!(res.detected_format, Some(ImportSourceFormat::SecureCrt));
        assert_eq!(res.hosts.len(), 1);
        assert_eq!(res.hosts[0].group_id.as_deref(), Some("Prod"));
        assert_eq!(res.hosts[0].port, Some(2222));

        let ini = "S:\"Hostname\"=10.8.8.8\nS:\"Username\"=netops\nS:\"Protocol Name\"=SSH2\nD:\"[SSH2] Port\"=00000016\n";
        let res_ini = parse_auto(ini, Some("core-router.ini"), "personal").unwrap();
        assert_eq!(res_ini.detected_format, Some(ImportSourceFormat::SecureCrt));
        assert_eq!(res_ini.hosts.len(), 1);
        assert_eq!(res_ini.hosts[0].port, Some(22));
    }

    #[test]
    fn parses_royal_tsx_xml_and_json() {
        let rtsx = r#"<RoyalDocument>
  <RoyalFolder Name="Cloud">
    <RoyalObject Type="RoyalSSHConnection">
      <Name>staging-app</Name>
      <URI>10.9.1.5</URI>
      <Port>22</Port>
      <Username>deploy</Username>
    </RoyalObject>
    <RoyalObject Type="RoyalRDSConnection">
      <Name>win-jump</Name>
      <URI>10.9.1.9</URI>
      <RDPPort>3389</RDPPort>
      <Username>Administrator</Username>
    </RoyalObject>
  </RoyalFolder>
</RoyalDocument>"#;
        let res = parse_auto(rtsx, Some("infra.rtsx"), "org-1").unwrap();
        assert_eq!(res.detected_format, Some(ImportSourceFormat::RoyalTsx));
        assert_eq!(res.hosts.len(), 2);
        assert_eq!(res.hosts[0].group_id.as_deref(), Some("Cloud"));
        assert_eq!(res.hosts[0].protocol, Protocol::Ssh);
        assert_eq!(res.hosts[1].protocol, Protocol::Rdp);
    }

    #[test]
    fn parses_mremoteng_electerm_iterm2_and_rdp() {
        let mremote = r#"<mrng:Connections xmlns:mrng="http://mremoteng.org">
  <Node Name="Windows Prod" Type="Container">
    <Node Name="prod-ad-01" Type="Connection" Protocol="RDP" Hostname="10.4.0.9" Port="3389" Username="admin" Domain="CORP" />
    <Node Name="prod-linux-01" Type="Connection" Protocol="SSH2" Hostname="10.4.0.10" Port="22" Username="ubuntu"></Node>
  </Node>
</mrng:Connections>"#;
        let mr = parse_auto(mremote, Some("confCons.xml"), "org-1").unwrap();
        assert_eq!(mr.detected_format, Some(ImportSourceFormat::MRemoteNg));
        assert_eq!(mr.hosts.len(), 2);
        assert_eq!(mr.hosts[0].group_id.as_deref(), Some("Windows Prod"));
        assert_eq!(
            mr.hosts[0].rdp.as_ref().unwrap().domain.as_deref(),
            Some("CORP")
        );
        assert_eq!(mr.hosts[1].group_id.as_deref(), Some("Windows Prod"));

        let electerm = r#"{
            "bookmarkGroups": [{"id": "g1", "title": "Infra", "bookmarkIds": ["b1"]}],
            "bookmarks": [{"id": "b1", "title": "edge-01", "host": "192.0.2.15", "port": 22, "username": "root", "type": "ssh"}]
        }"#;
        let el = parse_auto(electerm, Some("electerm-bookmarks.json"), "personal").unwrap();
        assert_eq!(el.detected_format, Some(ImportSourceFormat::Electerm));
        assert_eq!(el.hosts.len(), 1);
        assert_eq!(el.hosts[0].group_id.as_deref(), Some("Infra"));

        let iterm = r#"{
            "Profiles": [
                {"Name": "prod-k8s", "Command": "ssh -p 2222 ops@198.51.100.7", "Tags": ["K8s"]},
                {"Name": "Local Zsh", "Command": "/bin/zsh", "Tags": ["Local"]}
            ]
        }"#;
        let it = parse_auto(iterm, Some("profiles.json"), "personal").unwrap();
        assert_eq!(it.detected_format, Some(ImportSourceFormat::ITerm2));
        assert_eq!(it.hosts.len(), 1);
        assert_eq!(it.hosts[0].port, Some(2222));
        assert_eq!(it.hosts[0].username.as_deref(), Some("ops"));

        let rdp = "full address:s:win-app.internal:3390\nusername:s:Administrator\ndomain:s:CORP\ndesktopwidth:i:1920\ndesktopheight:i:1080\nenablecredsspsupport:i:1\n";
        let parsed = parse_auto(rdp, Some("Win App.rdp"), "personal").unwrap();
        assert_eq!(
            parsed.detected_format,
            Some(ImportSourceFormat::MicrosoftRdp)
        );
        assert_eq!(parsed.hosts.len(), 1);
        assert_eq!(parsed.hosts[0].protocol, Protocol::Rdp);
        assert_eq!(parsed.hosts[0].port, Some(3390));
        assert_eq!(parsed.hosts[0].rdp.as_ref().unwrap().width, 1920);
        assert_eq!(
            parsed.hosts[0].rdp.as_ref().unwrap().domain.as_deref(),
            Some("CORP")
        );
    }

    #[test]
    fn supported_importers_catalog_includes_all_competitors() {
        let catalog = supported_importers();
        assert!(catalog.len() >= 12);
        assert!(catalog.iter().any(|d| d.id == "ssh-config"));
        assert!(catalog.iter().any(|d| d.id == "putty"));
        assert!(catalog.iter().any(|d| d.id == "mobaxterm"));
        assert!(catalog.iter().any(|d| d.id == "tabby"));
        assert!(catalog.iter().any(|d| d.id == "securecrt"));
        assert!(catalog.iter().any(|d| d.id == "royaltsx"));
        assert!(catalog.iter().any(|d| d.id == "mremoteng"));
        assert!(catalog.iter().any(|d| d.id == "electerm"));
        assert!(catalog.iter().any(|d| d.id == "iterm2"));
        assert!(catalog.iter().any(|d| d.id == "json"));
        assert!(catalog.iter().any(|d| d.id == "csv"));
    }
}
