//! Clean-room importers for OpenSSH `~/.ssh/config`, Termius JSON/CSV exports, and PuTTY sessions.

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use serde_json::Value;
use tb_core::{
    EnvironmentTier, Host, JumpHop, Protocol, Result, TermBaseError, TunnelDirection, TunnelRule,
};

/// Supported external import formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ImportSourceFormat {
    /// OpenSSH `~/.ssh/config` (with `Host`, `HostName`, `User`, `Port`, `ProxyJump`, forwards).
    OpenSshConfig,
    /// Termius JSON export.
    TermiusJson,
    /// Termius CSV export.
    TermiusCsv,
    /// PuTTY saved sessions (`.reg` / INI key-value format).
    PuttySessions,
}

/// Summary of a dry-run or committed host & tunnel import operation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportSummary {
    /// Parsed candidate hosts.
    pub hosts: Vec<Host>,
    /// Parsed port-forwarding rules (`LocalForward`, `RemoteForward`, `DynamicForward`).
    pub tunnels: Vec<TunnelRule>,
    /// Non-fatal warnings encountered during parsing.
    pub warnings: Vec<String>,
}

/// Parses an OpenSSH `~/.ssh/config` document cleanly without executing external processes.
#[allow(clippy::too_many_lines)]
pub fn parse_ssh_config(input: &str, vault_id: &str) -> ImportSummary {
    let mut summary = ImportSummary::default();
    let mut current: Option<Host> = None;
    let mut host_idx: usize = 0;

    let flush = |cur: &mut Option<Host>, out: &mut Vec<Host>| {
        if let Some(h) = cur.take()
            && !h.address.is_empty()
        {
            out.push(h);
        }
    };

    for raw_line in input.lines() {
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
                id: format!("imp-ssh-{host_idx}"),
                vault_id: vault_id.to_owned(),
                group_id: None,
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

/// Parses a Termius-format JSON host export into clean-room TermBase `Host` records.
pub fn parse_termius_json(input: &str, vault_id: &str) -> Result<ImportSummary> {
    let root: Value = serde_json::from_str(input)
        .map_err(|e| TermBaseError::invalid_input(format!("invalid Termius JSON export: {e}")))?;
    let mut summary = ImportSummary::default();

    let items = root
        .get("hosts")
        .and_then(Value::as_array)
        .or_else(|| root.as_array())
        .ok_or_else(|| {
            TermBaseError::invalid_input("Termius JSON must be an array or object with `hosts`")
        })?;

    for (idx, item) in items.iter().enumerate() {
        let Some(addr) = item
            .get("address")
            .or_else(|| item.get("hostname"))
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
        else {
            summary
                .warnings
                .push(format!("skipped host entry #{idx}: missing address"));
            continue;
        };
        let label = item
            .get("label")
            .or_else(|| item.get("name"))
            .and_then(Value::as_str)
            .unwrap_or(addr);
        let port = item
            .get("port")
            .and_then(Value::as_u64)
            .and_then(|p| u16::try_from(p).ok())
            .unwrap_or(22);
        let protocol = match item.get("protocol").and_then(Value::as_str) {
            Some(s) if s.eq_ignore_ascii_case("rdp") => Protocol::Rdp,
            Some(s) if s.eq_ignore_ascii_case("telnet") => Protocol::Telnet,
            Some(s) if s.eq_ignore_ascii_case("mosh") => Protocol::Mosh,
            _ if port == 3389 => Protocol::Rdp,
            _ => Protocol::Ssh,
        };
        let username = item
            .get("username")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let tags = item
            .get("tags")
            .and_then(Value::as_array)
            .map_or_default(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            });

        summary.hosts.push(Host {
            id: format!("imp-termius-{}", idx + 1),
            vault_id: vault_id.to_owned(),
            group_id: item.get("group").and_then(Value::as_str).map(str::to_owned),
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
            rdp: (protocol == Protocol::Rdp).then(tb_core::RdpConfig::default),
            keepalive_seconds: None,
            tags,
            favorite: false,
            notes: None,
        });
    }
    Ok(summary)
}

/// Parses a Termius-format CSV host export (`label,address,port,username,tags`).
pub fn parse_termius_csv(input: &str, vault_id: &str) -> ImportSummary {
    let mut summary = ImportSummary::default();
    let mut lines = input.lines().filter(|l| !l.trim().is_empty());
    let Some(header_line) = lines.next() else {
        return summary;
    };
    let headers: Vec<String> = header_line
        .split(',')
        .map(|h| h.trim().trim_matches('"').to_ascii_lowercase())
        .collect();

    let col_idx = |names: &[&str]| -> Option<usize> {
        headers.iter().position(|h| names.iter().any(|n| h == n))
    };
    let label_i = col_idx(&["label", "name"]);
    let addr_i = col_idx(&["address", "hostname", "ip"]);
    let port_i = col_idx(&["port"]);
    let user_i = col_idx(&["username", "user"]);

    for (idx, line) in lines.enumerate() {
        let cols: Vec<&str> = line
            .split(',')
            .map(|c| c.trim().trim_matches('"'))
            .collect();
        let Some(addr) = addr_i
            .and_then(|i| cols.get(i).copied())
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let label = label_i
            .and_then(|i| cols.get(i).copied())
            .filter(|s| !s.is_empty())
            .unwrap_or(addr);
        let port = port_i
            .and_then(|i| cols.get(i).copied())
            .and_then(|p| p.parse::<u16>().ok())
            .unwrap_or(22);
        let username = user_i
            .and_then(|i| cols.get(i).copied())
            .filter(|s| !s.is_empty())
            .map(str::to_owned);

        let protocol = if port == 3389 {
            Protocol::Rdp
        } else {
            Protocol::Ssh
        };
        summary.hosts.push(Host {
            id: format!("imp-csv-{}", idx + 1),
            vault_id: vault_id.to_owned(),
            group_id: None,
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
            rdp: (protocol == Protocol::Rdp).then(tb_core::RdpConfig::default),
            keepalive_seconds: None,
            tags: vec!["imported:csv".to_owned()],
            favorite: false,
            notes: None,
        });
    }
    summary
}

/// Parses a standard Microsoft `.rdp` connection file into a TermBase `Protocol::Rdp` host.
pub fn parse_rdp_file(input: &str, label: &str, vault_id: &str) -> Result<ImportSummary> {
    let mut address = String::new();
    let mut port: u16 = 3389;
    let mut username: Option<String> = None;
    let mut rdp_cfg = tb_core::RdpConfig::default();

    for line in input.lines() {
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

    let mut summary = ImportSummary::default();
    let host_label = if label.trim().is_empty() {
        address.clone()
    } else {
        label.trim().to_owned()
    };
    summary.hosts.push(Host {
        id: format!(
            "imp-rdp-{}",
            host_label.to_ascii_lowercase().replace(' ', "-")
        ),
        vault_id: vault_id.to_owned(),
        group_id: None,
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

fn infer_env_from_label(label: &str) -> EnvironmentTier {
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
        let res = parse_ssh_config(cfg, "personal");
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
    fn parses_termius_json_and_csv() {
        let json = r#"{"hosts":[{"label":"staging-web","address":"159.65.13.32","port":22,"username":"ops","tags":["web"]}]}"#;
        let j = parse_termius_json(json, "org-1").unwrap();
        assert_eq!(j.hosts.len(), 1);
        assert_eq!(j.hosts[0].environment, EnvironmentTier::Staging);

        let csv = "label,address,port,username\nprod-db,10.0.4.20,22,postgres\n";
        let c = parse_termius_csv(csv, "org-1");
        assert_eq!(c.hosts.len(), 1);
        assert_eq!(c.hosts[0].environment, EnvironmentTier::Production);
    }

    #[test]
    fn parses_windows_rdp_file_and_detects_port_3389() {
        let rdp = "full address:s:win-app.internal:3390\nusername:s:Administrator\ndomain:s:CORP\ndesktopwidth:i:1920\ndesktopheight:i:1080\nenablecredsspsupport:i:1\n";
        let parsed = parse_rdp_file(rdp, "Win App", "personal").unwrap();
        assert_eq!(parsed.hosts.len(), 1);
        assert_eq!(parsed.hosts[0].protocol, Protocol::Rdp);
        assert_eq!(parsed.hosts[0].port, Some(3390));
        assert_eq!(parsed.hosts[0].rdp.as_ref().unwrap().width, 1920);
        assert_eq!(
            parsed.hosts[0].rdp.as_ref().unwrap().domain.as_deref(),
            Some("CORP")
        );

        let csv = "label,address,port,username\nwin-dc,10.0.4.30,3389,admin\n";
        let c = parse_termius_csv(csv, "org-1");
        assert_eq!(c.hosts[0].protocol, Protocol::Rdp);
    }
}
