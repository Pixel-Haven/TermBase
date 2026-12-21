//! Clean-room parsers for popular terminal, SSH, and RDP client export formats:
//! PuTTY, MobaXterm, Tabby, SecureCRT, Royal TSX/TS, mRemoteNG, Electerm, and iTerm2.

use std::collections::HashMap;

use serde_json::Value;
use tb_core::{
    Host, JumpHop, Protocol, RdpConfig, Result, SerialConfig, TermBaseError, TunnelDirection,
    TunnelRule,
};

use crate::{ImportSourceFormat, ImportSummary, infer_env_from_label, sanitize_id_part};

/// Helper constructing a clean-room `Host` with sensible defaults.
#[allow(clippy::too_many_arguments)]
pub(crate) fn make_imported_host(
    id_prefix: &str,
    idx: usize,
    vault_id: &str,
    group_id: Option<String>,
    label: &str,
    protocol: Protocol,
    address: &str,
    port: Option<u16>,
    username: Option<String>,
    tag: &str,
) -> Host {
    let clean_addr = address.trim();
    let clean_label = if label.trim().is_empty() {
        clean_addr.to_owned()
    } else {
        label.trim().to_owned()
    };
    let slug = sanitize_id_part(&clean_label);
    let rdp = (protocol == Protocol::Rdp).then(RdpConfig::default);
    let serial = (protocol == Protocol::Serial).then(|| SerialConfig {
        device_path: clean_addr.to_owned(),
        ..SerialConfig::default()
    });
    Host {
        id: format!("imp-{id_prefix}-{slug}-{idx}"),
        vault_id: vault_id.to_owned(),
        group_id: group_id.filter(|g| !g.trim().is_empty()),
        environment: infer_env_from_label(&clean_label),
        label: clean_label,
        protocol,
        address: clean_addr.to_owned(),
        port: port.or_else(|| protocol.default_port()),
        username: username.filter(|u| !u.trim().is_empty()),
        keychain_item_id: None,
        safe_mode: None,
        ai_policy: None,
        jump_chain: Vec::new(),
        agent_forwarding: false,
        startup_snippet_id: None,
        pre_connect_hook: None,
        post_disconnect_hook: None,
        serial,
        rdp,
        keepalive_seconds: None,
        tags: vec![tag.to_owned()],
        favorite: false,
        notes: None,
    }
}

/// Parses PuTTY saved sessions from Windows `.reg` exports or Unix `~/.putty/sessions/*` INI text.
#[allow(clippy::too_many_lines)]
pub fn parse_putty_sessions(input: &str, vault_id: &str) -> ImportSummary {
    #[derive(Default)]
    struct PuttyEntry {
        name: String,
        host: String,
        port: Option<u16>,
        user: Option<String>,
        proto: String,
        agent_fwd: bool,
        serial_line: Option<String>,
        serial_speed: Option<u32>,
        forwards: String,
    }

    let mut summary = ImportSummary {
        detected_format: Some(ImportSourceFormat::PuttySessions),
        ..ImportSummary::default()
    };

    let mut entries: Vec<PuttyEntry> = Vec::new();
    let mut current: Option<PuttyEntry> = None;

    let flush = |cur: &mut Option<PuttyEntry>, out: &mut Vec<PuttyEntry>| {
        if let Some(e) = cur.take() {
            out.push(e);
        }
    };

    let cleaned_input = input.trim_start_matches('\u{feff}');
    for raw_line in cleaned_input.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            flush(&mut current, &mut entries);
            let header = &line[1..line.len() - 1];
            let session_raw = header
                .rsplit_once("\\Sessions\\")
                .map_or(header, |(_, tail)| tail);
            if session_raw.eq_ignore_ascii_case("Default%20Settings")
                || session_raw.eq_ignore_ascii_case("Default Settings")
                || session_raw.eq_ignore_ascii_case("Sessions")
                || session_raw.contains("\\PuTTY")
            {
                continue;
            }
            let decoded = percent_decode(session_raw);
            current = Some(PuttyEntry {
                name: decoded,
                ..PuttyEntry::default()
            });
            continue;
        }

        // Support standalone single-session Unix `~/.putty/sessions/<name>` key=value file without `[header]`
        if current.is_none() && line.contains('=') && !line.starts_with("Windows Registry Editor") {
            current = Some(PuttyEntry {
                name: String::new(),
                ..PuttyEntry::default()
            });
        }

        let Some(entry) = current.as_mut() else {
            continue;
        };
        let Some((k_raw, v_raw)) = line.split_once('=') else {
            continue;
        };
        let key = k_raw.trim().trim_matches('"').to_ascii_lowercase();
        let val = unescape_reg_value(v_raw.trim());

        match key.as_str() {
            "hostname" => {
                if let Some((u, h)) = val.split_once('@') {
                    if entry.user.is_none() && !u.trim().is_empty() {
                        entry.user = Some(u.trim().to_owned());
                    }
                    h.trim().clone_into(&mut entry.host);
                } else {
                    entry.host = val;
                }
            }
            "username" if !val.is_empty() => entry.user = Some(val),
            "portnumber" => entry.port = parse_reg_or_dec_u16(&val),
            "protocol" => entry.proto = val.to_ascii_lowercase(),
            "agentfwd" => entry.agent_fwd = parse_reg_or_dec_u32(&val).unwrap_or(0) != 0,
            "serialline" if !val.is_empty() => entry.serial_line = Some(val),
            "serialspeed" => entry.serial_speed = parse_reg_or_dec_u32(&val),
            "portforwardings" if !val.is_empty() => entry.forwards = val,
            _ => {}
        }
    }
    flush(&mut current, &mut entries);

    for (idx, e) in entries.into_iter().enumerate() {
        let protocol = match e.proto.as_str() {
            "telnet" | "raw" | "rlogin" => Protocol::Telnet,
            "serial" => Protocol::Serial,
            _ => Protocol::Ssh,
        };
        let address = if protocol == Protocol::Serial {
            e.serial_line.clone().unwrap_or_else(|| e.host.clone())
        } else {
            e.host.clone()
        };
        if address.trim().is_empty() {
            continue;
        }
        let label = if e.name.trim().is_empty() {
            address.clone()
        } else {
            e.name.clone()
        };
        let mut host = make_imported_host(
            "putty",
            idx + 1,
            vault_id,
            Some("PuTTY".to_owned()),
            &label,
            protocol,
            &address,
            e.port,
            e.user,
            "imported:putty",
        );
        host.agent_forwarding = e.agent_fwd;
        if let Some(serial) = host.serial.as_mut()
            && let Some(baud) = e.serial_speed
        {
            serial.baud_rate = baud;
        }

        // Parse PuTTY PortForwardings syntax: `L5432=127.0.0.1:5432,R8080=localhost:80,D1080`
        if !e.forwards.is_empty() {
            for spec in e
                .forwards
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                if let Some(rest) = spec.strip_prefix('D') {
                    let (bind_addr, bind_port) = split_bind_port(rest);
                    if bind_port > 0 {
                        summary.tunnels.push(TunnelRule {
                            id: format!("imp-putty-tun-{}", summary.tunnels.len() + 1),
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
                } else if let Some((lhs, rhs)) = spec.split_once('=') {
                    let dir = if lhs.starts_with('R') {
                        TunnelDirection::Remote
                    } else if lhs.starts_with('L') {
                        TunnelDirection::Local
                    } else {
                        continue;
                    };
                    let (bind_addr, bind_port) = split_bind_port(&lhs[1..]);
                    let (target_host, target_port) = split_bind_port(rhs);
                    if bind_port > 0 && target_port > 0 {
                        summary.tunnels.push(TunnelRule {
                            id: format!("imp-putty-tun-{}", summary.tunnels.len() + 1),
                            vault_id: vault_id.to_owned(),
                            host_id: host.id.clone(),
                            label: format!("{} {rhs}", host.label),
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
        }

        summary.hosts.push(host);
    }

    summary
}

/// Parses MobaXterm `.mxtsessions` bookmark files (SSH, Telnet, RDP, and Serial sessions).
pub fn parse_mobaxterm_sessions(input: &str, vault_id: &str) -> ImportSummary {
    let mut summary = ImportSummary {
        detected_format: Some(ImportSourceFormat::MobaXterm),
        ..ImportSummary::default()
    };
    let mut current_group: Option<String> = None;
    let mut idx: usize = 0;

    for raw_line in input.trim_start_matches('\u{feff}').lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with(';') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            current_group = None;
            continue;
        }
        let Some((lhs, rhs)) = line.split_once('=') else {
            continue;
        };
        let key = lhs.trim();
        if key.eq_ignore_ascii_case("SubRep") {
            let folder = rhs.trim().replace('\\', " / ");
            current_group = (!folder.is_empty()).then_some(folder);
            continue;
        }
        if key.eq_ignore_ascii_case("ImgNum") {
            continue;
        }
        // MobaXterm session lines start with `#<icon>#<proto_code>%...`
        let val = rhs.trim();
        if !val.starts_with('#') {
            continue;
        }
        let mut hash_parts = val.splitn(3, '#');
        let _empty = hash_parts.next();
        let _icon = hash_parts.next();
        let Some(rest) = hash_parts.next() else {
            continue;
        };
        let fields: Vec<&str> = rest.split('%').collect();
        let Some(proto_code) = fields.first().copied() else {
            continue;
        };
        let address = fields.get(1).copied().unwrap_or("").trim();
        if address.is_empty() {
            continue;
        }
        let (protocol, default_port, port_idx, user_idx) = match proto_code {
            "0" => (Protocol::Ssh, 22_u16, 2_usize, 3_usize),
            "1" => (Protocol::Telnet, 23_u16, 2_usize, 3_usize),
            "4" => (Protocol::Rdp, 3389_u16, 2_usize, 3_usize),
            "8" => (Protocol::Serial, 0_u16, 2_usize, 3_usize),
            _ => {
                summary.warnings.push(format!(
                    "skipped unsupported MobaXterm session `{key}` (type {proto_code})"
                ));
                continue;
            }
        };
        let port = if protocol == Protocol::Serial {
            None
        } else {
            fields
                .get(port_idx)
                .and_then(|p| p.trim().parse::<u16>().ok())
                .filter(|&p| p > 0)
                .or(Some(default_port))
        };
        let username = fields
            .get(user_idx)
            .map(|u| u.trim().to_owned())
            .filter(|u| !u.is_empty());

        idx += 1;
        let mut host = make_imported_host(
            "moba",
            idx,
            vault_id,
            current_group
                .clone()
                .or_else(|| Some("MobaXterm".to_owned())),
            key,
            protocol,
            address,
            port,
            username,
            "imported:mobaxterm",
        );
        if let Some(serial) = host.serial.as_mut()
            && let Some(baud) = fields.get(2).and_then(|b| b.trim().parse::<u32>().ok())
        {
            serial.baud_rate = baud;
        }
        summary.hosts.push(host);
    }

    summary
}

/// Parses Tabby (`config.yaml` or JSON export) SSH, Serial, and Telnet profiles.
#[allow(clippy::too_many_lines)]
pub fn parse_tabby_config(input: &str, vault_id: &str) -> Result<ImportSummary> {
    let trimmed = input.trim_start_matches('\u{feff}').trim();
    if trimmed.starts_with('{') || trimmed.starts_with('[') {
        return parse_tabby_json(trimmed, vault_id);
    }
    Ok(parse_tabby_yaml(trimmed, vault_id))
}

fn parse_tabby_json(input: &str, vault_id: &str) -> Result<ImportSummary> {
    let root: Value = serde_json::from_str(input)
        .map_err(|e| TermBaseError::invalid_input(format!("invalid Tabby JSON config: {e}")))?;
    let mut summary = ImportSummary {
        detected_format: Some(ImportSourceFormat::Tabby),
        ..ImportSummary::default()
    };
    let groups_map = build_id_name_map(root.get("groups"));
    let profiles = root
        .get("profiles")
        .and_then(Value::as_array)
        .or_else(|| root.as_array())
        .ok_or_else(|| TermBaseError::invalid_input("Tabby JSON missing `profiles` array"))?;

    for (idx, p) in profiles.iter().enumerate() {
        let ptype = p
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_ascii_lowercase();
        let protocol = match ptype.as_str() {
            "ssh" => Protocol::Ssh,
            "serial" => Protocol::Serial,
            "telnet" => Protocol::Telnet,
            "rdp" => Protocol::Rdp,
            _ => continue,
        };
        let opts = p.get("options").unwrap_or(p);
        let addr = opts
            .get("host")
            .or_else(|| opts.get("port").filter(|_| protocol == Protocol::Serial))
            .or_else(|| opts.get("address"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        if addr.is_empty() {
            continue;
        }
        let label = p
            .get("name")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(addr);
        let group = p
            .get("group")
            .and_then(Value::as_str)
            .map(|g| groups_map.get(g).cloned().unwrap_or_else(|| g.to_owned()));
        let port = if protocol == Protocol::Serial {
            None
        } else {
            opts.get("port")
                .and_then(Value::as_u64)
                .and_then(|v| u16::try_from(v).ok())
        };
        let user = opts
            .get("user")
            .or_else(|| opts.get("username"))
            .and_then(Value::as_str)
            .map(str::to_owned);

        let mut host = make_imported_host(
            "tabby",
            idx + 1,
            vault_id,
            group.or_else(|| Some("Tabby".to_owned())),
            label,
            protocol,
            addr,
            port,
            user,
            "imported:tabby",
        );
        host.agent_forwarding = opts
            .get("agentForward")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if let Some(serial) = host.serial.as_mut()
            && let Some(baud) = opts
                .get("baudrate")
                .and_then(Value::as_u64)
                .and_then(|b| u32::try_from(b).ok())
        {
            serial.baud_rate = baud;
        }
        summary.hosts.push(host);
    }
    Ok(summary)
}

#[derive(Default)]
struct TabbyYamlProfile {
    ptype: String,
    name: String,
    group: String,
    host: String,
    port: Option<u16>,
    user: String,
    baud: Option<u32>,
    serial_port: String,
    agent_fwd: bool,
    jump_host: String,
}

impl TabbyYamlProfile {
    fn apply_field(&mut self, key: &str, val: String, in_options: bool) {
        match key.to_ascii_lowercase().as_str() {
            "type" if !in_options => self.ptype = val,
            "name" if !in_options => self.name = val,
            "group" if !in_options => self.group = val,
            "host" | "address" => self.host = val,
            "port" => {
                if let Ok(p) = val.parse::<u16>() {
                    self.port = Some(p);
                } else if !val.is_empty() {
                    self.serial_port = val;
                }
            }
            "user" | "username" => self.user = val,
            "baudrate" => self.baud = val.parse::<u32>().ok(),
            "agentforward" => {
                self.agent_fwd = val.eq_ignore_ascii_case("true") || val == "1";
            }
            "jumphost" => self.jump_host = val,
            _ => {}
        }
    }
}

#[allow(clippy::too_many_lines)]
fn parse_tabby_yaml(input: &str, vault_id: &str) -> ImportSummary {
    let mut summary = ImportSummary {
        detected_format: Some(ImportSourceFormat::Tabby),
        ..ImportSummary::default()
    };

    let mut groups: HashMap<String, String> = HashMap::new();
    let mut profiles: Vec<TabbyYamlProfile> = Vec::new();
    let mut section = "";
    let mut cur_profile: Option<TabbyYamlProfile> = None;
    let mut cur_group_id = String::new();
    let mut cur_group_name = String::new();
    let mut in_options = false;

    let flush_group = |id: &mut String, name: &mut String, map: &mut HashMap<String, String>| {
        if !id.is_empty() && !name.is_empty() {
            map.insert(id.clone(), name.clone());
        }
        id.clear();
        name.clear();
    };
    let flush_profile = |cur: &mut Option<TabbyYamlProfile>, out: &mut Vec<TabbyYamlProfile>| {
        if let Some(p) = cur.take() {
            out.push(p);
        }
    };

    for raw_line in input.lines() {
        let stripped = raw_line.trim_end();
        let trimmed = stripped.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = stripped.len() - stripped.trim_start().len();
        if indent == 0 {
            flush_profile(&mut cur_profile, &mut profiles);
            flush_group(&mut cur_group_id, &mut cur_group_name, &mut groups);
            in_options = false;
            if trimmed.starts_with("profiles:") {
                section = "profiles";
            } else if trimmed.starts_with("groups:") {
                section = "groups";
            } else {
                section = "";
            }
            continue;
        }

        if section == "groups" {
            let item_line = if let Some(rest) = trimmed.strip_prefix("- ") {
                flush_group(&mut cur_group_id, &mut cur_group_name, &mut groups);
                rest.trim()
            } else {
                trimmed
            };
            if let Some((k, v)) = split_yaml_kv(item_line) {
                match k {
                    "id" => cur_group_id = v,
                    "name" => cur_group_name = v,
                    _ => {}
                }
            }
            continue;
        }

        if section != "profiles" {
            continue;
        }

        if indent <= 2 && trimmed.starts_with("- ") {
            flush_profile(&mut cur_profile, &mut profiles);
            in_options = false;
            let mut prof = TabbyYamlProfile::default();
            if let Some((k, v)) = split_yaml_kv(trimmed.trim_start_matches("- ").trim()) {
                prof.apply_field(k, v, false);
            }
            cur_profile = Some(prof);
            continue;
        }

        let Some(prof) = cur_profile.as_mut() else {
            continue;
        };
        if trimmed == "options:" {
            in_options = true;
            continue;
        }
        if indent <= 4 && !trimmed.starts_with('-') && trimmed.ends_with(':') {
            in_options = false;
            continue;
        }
        if let Some((k, v)) = split_yaml_kv(trimmed) {
            prof.apply_field(k, v, in_options);
        }
    }
    flush_profile(&mut cur_profile, &mut profiles);
    flush_group(&mut cur_group_id, &mut cur_group_name, &mut groups);

    for (idx, p) in profiles.into_iter().enumerate() {
        let protocol = match p.ptype.to_ascii_lowercase().as_str() {
            "ssh" => Protocol::Ssh,
            "serial" => Protocol::Serial,
            "telnet" => Protocol::Telnet,
            "rdp" => Protocol::Rdp,
            _ => continue,
        };
        let address = if protocol == Protocol::Serial {
            if p.serial_port.is_empty() {
                p.host
            } else {
                p.serial_port
            }
        } else {
            p.host
        };
        if address.trim().is_empty() {
            continue;
        }
        let group = if p.group.is_empty() {
            Some("Tabby".to_owned())
        } else {
            Some(groups.get(&p.group).cloned().unwrap_or(p.group))
        };
        let mut host = make_imported_host(
            "tabby",
            idx + 1,
            vault_id,
            group,
            &p.name,
            protocol,
            &address,
            p.port,
            (!p.user.is_empty()).then_some(p.user),
            "imported:tabby",
        );
        host.agent_forwarding = p.agent_fwd;
        if let Some(serial) = host.serial.as_mut()
            && let Some(baud) = p.baud
        {
            serial.baud_rate = baud;
        }
        if !p.jump_host.is_empty() {
            host.jump_chain.push(JumpHop {
                host_id: None,
                hostname: p.jump_host,
                port: 22,
                username: None,
            });
        }
        summary.hosts.push(host);
    }

    summary
}

fn split_yaml_kv(line: &str) -> Option<(&str, String)> {
    let (k, v) = line.split_once(':')?;
    let key = k.trim();
    if key.is_empty() {
        return None;
    }
    let val_raw = v.trim();
    let unquoted = if (val_raw.starts_with('\'') && val_raw.ends_with('\'') && val_raw.len() >= 2)
        || (val_raw.starts_with('"') && val_raw.ends_with('"') && val_raw.len() >= 2)
    {
        val_raw[1..val_raw.len() - 1].to_owned()
    } else {
        val_raw
            .split(" #")
            .next()
            .unwrap_or(val_raw)
            .trim()
            .to_owned()
    };
    Some((key, unquoted))
}

/// Parses SecureCRT XML exports (`SecureCRT.xml`) or standalone `.ini` session files.
#[allow(clippy::too_many_lines)]
pub fn parse_securecrt(input: &str, vault_id: &str) -> ImportSummary {
    let mut summary = ImportSummary {
        detected_format: Some(ImportSourceFormat::SecureCrt),
        ..ImportSummary::default()
    };
    let trimmed = input.trim_start_matches('\u{feff}');
    if trimmed.contains("<VanDyke")
        || trimmed.contains("<key name=\"Sessions\"")
        || trimmed.contains("<dword")
        || trimmed.contains("<string")
    {
        parse_securecrt_xml(trimmed, vault_id, &mut summary);
        return summary;
    }

    // Standalone SecureCRT `.ini` session file (`S:"Hostname"=...`, `D:"[SSH2] Port"=00000016`)
    let mut hostname = String::new();
    let mut username = Option::<String>::None;
    let mut port = Option::<u16>::None;
    let mut proto_name = String::new();
    let mut serial_port = String::new();
    let mut baud = Option::<u32>::None;

    for raw in trimmed.lines() {
        let line = raw.trim();
        let Some((lhs, rhs)) = line.split_once('=') else {
            continue;
        };
        let v = rhs.trim();
        let k = lhs.trim();
        if k.eq_ignore_ascii_case("S:\"Hostname\"") {
            v.clone_into(&mut hostname);
        } else if k.eq_ignore_ascii_case("S:\"Username\"") && !v.is_empty() {
            username = Some(v.to_owned());
        } else if k.eq_ignore_ascii_case("S:\"Protocol Name\"") {
            v.clone_into(&mut proto_name);
        } else if k.eq_ignore_ascii_case("D:\"[SSH2] Port\"")
            || k.eq_ignore_ascii_case("D:\"[SSH1] Port\"")
            || k.eq_ignore_ascii_case("D:\"Port\"")
        {
            port = u16::from_str_radix(v.trim_start_matches("0x"), 16)
                .ok()
                .or_else(|| v.parse::<u16>().ok());
        } else if k.eq_ignore_ascii_case("S:\"Port\"") && !v.is_empty() {
            v.clone_into(&mut serial_port);
        } else if k.eq_ignore_ascii_case("D:\"Baud Rate\"") {
            baud = u32::from_str_radix(v.trim_start_matches("0x"), 16)
                .ok()
                .or_else(|| v.parse::<u32>().ok());
        }
    }

    let protocol = map_securecrt_protocol(&proto_name);
    let address = if protocol == Protocol::Serial {
        if serial_port.is_empty() {
            hostname
        } else {
            serial_port
        }
    } else {
        hostname
    };
    if !address.is_empty() {
        let mut host = make_imported_host(
            "securecrt",
            1,
            vault_id,
            Some("SecureCRT".to_owned()),
            &address,
            protocol,
            &address,
            port,
            username,
            "imported:securecrt",
        );
        if let Some(serial) = host.serial.as_mut()
            && let Some(b) = baud
        {
            serial.baud_rate = b;
        }
        summary.hosts.push(host);
    }
    summary
}

#[allow(clippy::too_many_lines)]
fn parse_securecrt_xml(xml: &str, vault_id: &str, summary: &mut ImportSummary) {
    struct CrtFrame {
        name: String,
        hostname: String,
        username: Option<String>,
        port: Option<u16>,
        proto: String,
        serial_port: String,
        baud: Option<u32>,
    }

    fn apply_crt_string(top: &mut CrtFrame, name: &str, val: &str) {
        match name {
            "Hostname" => val.clone_into(&mut top.hostname),
            "Username" => top.username = Some(val.to_owned()),
            "Protocol Name" => val.clone_into(&mut top.proto),
            "Port" => val.clone_into(&mut top.serial_port),
            _ => {}
        }
    }

    fn apply_crt_dword(top: &mut CrtFrame, name: &str, val: &str) {
        if name == "[SSH2] Port" || name == "[SSH1] Port" || name == "Port" {
            top.port = val
                .parse::<u16>()
                .ok()
                .or_else(|| u16::from_str_radix(val.trim_start_matches("0x"), 16).ok());
        } else if name == "Baud Rate" {
            top.baud = val
                .parse::<u32>()
                .ok()
                .or_else(|| u32::from_str_radix(val.trim_start_matches("0x"), 16).ok());
        }
    }

    let mut stack: Vec<CrtFrame> = Vec::new();
    let mut in_sessions = false;
    let mut host_idx: usize = 0;

    for token in tokenize_xml(xml) {
        match token {
            XmlToken::Open {
                tag,
                attrs,
                self_closing,
            } => {
                if tag.eq_ignore_ascii_case("key") {
                    let name = xml_attr(&attrs, "name").unwrap_or_default();
                    if name.eq_ignore_ascii_case("Sessions") {
                        in_sessions = true;
                    }
                    if !self_closing {
                        stack.push(CrtFrame {
                            name,
                            hostname: String::new(),
                            username: None,
                            port: None,
                            proto: String::new(),
                            serial_port: String::new(),
                            baud: None,
                        });
                    }
                } else if in_sessions && let Some(top) = stack.last_mut() {
                    if tag.eq_ignore_ascii_case("string") {
                        let attr_name = xml_attr(&attrs, "name").unwrap_or_default();
                        let val = xml_attr(&attrs, "value").unwrap_or_default();
                        if !val.is_empty() {
                            apply_crt_string(top, &attr_name, &val);
                        }
                    } else if tag.eq_ignore_ascii_case("dword") {
                        let attr_name = xml_attr(&attrs, "name").unwrap_or_default();
                        let val = xml_attr(&attrs, "value").unwrap_or_default();
                        if !val.is_empty() {
                            apply_crt_dword(top, &attr_name, &val);
                        }
                    }
                }
            }
            XmlToken::Text { tag, attrs, text } => {
                if in_sessions && let Some(top) = stack.last_mut() {
                    let attr_name = xml_attr(&attrs, "name").unwrap_or_default();
                    let val = text.trim();
                    if tag.eq_ignore_ascii_case("string") && !val.is_empty() {
                        apply_crt_string(top, &attr_name, val);
                    } else if tag.eq_ignore_ascii_case("dword") && !val.is_empty() {
                        apply_crt_dword(top, &attr_name, val);
                    }
                }
            }
            XmlToken::Close { tag } => {
                if tag.eq_ignore_ascii_case("key")
                    && let Some(frame) = stack.pop()
                {
                    if frame.name.eq_ignore_ascii_case("Sessions") {
                        in_sessions = false;
                        continue;
                    }
                    if !in_sessions || frame.name.eq_ignore_ascii_case("Default") {
                        continue;
                    }
                    let protocol = map_securecrt_protocol(&frame.proto);
                    let address = if protocol == Protocol::Serial {
                        if frame.serial_port.is_empty() {
                            frame.hostname
                        } else {
                            frame.serial_port
                        }
                    } else {
                        frame.hostname
                    };
                    if address.trim().is_empty() {
                        continue;
                    }
                    let group_parts: Vec<&str> = stack
                        .iter()
                        .skip_while(|f| !f.name.eq_ignore_ascii_case("Sessions"))
                        .skip(1)
                        .map(|f| f.name.as_str())
                        .collect();
                    let group = if group_parts.is_empty() {
                        Some("SecureCRT".to_owned())
                    } else {
                        Some(group_parts.join(" / "))
                    };
                    host_idx += 1;
                    let mut host = make_imported_host(
                        "securecrt",
                        host_idx,
                        vault_id,
                        group,
                        &frame.name,
                        protocol,
                        &address,
                        frame.port,
                        frame.username,
                        "imported:securecrt",
                    );
                    if let Some(serial) = host.serial.as_mut()
                        && let Some(b) = frame.baud
                    {
                        serial.baud_rate = b;
                    }
                    summary.hosts.push(host);
                }
            }
        }
    }
}

fn map_securecrt_protocol(raw: &str) -> Protocol {
    match raw.trim().to_ascii_lowercase().as_str() {
        "telnet" | "telnet/ssl" | "raw" | "rlogin" => Protocol::Telnet,
        "serial" => Protocol::Serial,
        "rdp" => Protocol::Rdp,
        _ => Protocol::Ssh,
    }
}

/// Parses Royal TSX / Royal TS (`.rtsx` XML or JSON) connection exports (SSH, Terminal, RDP).
#[allow(clippy::too_many_lines)]
pub fn parse_royal_tsx(input: &str, vault_id: &str) -> Result<ImportSummary> {
    let trimmed = input.trim_start_matches('\u{feff}').trim();
    if trimmed.starts_with('{') || trimmed.starts_with('[') {
        return parse_royal_json(trimmed, vault_id);
    }
    Ok(parse_royal_xml(trimmed, vault_id))
}

#[allow(clippy::too_many_lines)]
fn parse_royal_json(input: &str, vault_id: &str) -> Result<ImportSummary> {
    fn walk(
        node: &Value,
        group: Option<&str>,
        vault_id: &str,
        idx: &mut usize,
        summary: &mut ImportSummary,
    ) {
        if let Some(arr) = node.as_array() {
            for item in arr {
                walk(item, group, vault_id, idx, summary);
            }
            return;
        }
        let Some(obj) = node.as_object() else {
            return;
        };
        let obj_type = obj
            .get("Type")
            .or_else(|| obj.get("type"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let name = obj
            .get("Name")
            .or_else(|| obj.get("name"))
            .and_then(Value::as_str)
            .unwrap_or("");

        if obj_type.eq_ignore_ascii_case("Folder") || obj_type.eq_ignore_ascii_case("RoyalFolder") {
            let next_group = match (group, name.is_empty()) {
                (Some(g), false) => Some(format!("{g} / {name}")),
                (None, false) => Some(name.to_owned()),
                (Some(g), true) => Some(g.to_owned()),
                (None, true) => None,
            };
            if let Some(children) = obj.get("Objects").or_else(|| obj.get("objects")) {
                walk(children, next_group.as_deref(), vault_id, idx, summary);
            }
            return;
        }

        if let Some(children) = obj.get("Objects").or_else(|| obj.get("objects")) {
            walk(children, group, vault_id, idx, summary);
        }

        let uri = obj
            .get("URI")
            .or_else(|| obj.get("ComputerName"))
            .or_else(|| obj.get("Host"))
            .or_else(|| obj.get("uri"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        if uri.is_empty() {
            return;
        }

        let protocol = match obj_type.to_ascii_lowercase().as_str() {
            s if s.contains("rds") || s.contains("rdp") || s.contains("remotedesktop") => {
                Protocol::Rdp
            }
            s if s.contains("telnet") => Protocol::Telnet,
            s if s.contains("serial") => Protocol::Serial,
            _ => Protocol::Ssh,
        };
        let port = obj
            .get("Port")
            .or_else(|| obj.get("RDPPort"))
            .or_else(|| obj.get("port"))
            .and_then(Value::as_u64)
            .and_then(|p| u16::try_from(p).ok())
            .filter(|&p| p > 0);
        let user = obj
            .get("Username")
            .or_else(|| obj.get("CustomUserName"))
            .or_else(|| obj.get("username"))
            .and_then(Value::as_str)
            .map(str::to_owned);

        *idx += 1;
        let mut host = make_imported_host(
            "royal",
            *idx,
            vault_id,
            group
                .map(str::to_owned)
                .or_else(|| Some("Royal TSX".to_owned())),
            name,
            protocol,
            uri,
            port,
            user,
            "imported:royaltsx",
        );
        host.notes = obj
            .get("Description")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned);
        summary.hosts.push(host);
    }

    let root: Value = serde_json::from_str(input)
        .map_err(|e| TermBaseError::invalid_input(format!("invalid Royal TSX JSON: {e}")))?;
    let mut summary = ImportSummary {
        detected_format: Some(ImportSourceFormat::RoyalTsx),
        ..ImportSummary::default()
    };
    let mut idx: usize = 0;

    walk(&root, None, vault_id, &mut idx, &mut summary);
    Ok(summary)
}

#[allow(clippy::too_many_lines)]
fn parse_royal_xml(xml: &str, vault_id: &str) -> ImportSummary {
    #[derive(Default)]
    struct RoyalObj {
        obj_type: String,
        name: String,
        uri: String,
        port: Option<u16>,
        user: Option<String>,
        notes: Option<String>,
    }

    enum RoyalFrame {
        Folder(String),
        Obj(RoyalObj),
    }

    let mut summary = ImportSummary {
        detected_format: Some(ImportSourceFormat::RoyalTsx),
        ..ImportSummary::default()
    };

    let mut stack: Vec<RoyalFrame> = Vec::new();
    let mut idx: usize = 0;

    for tok in tokenize_xml(xml) {
        match tok {
            XmlToken::Open {
                tag,
                attrs,
                self_closing,
            } => {
                if self_closing {
                    continue;
                }
                if tag.eq_ignore_ascii_case("RoyalFolder") {
                    let n = xml_attr(&attrs, "Name").unwrap_or_default();
                    stack.push(RoyalFrame::Folder(n));
                } else if tag.eq_ignore_ascii_case("RoyalObject")
                    || tag.eq_ignore_ascii_case("Object")
                {
                    let t = xml_attr(&attrs, "Type").unwrap_or_default();
                    if t.eq_ignore_ascii_case("RoyalFolder") || t.eq_ignore_ascii_case("Folder") {
                        let n = xml_attr(&attrs, "Name").unwrap_or_default();
                        stack.push(RoyalFrame::Folder(n));
                    } else {
                        stack.push(RoyalFrame::Obj(RoyalObj {
                            obj_type: t,
                            ..RoyalObj::default()
                        }));
                    }
                }
            }
            XmlToken::Text { tag, text, .. } => {
                let v = text.trim();
                if v.is_empty() {
                    continue;
                }
                match stack.last_mut() {
                    Some(RoyalFrame::Obj(obj)) => match tag.to_ascii_lowercase().as_str() {
                        "type" if obj.obj_type.is_empty() => v.clone_into(&mut obj.obj_type),
                        "name" => v.clone_into(&mut obj.name),
                        "uri" | "computername" => v.clone_into(&mut obj.uri),
                        "port" | "rdpport" => obj.port = v.parse::<u16>().ok().filter(|&p| p > 0),
                        "username" | "customusername" => obj.user = Some(v.to_owned()),
                        "description" => obj.notes = Some(v.to_owned()),
                        _ => {}
                    },
                    Some(RoyalFrame::Folder(name))
                        if tag.eq_ignore_ascii_case("Name") && name.is_empty() =>
                    {
                        v.clone_into(name);
                    }
                    _ => {}
                }
            }
            XmlToken::Close { tag } => {
                if tag.eq_ignore_ascii_case("RoyalFolder")
                    || tag.eq_ignore_ascii_case("RoyalObject")
                    || tag.eq_ignore_ascii_case("Object")
                {
                    let Some(frame) = stack.pop() else {
                        continue;
                    };
                    if let RoyalFrame::Obj(obj) = frame {
                        if obj.uri.is_empty() {
                            continue;
                        }
                        let low = obj.obj_type.to_ascii_lowercase();
                        let protocol = if low.contains("rds") || low.contains("rdp") {
                            Protocol::Rdp
                        } else if low.contains("telnet") {
                            Protocol::Telnet
                        } else if low.contains("serial") {
                            Protocol::Serial
                        } else {
                            Protocol::Ssh
                        };
                        let group_path: Vec<&str> = stack
                            .iter()
                            .filter_map(|f| match f {
                                RoyalFrame::Folder(n) if !n.is_empty() => Some(n.as_str()),
                                _ => None,
                            })
                            .collect();
                        let group = if group_path.is_empty() {
                            Some("Royal TSX".to_owned())
                        } else {
                            Some(group_path.join(" / "))
                        };
                        idx += 1;
                        let mut host = make_imported_host(
                            "royal",
                            idx,
                            vault_id,
                            group,
                            &obj.name,
                            protocol,
                            &obj.uri,
                            obj.port,
                            obj.user,
                            "imported:royaltsx",
                        );
                        host.notes = obj.notes;
                        summary.hosts.push(host);
                    }
                }
            }
        }
    }

    summary
}

/// Parses mRemoteNG `confCons.xml` connection exports (SSH, RDP with Domain, Telnet).
pub fn parse_mremoteng_xml(input: &str, vault_id: &str) -> ImportSummary {
    let mut summary = ImportSummary {
        detected_format: Some(ImportSourceFormat::MRemoteNg),
        ..ImportSummary::default()
    };
    let mut containers: Vec<String> = Vec::new();
    let mut node_is_container: Vec<bool> = Vec::new();
    let mut idx: usize = 0;

    for tok in tokenize_xml(input.trim_start_matches('\u{feff}')) {
        match tok {
            XmlToken::Open {
                tag,
                attrs,
                self_closing,
            } => {
                if !tag.eq_ignore_ascii_case("Node") {
                    continue;
                }
                let node_type = xml_attr(&attrs, "Type").unwrap_or_default();
                let name = xml_attr(&attrs, "Name").unwrap_or_default();
                if node_type.eq_ignore_ascii_case("Container") {
                    if !self_closing {
                        containers.push(name);
                        node_is_container.push(true);
                    }
                    continue;
                }
                if !self_closing {
                    node_is_container.push(false);
                }
                let hostname = xml_attr(&attrs, "Hostname").unwrap_or_default();
                if hostname.trim().is_empty() {
                    continue;
                }
                let proto_raw = xml_attr(&attrs, "Protocol").unwrap_or_default();
                let protocol = match proto_raw.to_ascii_lowercase().as_str() {
                    "rdp" => Protocol::Rdp,
                    "telnet" | "raw" | "rlogin" => Protocol::Telnet,
                    "ssh1" | "ssh2" | "ssh" | "" => Protocol::Ssh,
                    other => {
                        summary.warnings.push(format!(
                            "skipped mRemoteNG host `{name}` with unsupported protocol `{other}`"
                        ));
                        continue;
                    }
                };
                let port = xml_attr(&attrs, "Port")
                    .and_then(|p| p.parse::<u16>().ok())
                    .filter(|&p| p > 0);
                let username = xml_attr(&attrs, "Username").filter(|s| !s.is_empty());
                let domain = xml_attr(&attrs, "Domain").filter(|s| !s.is_empty());
                let descr = xml_attr(&attrs, "Descr").filter(|s| !s.is_empty());
                let group = if containers.is_empty() {
                    Some("mRemoteNG".to_owned())
                } else {
                    Some(containers.join(" / "))
                };

                idx += 1;
                let mut host = make_imported_host(
                    "mremoteng",
                    idx,
                    vault_id,
                    group,
                    &name,
                    protocol,
                    &hostname,
                    port,
                    username,
                    "imported:mremoteng",
                );
                if let Some(rdp) = host.rdp.as_mut() {
                    rdp.domain = domain;
                }
                host.notes = descr;
                summary.hosts.push(host);
            }
            XmlToken::Close { tag } => {
                if tag.eq_ignore_ascii_case("Node") && node_is_container.pop() == Some(true) {
                    let _ = containers.pop();
                }
            }
            XmlToken::Text { .. } => {}
        }
    }

    summary
}

/// Parses Electerm `electerm-bookmarks.json` exports (SSH, RDP, Telnet, Serial).
#[allow(clippy::too_many_lines)]
pub fn parse_electerm_json(input: &str, vault_id: &str) -> Result<ImportSummary> {
    let root: Value = serde_json::from_str(input.trim_start_matches('\u{feff}'))
        .map_err(|e| TermBaseError::invalid_input(format!("invalid Electerm JSON export: {e}")))?;
    let mut summary = ImportSummary {
        detected_format: Some(ImportSourceFormat::Electerm),
        ..ImportSummary::default()
    };

    // Map bookmark ID -> folder title from `bookmarkGroups`
    let mut bookmark_group: HashMap<String, String> = HashMap::new();
    if let Some(groups) = root.get("bookmarkGroups").and_then(Value::as_array) {
        for g in groups {
            let title = g
                .get("title")
                .or_else(|| g.get("name"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            if title.is_empty() {
                continue;
            }
            if let Some(ids) = g.get("bookmarkIds").and_then(Value::as_array) {
                for id in ids.iter().filter_map(Value::as_str) {
                    bookmark_group.insert(id.to_owned(), title.to_owned());
                }
            }
        }
    }

    let bookmarks = root
        .get("bookmarks")
        .and_then(Value::as_array)
        .or_else(|| root.as_array())
        .ok_or_else(|| {
            TermBaseError::invalid_input("Electerm JSON must contain a `bookmarks` array")
        })?;

    for (idx, bm) in bookmarks.iter().enumerate() {
        let raw_type = bm
            .get("type")
            .or_else(|| bm.get("protocol"))
            .and_then(Value::as_str)
            .unwrap_or("ssh")
            .to_ascii_lowercase();
        let protocol = match raw_type.as_str() {
            "rdp" => Protocol::Rdp,
            "telnet" => Protocol::Telnet,
            "serial" => Protocol::Serial,
            "local" => Protocol::LocalPty,
            _ => Protocol::Ssh,
        };
        let address = bm
            .get("host")
            .or_else(|| bm.get("path").filter(|_| protocol == Protocol::Serial))
            .or_else(|| bm.get("address"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        if address.is_empty() && protocol != Protocol::LocalPty {
            continue;
        }
        let label = bm
            .get("title")
            .or_else(|| bm.get("name"))
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(address);
        let port = bm
            .get("port")
            .and_then(Value::as_u64)
            .and_then(|p| u16::try_from(p).ok())
            .filter(|&p| p > 0);
        let username = bm
            .get("username")
            .or_else(|| bm.get("user"))
            .and_then(Value::as_str)
            .map(str::to_owned);
        let group = bm
            .get("id")
            .and_then(Value::as_str)
            .and_then(|id| bookmark_group.get(id).cloned())
            .or_else(|| Some("Electerm".to_owned()));

        let mut host = make_imported_host(
            "electerm",
            idx + 1,
            vault_id,
            group,
            label,
            protocol,
            if address.is_empty() {
                "localhost"
            } else {
                address
            },
            port,
            username,
            "imported:electerm",
        );
        host.notes = bm
            .get("description")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned);
        summary.hosts.push(host);
    }
    Ok(summary)
}

/// Parses iTerm2 Dynamic Profiles JSON (`{"Profiles": [...]}`) by extracting SSH/Mosh/Telnet commands.
pub fn parse_iterm2_profiles(input: &str, vault_id: &str) -> Result<ImportSummary> {
    let root: Value = serde_json::from_str(input.trim_start_matches('\u{feff}'))
        .map_err(|e| TermBaseError::invalid_input(format!("invalid iTerm2 Profiles JSON: {e}")))?;
    let mut summary = ImportSummary {
        detected_format: Some(ImportSourceFormat::ITerm2),
        ..ImportSummary::default()
    };

    let profiles = root
        .get("Profiles")
        .and_then(Value::as_array)
        .or_else(|| root.as_array())
        .ok_or_else(|| {
            TermBaseError::invalid_input("iTerm2 JSON must contain a `Profiles` array")
        })?;

    for (idx, prof) in profiles.iter().enumerate() {
        let cmd = prof
            .get("Command")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let name = prof
            .get("Name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let Some((protocol, address, port, username)) = parse_cli_connection_command(cmd) else {
            continue;
        };
        let tags: Vec<String> = prof
            .get("Tags")
            .and_then(Value::as_array)
            .map_or_default(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            });
        let group = tags.first().cloned().or_else(|| Some("iTerm2".to_owned()));
        let mut host = make_imported_host(
            "iterm2",
            idx + 1,
            vault_id,
            group,
            name,
            protocol,
            &address,
            port,
            username,
            "imported:iterm2",
        );
        for t in tags {
            if !host.tags.contains(&t) {
                host.tags.push(t);
            }
        }
        summary.hosts.push(host);
    }

    Ok(summary)
}

fn parse_cli_connection_command(
    cmd: &str,
) -> Option<(Protocol, String, Option<u16>, Option<String>)> {
    let tokens: Vec<&str> = cmd.split_whitespace().collect();
    let bin = tokens.first()?.rsplit('/').next()?;
    let protocol = match bin {
        "ssh" => Protocol::Ssh,
        "mosh" => Protocol::Mosh,
        "telnet" => Protocol::Telnet,
        _ => return None,
    };
    let mut port: Option<u16> = None;
    let mut user: Option<String> = None;
    let mut target: Option<String> = None;
    let mut i = 1;
    while i < tokens.len() {
        match tokens[i] {
            "-p" => {
                if let Some(p) = tokens.get(i + 1).and_then(|s| s.parse::<u16>().ok()) {
                    port = Some(p);
                }
                i += 2;
            }
            "-l" => {
                if let Some(u) = tokens.get(i + 1) {
                    user = Some((*u).to_owned());
                }
                i += 2;
            }
            "-i" | "-F" | "-J" | "-o" | "-L" | "-R" | "-D" => {
                i += 2;
            }
            flag if flag.starts_with('-') => {
                i += 1;
            }
            positional => {
                if target.is_none() {
                    target = Some(positional.to_owned());
                } else if protocol == Protocol::Telnet && port.is_none() {
                    port = positional.parse::<u16>().ok();
                }
                i += 1;
            }
        }
    }
    let raw_target = target?;
    let (parsed_user, host_part) = match raw_target.split_once('@') {
        Some((u, h)) => (Some(u.to_owned()), h),
        None => (None, raw_target.as_str()),
    };
    let (addr, explicit_port) = match host_part.rsplit_once(':') {
        Some((h, p_str)) if p_str.parse::<u16>().is_ok() => (h, p_str.parse::<u16>().ok()),
        _ => (host_part, None),
    };
    if addr.trim().is_empty() {
        return None;
    }
    Some((
        protocol,
        addr.to_owned(),
        port.or(explicit_port),
        user.or(parsed_user),
    ))
}

fn build_id_name_map(val: Option<&Value>) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let Some(arr) = val.and_then(Value::as_array) else {
        return out;
    };
    for item in arr {
        if let Some(id) = item.get("id").and_then(Value::as_str)
            && let Some(name) = item
                .get("name")
                .or_else(|| item.get("label"))
                .or_else(|| item.get("title"))
                .and_then(Value::as_str)
        {
            out.insert(id.to_owned(), name.to_owned());
        }
    }
    out
}

fn percent_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(hex_str) = std::str::from_utf8(&bytes[i + 1..i + 3])
            && let Ok(b) = u8::from_str_radix(hex_str, 16)
        {
            out.push(b);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn unescape_reg_value(raw: &str) -> String {
    let s = raw.trim();
    if s.starts_with('"') && s.ends_with('"') && s.len() >= 2 {
        s[1..s.len() - 1]
            .replace("\\\"", "\"")
            .replace("\\\\", "\\")
    } else {
        s.to_owned()
    }
}

fn parse_reg_or_dec_u32(val: &str) -> Option<u32> {
    let low = val.trim().to_ascii_lowercase();
    if let Some(hex) = low.strip_prefix("dword:") {
        u32::from_str_radix(hex.trim(), 16).ok()
    } else if let Some(hex) = low.strip_prefix("0x") {
        u32::from_str_radix(hex.trim(), 16).ok()
    } else {
        low.parse::<u32>().ok()
    }
}

fn parse_reg_or_dec_u16(val: &str) -> Option<u16> {
    parse_reg_or_dec_u32(val).and_then(|v| u16::try_from(v).ok())
}

fn split_bind_port(raw: &str) -> (String, u16) {
    let s = raw.trim();
    if let Ok(port) = s.parse::<u16>() {
        return ("127.0.0.1".to_owned(), port);
    }
    if let Some((h, p)) = s.rsplit_once(':')
        && let Ok(port) = p.parse::<u16>()
    {
        return (h.trim_matches(['[', ']']).to_owned(), port);
    }
    ("127.0.0.1".to_owned(), 0)
}

// --- Lightweight zero-dependency XML tokenizer (handles SecureCRT, Royal TSX, mRemoteNG safely) ---

enum XmlToken {
    Open {
        tag: String,
        attrs: String,
        self_closing: bool,
    },
    Text {
        tag: String,
        attrs: String,
        text: String,
    },
    Close {
        tag: String,
    },
}

fn tokenize_xml(input: &str) -> Vec<XmlToken> {
    let mut tokens = Vec::new();
    let bytes = input.as_bytes();
    let mut i = 0;
    let mut last_open: Option<(String, String)> = None;

    while i < bytes.len() {
        if bytes[i] == b'<' {
            // Skip comments and processing instructions
            if input[i..].starts_with("<!--") {
                if let Some(end) = input[i + 4..].find("-->") {
                    i += 4 + end + 3;
                    continue;
                }
                break;
            }
            if input[i..].starts_with("<?") {
                if let Some(end) = input[i + 2..].find("?>") {
                    i += 2 + end + 2;
                    continue;
                }
                break;
            }
            let Some(close_rel) = input[i + 1..].find('>') else {
                break;
            };
            let inside = input[i + 1..i + 1 + close_rel].trim();
            i += close_rel + 2;

            if let Some(close_tag) = inside.strip_prefix('/') {
                let tag = close_tag.split_whitespace().next().unwrap_or("").to_owned();
                last_open = None;
                tokens.push(XmlToken::Close { tag });
            } else {
                let self_closing = inside.ends_with('/');
                let body = inside.trim_end_matches('/').trim();
                let (tag, attrs) = match body.find(char::is_whitespace) {
                    Some(pos) => (body[..pos].to_owned(), body[pos..].trim().to_owned()),
                    None => (body.to_owned(), String::new()),
                };
                if self_closing {
                    last_open = None;
                } else {
                    last_open = Some((tag.clone(), attrs.clone()));
                }
                tokens.push(XmlToken::Open {
                    tag,
                    attrs,
                    self_closing,
                });
            }
        } else {
            let next_lt = input[i..].find('<').map_or(bytes.len(), |rel| i + rel);
            let raw_text = &input[i..next_lt];
            i = next_lt;
            if let Some((ref tag, ref attrs)) = last_open {
                let decoded = xml_unescape(raw_text);
                if !decoded.trim().is_empty() {
                    tokens.push(XmlToken::Text {
                        tag: tag.clone(),
                        attrs: attrs.clone(),
                        text: decoded,
                    });
                }
            }
        }
    }
    tokens
}

fn xml_attr(attrs: &str, key: &str) -> Option<String> {
    let mut rest = attrs;
    while !rest.is_empty() {
        rest = rest.trim_start();
        let eq = rest.find('=')?;
        let attr_name = rest[..eq].trim();
        rest = rest[eq + 1..].trim_start();
        let quote = rest.chars().next()?;
        if quote != '"' && quote != '\'' {
            return None;
        }
        rest = &rest[quote.len_utf8()..];
        let end = rest.find(quote)?;
        let val = &rest[..end];
        rest = &rest[end + quote.len_utf8()..];
        if attr_name.eq_ignore_ascii_case(key) {
            return Some(xml_unescape(val));
        }
    }
    None
}

fn xml_unescape(s: &str) -> String {
    s.replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}
