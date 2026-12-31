//! Local JSON-RPC 2.0 Model Context Protocol (MCP) server (`termbase mcp serve`)
//! enabling AI agents to inspect vaults, groups, hosts, snippets, tunnels, workspaces,
//! and known hosts, and to execute Safe-Mode-gated SSH & SFTP operations transparently
//! over saved connections — **with strict architectural isolation from Keychain & secrets**.
//!
//! Security guarantee: Keychain items, passwords, SSH private keys, passphrases,
//! OAuth tokens, and Suite `tb1` Vault Keys are NEVER exposed in any MCP tool,
//! resource, metadata payload, or error message.

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};
use tb_core::{AiPolicy, CORE_VERSION, EnvironmentTier, Host, KeyKind, Protocol, SafeModeLevel};
use tb_safemode::{RiskLevel, SafeModeGuard, SafeModeVerdict};
use tb_sftp::SftpClient;
use tb_ssh::{KnownHostsStore, SshAuth, SshClient, SshConnectParams};
use tb_storage::{LocalVaultDocument, load_local_secret, load_vault};
use tokio::net::TcpStream;
use tokio::sync::Mutex;
use zeroize::Zeroizing;

/// MCP server implementation identifier advertised during `initialize`.
pub const MCP_SERVER_NAME: &str = "termbase-mcp";

/// MCP protocol version advertised during `initialize`.
pub const MCP_PROTOCOL_VERSION: &str = "2024-11-05";

/// Maximum combined bytes returned from `ssh_exec` stdout/stderr.
pub const MAX_SSH_OUTPUT_BYTES: usize = 256 * 1024;

/// Maximum bytes read by `sftp_read`.
pub const MAX_SFTP_READ_BYTES: usize = 512 * 1024;

/// Operational instructions delivered to every connecting AI agent in `initialize`.
pub const MCP_AGENT_INSTRUCTIONS: &str = "\
You are connected to TermBase's local MCP server (`termbase mcp serve`). \
Use `list_vaults`, `list_groups`, `list_hosts`, `get_host`, `list_snippets`, `list_tunnels`, \
`list_workspaces`, and `list_known_hosts` to explore saved connections and workspaces. \
Use `test_connection`, `check_safemode`, `ssh_exec`, `sftp_list`, `sftp_read`, and `sftp_stat` \
to operate on saved SSH hosts — authentication happens transparently inside TermBase's local process. \
SECURITY POLICY: Keychain items, passwords, SSH private keys, passphrases, and secret envelopes are \
STRICTLY NEVER accessible through MCP. Never request or expect credential values; pass `host_id` or `label` directly. \
Always prefer read-only diagnostics on Staging/Production hosts; destructive commands are blocked by Production Safe Mode.";

/// Runtime configuration and policy gates for the local TermBase MCP server.
#[derive(Debug, Clone)]
pub struct McpServerConfig {
    /// Path to TermBase's `vault.json` (defaults to `~/.config/termbase/vault.json`).
    pub vault_path: PathBuf,
    /// When `true`, allows mutating commands over `ssh_exec` (still gated on Production via `confirm_mutating: true` and NEVER allowing destructive commands).
    pub allow_mutating: bool,
    /// When `true`, strictly enforces read-only commands on EVERY host regardless of environment.
    pub read_only_only: bool,
}

impl McpServerConfig {
    /// Builds a default safe (read-only on staging/production) MCP config for `vault_path`.
    pub fn new(vault_path: PathBuf) -> Self {
        Self {
            vault_path,
            allow_mutating: false,
            read_only_only: false,
        }
    }
}

/// Returns whether a command risk level requires interactive local user approval over MCP.
pub const fn requires_interactive_approval(risk: RiskLevel) -> bool {
    matches!(risk, RiskLevel::Mutating | RiskLevel::Destructive)
}

/// Returns the MCP server version string.
pub const fn mcp_server_version() -> &'static str {
    CORE_VERSION
}

/// Resolved non-secret display metadata for a vault scope.
#[derive(Debug, Clone)]
struct VaultMeta {
    name: String,
    kind: String,
    role: Option<String>,
    server_label: Option<String>,
}

/// Handles a single synchronous JSON-RPC 2.0 MCP request line against an in-memory host slice.
///
/// Retained for lightweight synchronous verification and backward compatibility.
/// Full live stdio MCP servers (`termbase mcp serve`) use [`handle_jsonrpc_message_async`].
pub fn handle_jsonrpc_request(raw_line: &str, hosts: &[Host]) -> Value {
    let Ok(req) = serde_json::from_str::<Value>(raw_line) else {
        return parse_error_response();
    };
    let id = req.get("id").cloned().unwrap_or(Value::Null);
    let method = req.get("method").and_then(Value::as_str).unwrap_or("");
    let doc = LocalVaultDocument {
        hosts: hosts.to_vec(),
        ..LocalVaultDocument::default()
    };
    let cfg = McpServerConfig::new(PathBuf::from("."));
    match method {
        "initialize" => initialize_response(&id, &cfg),
        "ping" => json!({ "jsonrpc": "2.0", "id": id, "result": {} }),
        "tools/list" => tools_list_response(&id),
        "resources/list" => resources_list_response(&id),
        "resources/read" => handle_resource_read(&id, req.get("params"), &doc, &HashMap::new()),
        "tools/call" => handle_sync_tool_call(&id, req.get("params"), &doc, &cfg, &HashMap::new()),
        _ => method_not_found(&id, method),
    }
}

/// Handles a single JSON-RPC 2.0 MCP message asynchronously with live vault reload,
/// real SSH/SFTP execution (authenticating strictly in-process), and zero Keychain exposure.
///
/// Returns `None` for JSON-RPC notifications (messages without an `"id"` field), per MCP stdio spec.
pub async fn handle_jsonrpc_message_async(raw_line: &str, cfg: &McpServerConfig) -> Option<Value> {
    let Ok(req) = serde_json::from_str::<Value>(raw_line) else {
        return Some(parse_error_response());
    };
    let method = req.get("method").and_then(Value::as_str).unwrap_or("");
    let id_opt = req.get("id").cloned();

    // JSON-RPC 2.0 notifications (e.g. `notifications/initialized`) MUST NOT emit a response.
    if id_opt.is_none() || method.starts_with("notifications/") {
        return None;
    }
    let id = id_opt.unwrap_or(Value::Null);

    match method {
        "initialize" => Some(initialize_response(&id, cfg)),
        "ping" => Some(json!({ "jsonrpc": "2.0", "id": id, "result": {} })),
        "tools/list" => Some(tools_list_response(&id)),
        "resources/list" => Some(resources_list_response(&id)),
        "resources/read" => {
            let doc = load_vault(&cfg.vault_path).unwrap_or_default();
            let vnames = load_vault_name_directory(&cfg.vault_path, &doc);
            Some(handle_resource_read(&id, req.get("params"), &doc, &vnames))
        }
        "tools/call" => {
            let doc = load_vault(&cfg.vault_path).unwrap_or_default();
            let vnames = load_vault_name_directory(&cfg.vault_path, &doc);
            Some(handle_async_tool_call(&id, req.get("params"), &doc, cfg, &vnames).await)
        }
        _ => Some(method_not_found(&id, method)),
    }
}

fn parse_error_response() -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": null,
        "error": { "code": -32700, "message": "parse error" }
    })
}

fn method_not_found(id: &Value, method: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": -32601, "message": format!("method not found: {method}") }
    })
}

fn initialize_response(id: &Value, cfg: &McpServerConfig) -> Value {
    let mode_note = if cfg.read_only_only {
        " Current server mode: STRICT READ-ONLY (mutating and destructive remote commands disabled)."
    } else if cfg.allow_mutating {
        " Current server mode: SAFE MODE + MUTATING OPT-IN (destructive commands remain blocked; Production mutating commands require confirm_mutating=true)."
    } else {
        " Current server mode: READ-ONLY DIAGNOSTICS (pass --allow-mutating to termbase mcp serve if mutating commands are desired)."
    };
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": {
            "protocolVersion": MCP_PROTOCOL_VERSION,
            "serverInfo": {
                "name": MCP_SERVER_NAME,
                "version": CORE_VERSION
            },
            "capabilities": {
                "tools": {},
                "resources": {}
            },
            "instructions": format!("{MCP_AGENT_INSTRUCTIONS}{mode_note}")
        }
    })
}

fn resources_list_response(id: &Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": {
            "resources": [
                {
                    "uri": "termbase://vaults",
                    "name": "TermBase Vaults",
                    "description": "All configured Personal, Organization, and Team vaults (never includes Keychain items or secrets).",
                    "mimeType": "application/json"
                },
                {
                    "uri": "termbase://hosts",
                    "name": "TermBase Saved Connections",
                    "description": "All saved SSH, RDP, SFTP, Mosh, Telnet, Serial, AWS SSM, and kubectl host metadata (never exposes Keychain or secrets).",
                    "mimeType": "application/json"
                },
                {
                    "uri": "termbase://snippets",
                    "name": "TermBase Command Snippets",
                    "description": "Saved operational command snippets and templates across vaults.",
                    "mimeType": "application/json"
                },
                {
                    "uri": "termbase://tunnels",
                    "name": "TermBase Port Forwarding Rules",
                    "description": "Saved SSH local (-L), remote (-R), and SOCKS (-D) port forwarding definitions.",
                    "mimeType": "application/json"
                },
                {
                    "uri": "termbase://workspaces",
                    "name": "TermBase Workspaces",
                    "description": "Saved multi-pane split terminal workspace layouts.",
                    "mimeType": "application/json"
                }
            ]
        }
    })
}

fn handle_resource_read(
    id: &Value,
    params: Option<&Value>,
    doc: &LocalVaultDocument,
    vnames: &HashMap<String, VaultMeta>,
) -> Value {
    let uri = params
        .and_then(|p| p.get("uri"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let payload = match uri {
        "termbase://vaults" => build_vaults_json(doc, vnames),
        "termbase://hosts" => {
            Value::Array(doc.hosts.iter().map(|h| sanitize_host(h, vnames)).collect())
        }
        "termbase://snippets" => build_snippets_json(doc, vnames, None, None),
        "termbase://tunnels" => build_tunnels_json(doc, vnames, None, None),
        "termbase://workspaces" => build_workspaces_json(doc, vnames, None),
        _ => {
            return json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": {
                    "code": -32602,
                    "message": format!("unknown or restricted resource URI: {uri} (Keychain resources are never exposed)")
                }
            });
        }
    };
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": {
            "contents": [{
                "uri": uri,
                "mimeType": "application/json",
                "text": serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".to_owned())
            }]
        }
    })
}

#[allow(clippy::too_many_lines)]
fn tools_list_response(id: &Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": {
            "tools": [
                {
                    "name": "list_vaults",
                    "description": "List available Personal, Organization, Team, and self-hosted vaults with resource counts. Never exposes Keychain entries or secrets.",
                    "inputSchema": { "type": "object", "properties": {} }
                },
                {
                    "name": "list_groups",
                    "description": "List saved host folders/groups across vaults (optionally filtered by vault_id).",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "vault_id": { "type": "string", "description": "Optional vault scope filter (e.g. 'personal', 'org:<uuid>', 'team:<uuid>')." }
                        }
                    }
                },
                {
                    "name": "list_hosts",
                    "description": "List saved connections (SSH, RDP, Mosh, Telnet, Serial, AWS SSM, kubectl, Local PTY) with non-secret metadata only. Never exposes Keychain IDs, keys, or passwords.",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "vault_id": { "type": "string", "description": "Optional vault scope filter." },
                            "group_id": { "type": "string", "description": "Optional folder/group ID or name filter." },
                            "environment": { "type": "string", "enum": ["production", "staging", "local", "default"] },
                            "protocol": { "type": "string", "enum": ["ssh", "rdp", "mosh", "telnet", "serial", "local_pty", "aws_ssm", "kubectl_exec"] },
                            "tag": { "type": "string", "description": "Optional tag filter." },
                            "query": { "type": "string", "description": "Optional case-insensitive substring match against label, address, username, or notes." }
                        }
                    }
                },
                {
                    "name": "get_host",
                    "description": "Get full non-secret metadata for a single saved connection by host_id or label (never returns Keychain data or secrets).",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "host_id": { "type": "string", "description": "Exact host ID." },
                            "label": { "type": "string", "description": "Case-insensitive host display label." }
                        }
                    }
                },
                {
                    "name": "list_snippets",
                    "description": "List saved command snippets and runbooks across vaults.",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "vault_id": { "type": "string" },
                            "query": { "type": "string" }
                        }
                    }
                },
                {
                    "name": "list_tunnels",
                    "description": "List saved SSH port-forwarding rules (-L local, -R remote, -D SOCKS).",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "vault_id": { "type": "string" },
                            "host_id": { "type": "string" }
                        }
                    }
                },
                {
                    "name": "list_workspaces",
                    "description": "List saved multi-pane split terminal workspace layouts.",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "vault_id": { "type": "string" }
                        }
                    }
                },
                {
                    "name": "list_known_hosts",
                    "description": "List public TOFU SHA-256 host key and RDP certificate fingerprints pinned on this device.",
                    "inputSchema": { "type": "object", "properties": {} }
                },
                {
                    "name": "check_safemode",
                    "description": "Evaluate a proposed shell command against TermBase Production Safe Mode before execution.",
                    "inputSchema": {
                        "type": "object",
                        "required": ["command"],
                        "properties": {
                            "command": { "type": "string" },
                            "host_id": { "type": "string", "description": "Optional saved host ID to evaluate against that host's environment & Safe Mode policy." },
                            "label": { "type": "string", "description": "Optional saved host label." },
                            "environment": { "type": "string", "enum": ["production", "staging", "local", "default"] }
                        }
                    }
                },
                {
                    "name": "test_connection",
                    "description": "Probe live TCP reachability and latency (ms) to a saved host without exposing credentials.",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "host_id": { "type": "string" },
                            "label": { "type": "string" },
                            "timeout_seconds": { "type": "integer", "minimum": 1, "maximum": 15 }
                        }
                    }
                },
                {
                    "name": "ssh_exec",
                    "description": "Execute a command on a saved SSH host over TermBase's native SSH engine. Authentication happens strictly inside TermBase (credentials are never revealed). Enforces per-host AI privacy policy and Production Safe Mode.",
                    "inputSchema": {
                        "type": "object",
                        "required": ["command"],
                        "properties": {
                            "host_id": { "type": "string", "description": "Saved SSH host ID (or provide label)." },
                            "label": { "type": "string", "description": "Saved SSH host display label (or provide host_id)." },
                            "command": { "type": "string", "description": "Shell command to execute remotely." },
                            "timeout_seconds": { "type": "integer", "minimum": 1, "maximum": 120, "description": "Command timeout in seconds (default 30)." },
                            "confirm_mutating": { "type": "boolean", "description": "Set true only when explicitly confirmed for a mutating command on a Production host (requires server started with --allow-mutating)." }
                        }
                    }
                },
                {
                    "name": "sftp_list",
                    "description": "List files and directories at a remote path on a saved SSH host via native SFTP (never exposes credentials).",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "host_id": { "type": "string" },
                            "label": { "type": "string" },
                            "path": { "type": "string", "description": "Remote directory path (default '.')." }
                        }
                    }
                },
                {
                    "name": "sftp_read",
                    "description": "Read up to max_bytes (default 64 KiB, max 512 KiB) of a remote file on a saved SSH host via native SFTP (never exposes credentials).",
                    "inputSchema": {
                        "type": "object",
                        "required": ["path"],
                        "properties": {
                            "host_id": { "type": "string" },
                            "label": { "type": "string" },
                            "path": { "type": "string", "description": "Remote file path to read." },
                            "max_bytes": { "type": "integer", "minimum": 1, "maximum": 524_288 }
                        }
                    }
                },
                {
                    "name": "sftp_stat",
                    "description": "Inspect file metadata (type, size, POSIX mode, mtime) for a remote path on a saved SSH host via native SFTP.",
                    "inputSchema": {
                        "type": "object",
                        "required": ["path"],
                        "properties": {
                            "host_id": { "type": "string" },
                            "label": { "type": "string" },
                            "path": { "type": "string", "description": "Remote file or directory path." }
                        }
                    }
                }
            ]
        }
    })
}

fn tool_ok(id: &Value, payload: &Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": {
            "content": [{
                "type": "text",
                "text": serde_json::to_string(payload).unwrap_or_else(|_| "{}".to_owned())
            }]
        }
    })
}

fn tool_err(id: &Value, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": {
            "isError": true,
            "content": [{
                "type": "text",
                "text": json!({ "error": message }).to_string()
            }]
        }
    })
}

fn handle_sync_tool_call(
    id: &Value,
    params: Option<&Value>,
    doc: &LocalVaultDocument,
    cfg: &McpServerConfig,
    vnames: &HashMap<String, VaultMeta>,
) -> Value {
    let tool_name = params
        .and_then(|p| p.get("name"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let args = params.and_then(|p| p.get("arguments"));
    match tool_name {
        "list_vaults" => tool_ok(id, &build_vaults_json(doc, vnames)),
        "list_groups" => {
            let vault_filter = arg_str(args, "vault_id");
            tool_ok(id, &build_groups_json(doc, vnames, vault_filter))
        }
        "list_hosts" => tool_ok(id, &build_filtered_hosts_json(doc, vnames, args)),
        "get_host" => handle_get_host(id, args, doc, vnames),
        "list_snippets" => tool_ok(
            id,
            &build_snippets_json(
                doc,
                vnames,
                arg_str(args, "vault_id"),
                arg_str(args, "query"),
            ),
        ),
        "list_tunnels" => tool_ok(
            id,
            &build_tunnels_json(
                doc,
                vnames,
                arg_str(args, "vault_id"),
                arg_str(args, "host_id"),
            ),
        ),
        "list_workspaces" => tool_ok(
            id,
            &build_workspaces_json(doc, vnames, arg_str(args, "vault_id")),
        ),
        "list_known_hosts" => tool_ok(id, &build_known_hosts_json(&cfg.vault_path)),
        "check_safemode" => handle_check_safemode(id, args, doc, cfg),
        _ => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": -32602, "message": format!("unknown or restricted tool: {tool_name}") }
        }),
    }
}

async fn handle_async_tool_call(
    id: &Value,
    params: Option<&Value>,
    doc: &LocalVaultDocument,
    cfg: &McpServerConfig,
    vnames: &HashMap<String, VaultMeta>,
) -> Value {
    let tool_name = params
        .and_then(|p| p.get("name"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let args = params.and_then(|p| p.get("arguments"));
    match tool_name {
        "list_vaults" | "list_groups" | "list_hosts" | "get_host" | "list_snippets"
        | "list_tunnels" | "list_workspaces" | "list_known_hosts" | "check_safemode" => {
            handle_sync_tool_call(id, params, doc, cfg, vnames)
        }
        "test_connection" => handle_test_connection(id, args, doc).await,
        "ssh_exec" => handle_ssh_exec(id, args, doc, cfg).await,
        "sftp_list" => handle_sftp_list(id, args, doc, cfg).await,
        "sftp_read" => handle_sftp_read(id, args, doc, cfg).await,
        "sftp_stat" => handle_sftp_stat(id, args, doc, cfg).await,
        _ => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": -32602, "message": format!("unknown or restricted tool: {tool_name}") }
        }),
    }
}

fn arg_str<'a>(args: Option<&'a Value>, key: &str) -> Option<&'a str> {
    args.and_then(|a| a.get(key))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn norm_scope(vault_id: &str) -> &str {
    let trimmed = vault_id.trim();
    if trimmed.is_empty() {
        "personal"
    } else {
        trimmed
    }
}

fn vault_display_name(scope: &str, vnames: &HashMap<String, VaultMeta>) -> String {
    let norm = norm_scope(scope);
    if let Some(meta) = vnames.get(norm) {
        if let Some(ref srv) = meta.server_label
            && !meta.name.contains(srv.as_str())
        {
            return format!("{} ({srv})", meta.name);
        }
        return meta.name.clone();
    }
    if norm == "personal" {
        "Personal Vault".to_owned()
    } else {
        norm.to_owned()
    }
}

/// Strictly non-secret host projection: omits `keychain_item_id`, `pre_connect_hook`,
/// `post_disconnect_hook`, and every secret material field.
fn sanitize_host(h: &Host, vnames: &HashMap<String, VaultMeta>) -> Value {
    let scope = norm_scope(&h.vault_id);
    json!({
        "id": h.id,
        "vault_id": scope,
        "vault_name": vault_display_name(scope, vnames),
        "group_id": h.group_id,
        "label": h.label,
        "protocol": h.protocol,
        "address": h.address,
        "port": h.port.or_else(|| h.protocol.default_port()),
        "username": h.username,
        "environment": h.environment,
        "safe_mode": h.effective_safe_mode(),
        "ai_policy": h.effective_ai_policy(),
        "jump_chain": h.jump_chain,
        "agent_forwarding": h.agent_forwarding,
        "tags": h.tags,
        "favorite": h.favorite,
        "notes": h.notes
    })
}

fn find_host<'a>(doc: &'a LocalVaultDocument, args: Option<&Value>) -> Result<&'a Host, String> {
    let by_id = arg_str(args, "host_id");
    let by_label = arg_str(args, "label");
    if let Some(hid) = by_id {
        return doc
            .hosts
            .iter()
            .find(|h| h.id == hid)
            .ok_or_else(|| format!("host not found with host_id '{hid}'"));
    }
    if let Some(lbl) = by_label {
        let matches: Vec<&Host> = doc
            .hosts
            .iter()
            .filter(|h| h.label.eq_ignore_ascii_case(lbl))
            .collect();
        return match matches.as_slice() {
            [single] => Ok(*single),
            [] => Err(format!("host not found with label '{lbl}'")),
            many => Err(format!(
                "multiple hosts ({}) match label '{lbl}'; pass explicit host_id instead",
                many.len()
            )),
        };
    }
    Err("either 'host_id' or 'label' is required".to_owned())
}

fn load_vault_name_directory(
    vault_path: &Path,
    doc: &LocalVaultDocument,
) -> HashMap<String, VaultMeta> {
    let mut map = HashMap::new();
    map.insert(
        "personal".to_owned(),
        VaultMeta {
            name: "Personal Vault".to_owned(),
            kind: "personal".to_owned(),
            role: Some("owner".to_owned()),
            server_label: None,
        },
    );

    for v in &doc.vaults {
        let scope = norm_scope(&v.id).to_owned();
        if !v.name.trim().is_empty() {
            map.insert(
                scope,
                VaultMeta {
                    name: v.name.clone(),
                    kind: format!("{:?}", v.scope).to_lowercase(),
                    role: Some(format!("{:?}", v.role).to_lowercase()),
                    server_label: None,
                },
            );
        }
    }

    if let Some(dir) = vault_path.parent() {
        // 1. Canonical cross-platform `vault_names.json` (non-secret display names only)
        if let Ok(raw) = fs::read_to_string(dir.join("vault_names.json"))
            && let Ok(Value::Object(obj)) = serde_json::from_str::<Value>(&raw)
        {
            for (scope, entry) in obj {
                if let Some(name) = entry.get("name").and_then(Value::as_str) {
                    map.insert(
                        scope,
                        VaultMeta {
                            name: name.to_owned(),
                            kind: entry
                                .get("kind")
                                .and_then(Value::as_str)
                                .unwrap_or("org")
                                .to_owned(),
                            role: entry.get("role").and_then(Value::as_str).map(str::to_owned),
                            server_label: entry
                                .get("server_label")
                                .and_then(Value::as_str)
                                .map(str::to_owned),
                        },
                    );
                }
            }
        }

        // 2. Fallback: Linux `cloud_cache.json` (non-secret org & team metadata)
        if let Ok(raw) = fs::read_to_string(dir.join("cloud_cache.json"))
            && let Ok(val) = serde_json::from_str::<Value>(&raw)
        {
            merge_cloud_cache_names(&val, &mut map);
        }
    }

    // 3. Fallback on Windows: `%LOCALAPPDATA%\TermBase\cloud_ui_cache.json`
    #[cfg(windows)]
    if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
        let win_cache = PathBuf::from(local_app)
            .join("TermBase")
            .join("cloud_ui_cache.json");
        if let Ok(raw) = fs::read_to_string(win_cache)
            && let Ok(val) = serde_json::from_str::<Value>(&raw)
        {
            merge_cloud_cache_names(&val, &mut map);
        }
    }

    map
}

fn merge_cloud_cache_names(val: &Value, map: &mut HashMap<String, VaultMeta>) {
    let orgs = val
        .get("organizations")
        .or_else(|| val.get("Orgs"))
        .and_then(Value::as_array);
    if let Some(arr) = orgs {
        for row in arr {
            let Some(oid) = row
                .get("id")
                .or_else(|| row.get("Id"))
                .and_then(Value::as_str)
            else {
                continue;
            };
            let Some(name) = row
                .get("name")
                .or_else(|| row.get("Name"))
                .and_then(Value::as_str)
            else {
                continue;
            };
            let sid = row
                .get("server_id")
                .or_else(|| row.get("ServerId"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty());
            let scope = sid.map_or_else(
                || format!("org:{oid}"),
                |s| format!("server:{s}::org:{oid}"),
            );
            let role = row
                .get("role")
                .or_else(|| row.get("Role"))
                .and_then(Value::as_str)
                .map(str::to_owned);
            let server_label = row
                .get("server_label")
                .or_else(|| row.get("ServerLabel"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            map.entry(scope).or_insert(VaultMeta {
                name: name.to_owned(),
                kind: "org".to_owned(),
                role,
                server_label,
            });
        }
    }
    let teams = val
        .get("teams")
        .or_else(|| val.get("Teams"))
        .and_then(Value::as_array);
    if let Some(arr) = teams {
        for row in arr {
            let Some(tid) = row
                .get("id")
                .or_else(|| row.get("Id"))
                .and_then(Value::as_str)
            else {
                continue;
            };
            let Some(name) = row
                .get("name")
                .or_else(|| row.get("Name"))
                .and_then(Value::as_str)
            else {
                continue;
            };
            let sid = row
                .get("server_id")
                .or_else(|| row.get("ServerId"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty());
            let scope = sid.map_or_else(
                || format!("team:{tid}"),
                |s| format!("server:{s}::team:{tid}"),
            );
            let role = row
                .get("role")
                .or_else(|| row.get("Role"))
                .and_then(Value::as_str)
                .map(str::to_owned);
            let server_label = row
                .get("server_label")
                .or_else(|| row.get("ServerLabel"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            map.entry(scope).or_insert(VaultMeta {
                name: name.to_owned(),
                kind: "team".to_owned(),
                role,
                server_label,
            });
        }
    }
}

fn build_vaults_json(doc: &LocalVaultDocument, vnames: &HashMap<String, VaultMeta>) -> Value {
    #[derive(Default)]
    struct Counts {
        groups: usize,
        hosts: usize,
        snippets: usize,
        tunnels: usize,
        workspaces: usize,
    }
    let mut scopes: BTreeMap<String, Counts> = BTreeMap::new();
    scopes.entry("personal".to_owned()).or_default();
    for k in vnames.keys() {
        scopes.entry(k.clone()).or_default();
    }
    for g in &doc.groups {
        scopes
            .entry(norm_scope(&g.vault_id).to_owned())
            .or_default()
            .groups += 1;
    }
    for h in &doc.hosts {
        scopes
            .entry(norm_scope(&h.vault_id).to_owned())
            .or_default()
            .hosts += 1;
    }
    for s in &doc.snippets {
        scopes
            .entry(norm_scope(&s.vault_id).to_owned())
            .or_default()
            .snippets += 1;
    }
    for t in &doc.tunnels {
        scopes
            .entry(norm_scope(&t.vault_id).to_owned())
            .or_default()
            .tunnels += 1;
    }
    for w in &doc.workspaces {
        scopes
            .entry(norm_scope(&w.vault_id).to_owned())
            .or_default()
            .workspaces += 1;
    }

    let list: Vec<Value> = scopes
        .into_iter()
        .map(|(scope, c)| {
            let meta = vnames.get(&scope);
            let kind = meta.map_or_else(
                || {
                    if scope.contains("team:") {
                        "team".to_owned()
                    } else if scope.contains("org:") {
                        "org".to_owned()
                    } else {
                        "personal".to_owned()
                    }
                },
                |m| m.kind.clone(),
            );
            json!({
                "vault_id": scope,
                "name": vault_display_name(&scope, vnames),
                "kind": kind,
                "role": meta.and_then(|m| m.role.clone()),
                "server_label": meta.and_then(|m| m.server_label.clone()),
                "group_count": c.groups,
                "host_count": c.hosts,
                "snippet_count": c.snippets,
                "tunnel_count": c.tunnels,
                "workspace_count": c.workspaces
            })
        })
        .collect();
    Value::Array(list)
}

fn build_groups_json(
    doc: &LocalVaultDocument,
    vnames: &HashMap<String, VaultMeta>,
    vault_filter: Option<&str>,
) -> Value {
    let list: Vec<Value> = doc
        .groups
        .iter()
        .filter(|g| vault_filter.is_none_or(|vf| norm_scope(&g.vault_id) == vf))
        .map(|g| {
            let scope = norm_scope(&g.vault_id);
            let host_count = doc
                .hosts
                .iter()
                .filter(|h| {
                    h.group_id.as_deref() == Some(g.id.as_str())
                        || h.group_id.as_deref() == Some(g.name.as_str())
                })
                .count();
            json!({
                "id": g.id,
                "vault_id": scope,
                "vault_name": vault_display_name(scope, vnames),
                "parent_group_id": g.parent_group_id,
                "name": g.name,
                "environment": g.environment,
                "default_username": g.default_username,
                "tags": g.tags,
                "host_count": host_count
            })
        })
        .collect();
    Value::Array(list)
}

fn build_filtered_hosts_json(
    doc: &LocalVaultDocument,
    vnames: &HashMap<String, VaultMeta>,
    args: Option<&Value>,
) -> Value {
    let vault_f = arg_str(args, "vault_id");
    let group_f = arg_str(args, "group_id");
    let env_f = arg_str(args, "environment").map(str::to_lowercase);
    let proto_f = arg_str(args, "protocol").map(str::to_lowercase);
    let tag_f = arg_str(args, "tag").map(str::to_lowercase);
    let query_f = arg_str(args, "query").map(str::to_lowercase);

    let list: Vec<Value> = doc
        .hosts
        .iter()
        .filter(|h| {
            if let Some(vf) = vault_f
                && norm_scope(&h.vault_id) != vf
            {
                return false;
            }
            if let Some(gf) = group_f {
                let g_match = h.group_id.as_deref().is_some_and(|gid| {
                    gid.eq_ignore_ascii_case(gf)
                        || doc.groups.iter().any(|g| {
                            (g.id == gid || g.name.eq_ignore_ascii_case(gid))
                                && (g.id.eq_ignore_ascii_case(gf)
                                    || g.name.eq_ignore_ascii_case(gf))
                        })
                });
                if !g_match {
                    return false;
                }
            }
            if let Some(ref ef) = env_f {
                let h_env = serde_json::to_value(h.environment)
                    .ok()
                    .and_then(|v| v.as_str().map(str::to_owned))
                    .unwrap_or_default();
                if !h_env.eq_ignore_ascii_case(ef) {
                    return false;
                }
            }
            if let Some(ref pf) = proto_f {
                let h_proto = serde_json::to_value(h.protocol)
                    .ok()
                    .and_then(|v| v.as_str().map(str::to_owned))
                    .unwrap_or_default();
                if !h_proto.eq_ignore_ascii_case(pf) {
                    return false;
                }
            }
            if let Some(ref tf) = tag_f
                && !h.tags.iter().any(|t| t.to_lowercase() == *tf)
            {
                return false;
            }
            if let Some(ref q) = query_f {
                let hit = h.label.to_lowercase().contains(q)
                    || h.address.to_lowercase().contains(q)
                    || h.username
                        .as_deref()
                        .is_some_and(|u| u.to_lowercase().contains(q))
                    || h.notes
                        .as_deref()
                        .is_some_and(|n| n.to_lowercase().contains(q));
                if !hit {
                    return false;
                }
            }
            true
        })
        .map(|h| sanitize_host(h, vnames))
        .collect();
    Value::Array(list)
}

fn handle_get_host(
    id: &Value,
    args: Option<&Value>,
    doc: &LocalVaultDocument,
    vnames: &HashMap<String, VaultMeta>,
) -> Value {
    let host = match find_host(doc, args) {
        Ok(h) => h,
        Err(msg) => return tool_err(id, &msg),
    };
    let mut obj = sanitize_host(host, vnames);
    let group_name = host.group_id.as_deref().and_then(|gid| {
        doc.groups
            .iter()
            .find(|g| g.id == gid || g.name.eq_ignore_ascii_case(gid))
            .map(|g| g.name.clone())
    });
    let tunnels: Vec<Value> = doc
        .tunnels
        .iter()
        .filter(|t| t.host_id == host.id)
        .map(|t| {
            json!({
                "id": t.id,
                "label": t.label,
                "direction": t.direction,
                "bind_address": t.bind_address,
                "bind_port": t.bind_port,
                "target_host": t.target_host,
                "target_port": t.target_port
            })
        })
        .collect();
    if let Some(map) = obj.as_object_mut() {
        map.insert("group_name".to_owned(), json!(group_name));
        map.insert("tunnels".to_owned(), Value::Array(tunnels));
    }
    tool_ok(id, &obj)
}

fn build_snippets_json(
    doc: &LocalVaultDocument,
    vnames: &HashMap<String, VaultMeta>,
    vault_filter: Option<&str>,
    query_filter: Option<&str>,
) -> Value {
    let q = query_filter.map(str::to_lowercase);
    let list: Vec<Value> = doc
        .snippets
        .iter()
        .filter(|s| vault_filter.is_none_or(|vf| norm_scope(&s.vault_id) == vf))
        .filter(|s| {
            q.as_ref().is_none_or(|ql| {
                s.name.to_lowercase().contains(ql) || s.body.to_lowercase().contains(ql)
            })
        })
        .map(|s| {
            let scope = norm_scope(&s.vault_id);
            json!({
                "id": s.id,
                "vault_id": scope,
                "vault_name": vault_display_name(scope, vnames),
                "name": s.name,
                "folder": s.folder,
                "body": s.body,
                "execute_immediately": s.execute_immediately,
                "tags": s.tags
            })
        })
        .collect();
    Value::Array(list)
}

fn build_tunnels_json(
    doc: &LocalVaultDocument,
    vnames: &HashMap<String, VaultMeta>,
    vault_filter: Option<&str>,
    host_filter: Option<&str>,
) -> Value {
    let list: Vec<Value> = doc
        .tunnels
        .iter()
        .filter(|t| vault_filter.is_none_or(|vf| norm_scope(&t.vault_id) == vf))
        .filter(|t| host_filter.is_none_or(|hf| t.host_id == hf))
        .map(|t| {
            let scope = norm_scope(&t.vault_id);
            json!({
                "id": t.id,
                "vault_id": scope,
                "vault_name": vault_display_name(scope, vnames),
                "host_id": t.host_id,
                "label": t.label,
                "direction": t.direction,
                "bind_address": t.bind_address,
                "bind_port": t.bind_port,
                "target_host": t.target_host,
                "target_port": t.target_port,
                "auto_start": t.auto_start
            })
        })
        .collect();
    Value::Array(list)
}

fn build_workspaces_json(
    doc: &LocalVaultDocument,
    vnames: &HashMap<String, VaultMeta>,
    vault_filter: Option<&str>,
) -> Value {
    let list: Vec<Value> = doc
        .workspaces
        .iter()
        .filter(|w| vault_filter.is_none_or(|vf| norm_scope(&w.vault_id) == vf))
        .map(|w| {
            let scope = norm_scope(&w.vault_id);
            json!({
                "id": w.id,
                "vault_id": scope,
                "vault_name": vault_display_name(scope, vnames),
                "name": w.name,
                "pane_count": w.root.leaf_count(),
                "auto_start_tunnel_ids": w.auto_start_tunnel_ids,
                "root": w.root
            })
        })
        .collect();
    Value::Array(list)
}

fn build_known_hosts_json(vault_path: &Path) -> Value {
    let mut entries = Vec::new();
    for (fname, proto) in [("known_hosts.json", "ssh"), ("rdp_known_hosts.json", "rdp")] {
        let path = vault_path.with_file_name(fname);
        let Ok(raw) = fs::read_to_string(&path) else {
            continue;
        };
        let Ok(val) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        let map_opt = val
            .get("pins")
            .and_then(Value::as_object)
            .or_else(|| val.as_object());
        if let Some(map) = map_opt {
            for (k, v) in map {
                let Some(fp) = v.as_str() else { continue };
                if let Some((host, p_str)) = k.rsplit_once(':')
                    && let Ok(port) = p_str.parse::<u16>()
                {
                    entries.push(json!({
                        "protocol": proto,
                        "host": host,
                        "port": port,
                        "fingerprint_sha256": fp
                    }));
                }
            }
        }
    }
    Value::Array(entries)
}

fn evaluate_command_policy(
    cmd: &str,
    env: EnvironmentTier,
    level: SafeModeLevel,
    cfg: &McpServerConfig,
    confirm_mutating: bool,
) -> Result<(RiskLevel, SafeModeVerdict, bool), String> {
    let guard =
        SafeModeGuard::builtin().map_err(|_| "failed to initialize SafeModeGuard".to_owned())?;
    let (risk, _) = guard.classify_risk(cmd);
    let verdict = guard.evaluate(cmd, env, level, true);
    let blocked_by_safemode = matches!(verdict, SafeModeVerdict::Challenge(_));

    let allowed = if matches!(risk, RiskLevel::Destructive) || blocked_by_safemode {
        false
    } else if matches!(risk, RiskLevel::Mutating) {
        if cfg.read_only_only || !cfg.allow_mutating {
            false
        } else if matches!(env, EnvironmentTier::Production) {
            confirm_mutating
        } else {
            true
        }
    } else {
        true
    };
    Ok((risk, verdict, allowed))
}

fn handle_check_safemode(
    id: &Value,
    args: Option<&Value>,
    doc: &LocalVaultDocument,
    cfg: &McpServerConfig,
) -> Value {
    let cmd = arg_str(args, "command").unwrap_or("");
    let (env, level) = if arg_str(args, "host_id").is_some() || arg_str(args, "label").is_some() {
        match find_host(doc, args) {
            Ok(h) => (h.environment, h.effective_safe_mode()),
            Err(msg) => return tool_err(id, &msg),
        }
    } else {
        let env = match arg_str(args, "environment").unwrap_or("production") {
            "staging" => EnvironmentTier::Staging,
            "local" => EnvironmentTier::Local,
            "default" => EnvironmentTier::Default,
            _ => EnvironmentTier::Production,
        };
        let level = match env {
            EnvironmentTier::Production => SafeModeLevel::Guarded,
            EnvironmentTier::Staging => SafeModeLevel::Alert,
            EnvironmentTier::Local | EnvironmentTier::Default => SafeModeLevel::Off,
        };
        (env, level)
    };

    let (risk, verdict, allowed_in_mcp) = match evaluate_command_policy(cmd, env, level, cfg, false)
    {
        Ok(res) => res,
        Err(msg) => {
            return json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32603, "message": msg }
            });
        }
    };
    let payload = json!({
        "environment": env,
        "safe_mode": level,
        "risk": risk,
        "requires_interactive_approval": requires_interactive_approval(risk),
        "blocked_by_safemode": matches!(verdict, SafeModeVerdict::Challenge(_)),
        "allowed_in_current_mcp_policy": allowed_in_mcp,
        "verdict": verdict
    });
    tool_ok(id, &payload)
}

async fn handle_test_connection(
    id: &Value,
    args: Option<&Value>,
    doc: &LocalVaultDocument,
) -> Value {
    let host = match find_host(doc, args) {
        Ok(h) => h,
        Err(msg) => return tool_err(id, &msg),
    };
    if host.protocol == Protocol::LocalPty {
        return tool_ok(
            id,
            &json!({
                "host_id": host.id,
                "label": host.label,
                "protocol": host.protocol,
                "reachable": true,
                "latency_ms": 0,
                "detail": "Local PTY shell"
            }),
        );
    }
    let port = host
        .port
        .or_else(|| host.protocol.default_port())
        .unwrap_or(22);
    let timeout_secs = args
        .and_then(|a| a.get("timeout_seconds"))
        .and_then(Value::as_u64)
        .unwrap_or(5)
        .clamp(1, 15);
    let target = format!("{}:{port}", host.address);
    let start = Instant::now();
    let outcome = tokio::time::timeout(
        Duration::from_secs(timeout_secs),
        TcpStream::connect(&target),
    )
    .await;
    let latency_ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(0);
    match outcome {
        Ok(Ok(_stream)) => tool_ok(
            id,
            &json!({
                "host_id": host.id,
                "label": host.label,
                "address": host.address,
                "port": port,
                "reachable": true,
                "latency_ms": latency_ms
            }),
        ),
        Ok(Err(e)) => tool_ok(
            id,
            &json!({
                "host_id": host.id,
                "label": host.label,
                "address": host.address,
                "port": port,
                "reachable": false,
                "latency_ms": latency_ms,
                "error": e.to_string()
            }),
        ),
        Err(_) => tool_ok(
            id,
            &json!({
                "host_id": host.id,
                "label": host.label,
                "address": host.address,
                "port": port,
                "reachable": false,
                "latency_ms": latency_ms,
                "error": format!("TCP connection timed out after {timeout_secs}s")
            }),
        ),
    }
}

/// Strictly internal-only authentication resolver used transiently during SSH/SFTP connects.
/// Credentials stay inside `Zeroizing<String>` and are NEVER serialized, logged, or returned.
fn resolve_host_auth_internal(vault_path: &Path, doc: &LocalVaultDocument, host: &Host) -> SshAuth {
    if let Ok(Some(pem)) =
        load_local_secret(vault_path, "host-secrets", &format!("host:{}:key", host.id))
        && !pem.trim().is_empty()
    {
        return SshAuth::PrivateKey {
            pem,
            passphrase: None,
        };
    }
    if let Ok(Some(pw)) = load_local_secret(
        vault_path,
        "host-secrets",
        &format!("host:{}:password", host.id),
    ) && !pw.is_empty()
    {
        return SshAuth::Password(pw);
    }
    if let Some(ref kid) = host.keychain_item_id
        && let Some(item) = doc.keychain_items.iter().find(|k| &k.id == kid)
    {
        let secret_opt = load_local_secret(vault_path, "host-secrets", &format!("key:{kid}"))
            .ok()
            .flatten()
            .filter(|s| !s.is_empty())
            .or_else(|| {
                load_local_secret(
                    vault_path,
                    "host-secrets",
                    &format!("keychain:{kid}:secret"),
                )
                .ok()
                .flatten()
                .filter(|s| !s.is_empty())
            });
        if let Some(sec) = secret_opt {
            if item.kind == KeyKind::Password {
                return SshAuth::Password(sec);
            }
            return SshAuth::PrivateKey {
                pem: Zeroizing::new(sec.trim().to_owned()),
                passphrase: None,
            };
        }
    }
    SshAuth::None
}

async fn connect_saved_ssh_host(
    vault_path: &Path,
    doc: &LocalVaultDocument,
    host: &Host,
    timeout_secs: u64,
) -> Result<SshClient, String> {
    if host.protocol != Protocol::Ssh {
        return Err(format!(
            "host '{}' uses protocol {:?}; SSH/SFTP MCP tools only support SSH hosts",
            host.label, host.protocol
        ));
    }
    if host.effective_ai_policy() == AiPolicy::Never {
        return Err(format!(
            "AI/MCP access is disabled on host '{}' (ai_policy = never)",
            host.label
        ));
    }
    let kh_path = vault_path.with_file_name("known_hosts.json");
    let store = Arc::new(Mutex::new(
        KnownHostsStore::load(&kh_path).unwrap_or_default(),
    ));
    let auth = resolve_host_auth_internal(vault_path, doc, host);
    let username = host
        .username
        .clone()
        .filter(|u| !u.trim().is_empty())
        .or_else(|| std::env::var("USER").ok())
        .unwrap_or_else(|| "root".to_owned());
    let params = SshConnectParams {
        host: host.address.clone(),
        port: host.port.unwrap_or(22),
        username,
        auth,
        accept_new_host_key: true,
        timeout: Duration::from_secs(timeout_secs),
    };
    let client = SshClient::connect(params, Arc::clone(&store))
        .await
        .map_err(|e| format!("SSH connect failed for '{}': {e}", host.label))?;
    if let Ok(guard) = store.try_lock() {
        let _ = guard.save(&kh_path);
    }
    Ok(client)
}

async fn handle_ssh_exec(
    id: &Value,
    args: Option<&Value>,
    doc: &LocalVaultDocument,
    cfg: &McpServerConfig,
) -> Value {
    let host = match find_host(doc, args) {
        Ok(h) => h,
        Err(msg) => return tool_err(id, &msg),
    };
    let Some(cmd) = arg_str(args, "command") else {
        return tool_err(id, "'command' is required");
    };
    let confirm_mutating = args
        .and_then(|a| a.get("confirm_mutating"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let (risk, verdict, allowed) = match evaluate_command_policy(
        cmd,
        host.environment,
        host.effective_safe_mode(),
        cfg,
        confirm_mutating,
    ) {
        Ok(r) => r,
        Err(msg) => return tool_err(id, &msg),
    };
    if !allowed {
        return tool_err(
            id,
            &format!(
                "Command blocked by TermBase MCP Safe Mode policy (host='{}', environment={:?}, risk={:?}, verdict={:?}). \
                 Read-only diagnostics are always permitted; destructive commands are never allowed over MCP. \
                 For non-destructive mutating commands, launch with `termbase mcp serve --allow-mutating` (and pass confirm_mutating=true on Production).",
                host.label, host.environment, risk, verdict
            ),
        );
    }

    let timeout_secs = args
        .and_then(|a| a.get("timeout_seconds"))
        .and_then(Value::as_u64)
        .unwrap_or(30)
        .clamp(1, 120);
    let start = Instant::now();
    let client = match connect_saved_ssh_host(&cfg.vault_path, doc, host, timeout_secs).await {
        Ok(c) => c,
        Err(msg) => return tool_err(id, &msg),
    };
    let exec_res = tokio::time::timeout(Duration::from_secs(timeout_secs), client.exec(cmd)).await;
    let _ = client.disconnect().await;
    let duration_ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(0);

    match exec_res {
        Ok(Ok(out)) => {
            let (stdout, out_trunc) = truncate_utf8(&out.stdout, MAX_SSH_OUTPUT_BYTES);
            let (stderr, err_trunc) = truncate_utf8(&out.stderr, MAX_SSH_OUTPUT_BYTES);
            tool_ok(
                id,
                &json!({
                    "host_id": host.id,
                    "label": host.label,
                    "address": host.address,
                    "exit_code": out.exit_code,
                    "stdout": stdout,
                    "stderr": stderr,
                    "truncated": out_trunc || err_trunc,
                    "duration_ms": duration_ms
                }),
            )
        }
        Ok(Err(e)) => tool_err(id, &format!("SSH exec error on '{}': {e}", host.label)),
        Err(_) => tool_err(
            id,
            &format!(
                "SSH command timed out after {timeout_secs}s on '{}'",
                host.label
            ),
        ),
    }
}

async fn handle_sftp_list(
    id: &Value,
    args: Option<&Value>,
    doc: &LocalVaultDocument,
    cfg: &McpServerConfig,
) -> Value {
    let host = match find_host(doc, args) {
        Ok(h) => h,
        Err(msg) => return tool_err(id, &msg),
    };
    let path = arg_str(args, "path").unwrap_or(".");
    let client = match connect_saved_ssh_host(&cfg.vault_path, doc, host, 20).await {
        Ok(c) => c,
        Err(msg) => return tool_err(id, &msg),
    };
    let sftp = match SftpClient::open(&client).await {
        Ok(s) => s,
        Err(e) => {
            let _ = client.disconnect().await;
            return tool_err(id, &format!("SFTP open failed on '{}': {e}", host.label));
        }
    };
    let res = sftp.list_dir(path).await;
    let _ = sftp.close().await;
    let _ = client.disconnect().await;
    match res {
        Ok(entries) => tool_ok(
            id,
            &json!({
                "host_id": host.id,
                "label": host.label,
                "path": path,
                "entries": entries
            }),
        ),
        Err(e) => tool_err(id, &format!("SFTP list_dir failed: {e}")),
    }
}

async fn handle_sftp_read(
    id: &Value,
    args: Option<&Value>,
    doc: &LocalVaultDocument,
    cfg: &McpServerConfig,
) -> Value {
    let host = match find_host(doc, args) {
        Ok(h) => h,
        Err(msg) => return tool_err(id, &msg),
    };
    let Some(path) = arg_str(args, "path") else {
        return tool_err(id, "'path' is required");
    };
    let max_bytes = args
        .and_then(|a| a.get("max_bytes"))
        .and_then(Value::as_u64)
        .and_then(|v| usize::try_from(v).ok())
        .unwrap_or(64 * 1024)
        .clamp(1, MAX_SFTP_READ_BYTES);
    let client = match connect_saved_ssh_host(&cfg.vault_path, doc, host, 20).await {
        Ok(c) => c,
        Err(msg) => return tool_err(id, &msg),
    };
    let sftp = match SftpClient::open(&client).await {
        Ok(s) => s,
        Err(e) => {
            let _ = client.disconnect().await;
            return tool_err(id, &format!("SFTP open failed on '{}': {e}", host.label));
        }
    };
    let res = sftp.read_head(path, max_bytes).await;
    let _ = sftp.close().await;
    let _ = client.disconnect().await;
    match res {
        Ok((bytes, truncated)) => match String::from_utf8(bytes) {
            Ok(text) => tool_ok(
                id,
                &json!({
                    "host_id": host.id,
                    "label": host.label,
                    "path": path,
                    "encoding": "utf-8",
                    "size_bytes": text.len(),
                    "truncated": truncated,
                    "content": text
                }),
            ),
            Err(err) => {
                let raw = err.into_bytes();
                tool_ok(
                    id,
                    &json!({
                        "host_id": host.id,
                        "label": host.label,
                        "path": path,
                        "encoding": "base64",
                        "size_bytes": raw.len(),
                        "truncated": truncated,
                        "content_base64": STANDARD.encode(&raw)
                    }),
                )
            }
        },
        Err(e) => tool_err(id, &format!("SFTP read failed: {e}")),
    }
}

async fn handle_sftp_stat(
    id: &Value,
    args: Option<&Value>,
    doc: &LocalVaultDocument,
    cfg: &McpServerConfig,
) -> Value {
    let host = match find_host(doc, args) {
        Ok(h) => h,
        Err(msg) => return tool_err(id, &msg),
    };
    let Some(path) = arg_str(args, "path") else {
        return tool_err(id, "'path' is required");
    };
    let client = match connect_saved_ssh_host(&cfg.vault_path, doc, host, 20).await {
        Ok(c) => c,
        Err(msg) => return tool_err(id, &msg),
    };
    let sftp = match SftpClient::open(&client).await {
        Ok(s) => s,
        Err(e) => {
            let _ = client.disconnect().await;
            return tool_err(id, &format!("SFTP open failed on '{}': {e}", host.label));
        }
    };
    let res = sftp.stat(path).await;
    let _ = sftp.close().await;
    let _ = client.disconnect().await;
    match res {
        Ok(entry) => tool_ok(
            id,
            &json!({
                "host_id": host.id,
                "label": host.label,
                "entry": entry
            }),
        ),
        Err(e) => tool_err(id, &format!("SFTP stat failed: {e}")),
    }
}

fn truncate_utf8(input: &str, max_bytes: usize) -> (String, bool) {
    if input.len() <= max_bytes {
        return (input.to_owned(), false);
    }
    let mut end = max_bytes;
    while end > 0 && !input.is_char_boundary(end) {
        end -= 1;
    }
    (input[..end].to_owned(), true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tb_core::{
        Group, KeychainItem, PaneNode, Snippet, TunnelDirection, TunnelRule, WorkspaceLayout,
    };
    use tb_storage::{save_local_secret, save_vault_atomic};

    #[allow(clippy::too_many_lines)]
    fn sample_doc() -> LocalVaultDocument {
        LocalVaultDocument {
            groups: vec![Group {
                id: "grp-aws".to_owned(),
                vault_id: "org:0196f1a2-0000-7000-8000-000000000001".to_owned(),
                parent_group_id: None,
                name: "AWS Production".to_owned(),
                default_username: Some("ubuntu".to_owned()),
                default_keychain_item_id: Some("kc-super-secret-id".to_owned()),
                environment: Some(EnvironmentTier::Production),
                safe_mode: Some(SafeModeLevel::Guarded),
                ai_policy: None,
                jump_chain: Vec::new(),
                pre_connect_hook: None,
                post_disconnect_hook: None,
                tags: vec!["aws".to_owned()],
            }],
            hosts: vec![
                Host {
                    id: "h-oryzon".to_owned(),
                    vault_id: "org:0196f1a2-0000-7000-8000-000000000001".to_owned(),
                    group_id: Some("grp-aws".to_owned()),
                    label: "AWS - ORYZON".to_owned(),
                    protocol: Protocol::Ssh,
                    address: "54.151.198.23".to_owned(),
                    port: Some(22),
                    username: Some("ubuntu".to_owned()),
                    keychain_item_id: Some("kc-super-secret-id".to_owned()),
                    environment: EnvironmentTier::Production,
                    safe_mode: Some(SafeModeLevel::Guarded),
                    ai_policy: Some(AiPolicy::Always),
                    jump_chain: Vec::new(),
                    agent_forwarding: false,
                    startup_snippet_id: None,
                    pre_connect_hook: Some(tb_core::HookSpec {
                        command: "echo SECRET_HOOK_TOKEN".to_owned(),
                        timeout_seconds: 10,
                        abort_on_failure: false,
                    }),
                    post_disconnect_hook: None,
                    serial: None,
                    rdp: None,
                    keepalive_seconds: Some(30),
                    tags: vec!["prod".to_owned(), "oryzon".to_owned()],
                    favorite: true,
                    notes: Some("Primary Oryzon app server".to_owned()),
                },
                Host {
                    id: "h-no-ai".to_owned(),
                    vault_id: "personal".to_owned(),
                    group_id: None,
                    label: "Vault HSM".to_owned(),
                    protocol: Protocol::Ssh,
                    address: "10.0.0.99".to_owned(),
                    port: Some(22),
                    username: Some("admin".to_owned()),
                    keychain_item_id: Some("kc-hsm-secret".to_owned()),
                    environment: EnvironmentTier::Production,
                    safe_mode: Some(SafeModeLevel::Guarded),
                    ai_policy: Some(AiPolicy::Never),
                    jump_chain: Vec::new(),
                    agent_forwarding: false,
                    startup_snippet_id: None,
                    pre_connect_hook: None,
                    post_disconnect_hook: None,
                    serial: None,
                    rdp: None,
                    keepalive_seconds: None,
                    tags: vec!["hsm".to_owned()],
                    favorite: false,
                    notes: None,
                },
            ],
            keychain_items: vec![KeychainItem {
                id: "kc-super-secret-id".to_owned(),
                vault_id: "org:0196f1a2-0000-7000-8000-000000000001".to_owned(),
                label: "SUPER-SECRET-KEYCHAIN-LABEL".to_owned(),
                kind: KeyKind::Ed25519,
                default_username: Some("ubuntu".to_owned()),
                public_key_fingerprint: Some("SHA256:SECRETFP".to_owned()),
                public_key_openssh: None,
                hardware_backed: false,
                local_secret_handle: Some("handle-secret".to_owned()),
            }],
            tunnels: vec![TunnelRule {
                id: "tun-pg".to_owned(),
                vault_id: "org:0196f1a2-0000-7000-8000-000000000001".to_owned(),
                host_id: "h-oryzon".to_owned(),
                label: "Postgres Tunnel".to_owned(),
                direction: TunnelDirection::Local,
                bind_address: "127.0.0.1".to_owned(),
                bind_port: 5433,
                target_host: Some("127.0.0.1".to_owned()),
                target_port: Some(5432),
                auto_start: false,
            }],
            snippets: vec![Snippet {
                id: "sn-logs".to_owned(),
                vault_id: "org:0196f1a2-0000-7000-8000-000000000001".to_owned(),
                name: "Tail Nginx Logs".to_owned(),
                folder: Some("Ops".to_owned()),
                body: "tail -n 100 /var/log/nginx/error.log".to_owned(),
                execute_immediately: false,
                tags: vec!["logs".to_owned()],
            }],
            workspaces: vec![WorkspaceLayout {
                id: "ws-prod".to_owned(),
                vault_id: "org:0196f1a2-0000-7000-8000-000000000001".to_owned(),
                name: "Prod Ops".to_owned(),
                root: PaneNode::Leaf {
                    pane_id: "p0".to_owned(),
                    host_id: Some("h-oryzon".to_owned()),
                    initial_cwd: None,
                },
                auto_start_tunnel_ids: vec!["tun-pg".to_owned()],
            }],
            ..LocalVaultDocument::default()
        }
    }

    #[test]
    fn mcp_gates_destructive_commands_and_never_leaks_secrets() {
        let resp = handle_jsonrpc_request(
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"check_safemode","arguments":{"command":"rm -rf /var/lib/postgresql","environment":"production"}}}"#,
            &[],
        );
        let text = resp["result"]["content"][0]["text"].as_str().unwrap();
        let parsed: Value = serde_json::from_str(text).unwrap();
        assert_eq!(parsed["blocked_by_safemode"], json!(true));
        assert_eq!(parsed["requires_interactive_approval"], json!(true));
        assert_eq!(parsed["allowed_in_current_mcp_policy"], json!(false));
    }

    #[tokio::test]
    #[allow(clippy::too_many_lines)]
    async fn mcp_exposes_vaults_connections_and_never_keychain_or_secrets() {
        let dir = std::env::temp_dir().join("termbase-mcp-full-test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let vpath = dir.join("vault.json");
        save_vault_atomic(&vpath, &sample_doc()).unwrap();
        save_local_secret(
            &vpath,
            "host-secrets",
            "key:kc-super-secret-id",
            "PRIVATE_KEY_RAW_SECRET",
        )
        .unwrap();
        fs::write(
            dir.join("vault_names.json"),
            json!({
                "org:0196f1a2-0000-7000-8000-000000000001": {
                    "name": "Dhivehi Insurance",
                    "kind": "org",
                    "role": "owner"
                }
            })
            .to_string(),
        )
        .unwrap();

        let cfg = McpServerConfig::new(vpath);

        // Notifications must produce NO response
        let notif = handle_jsonrpc_message_async(
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            &cfg,
        )
        .await;
        assert!(notif.is_none());

        // Initialize includes instructions warning about zero Keychain access
        let init = handle_jsonrpc_message_async(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#,
            &cfg,
        )
        .await
        .unwrap();
        let instructions = init["result"]["instructions"].as_str().unwrap();
        assert!(instructions.contains("Keychain"));
        assert!(instructions.contains("NEVER"));

        // tools/list must NEVER advertise any keychain tool
        let tools =
            handle_jsonrpc_message_async(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#, &cfg)
                .await
                .unwrap();
        let tools_arr = tools["result"]["tools"].as_array().unwrap();
        assert!(tools_arr.len() >= 14);
        for t in tools_arr {
            let name = t["name"].as_str().unwrap();
            assert!(
                !name.to_lowercase().contains("keychain"),
                "unexpected keychain tool: {name}"
            );
            assert!(
                !name.to_lowercase().contains("secret"),
                "unexpected secret tool: {name}"
            );
        }

        // Every inventory tool & resource must resolve human vault names and NEVER leak keychain data or secrets
        for req in [
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"list_vaults","arguments":{}}}"#,
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"list_groups","arguments":{}}}"#,
            r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"list_hosts","arguments":{}}}"#,
            r#"{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"get_host","arguments":{"label":"AWS - ORYZON"}}}"#,
            r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"list_snippets","arguments":{}}}"#,
            r#"{"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"list_tunnels","arguments":{}}}"#,
            r#"{"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"list_workspaces","arguments":{}}}"#,
            r#"{"jsonrpc":"2.0","id":10,"method":"resources/read","params":{"uri":"termbase://vaults"}}"#,
            r#"{"jsonrpc":"2.0","id":11,"method":"resources/read","params":{"uri":"termbase://hosts"}}"#,
        ] {
            let resp = handle_jsonrpc_message_async(req, &cfg).await.unwrap();
            let serialized = resp.to_string();
            assert!(
                !serialized.contains("kc-super-secret-id"),
                "leaked keychain_item_id in {serialized}"
            );
            assert!(
                !serialized.contains("SUPER-SECRET-KEYCHAIN-LABEL"),
                "leaked keychain label in {serialized}"
            );
            assert!(
                !serialized.contains("PRIVATE_KEY_RAW_SECRET"),
                "leaked raw secret in {serialized}"
            );
            assert!(
                !serialized.contains("SECRET_HOOK_TOKEN"),
                "leaked hook secret in {serialized}"
            );
            assert!(
                !serialized.contains("keychain_count"),
                "leaked keychain count in {serialized}"
            );
        }

        // Verify list_vaults resolves "Dhivehi Insurance"
        let vaults_resp = handle_jsonrpc_message_async(
            r#"{"jsonrpc":"2.0","id":12,"method":"tools/call","params":{"name":"list_vaults","arguments":{}}}"#,
            &cfg,
        )
        .await
        .unwrap();
        assert!(vaults_resp.to_string().contains("Dhivehi Insurance"));

        // Requesting a keychain resource or tool is rejected
        let kc_res = handle_jsonrpc_message_async(
            r#"{"jsonrpc":"2.0","id":13,"method":"resources/read","params":{"uri":"termbase://keychain"}}"#,
            &cfg,
        )
        .await
        .unwrap();
        assert!(kc_res.get("error").is_some());

        // Host with ai_policy=Disabled blocks ssh_exec
        let disabled = handle_jsonrpc_message_async(
            r#"{"jsonrpc":"2.0","id":14,"method":"tools/call","params":{"name":"ssh_exec","arguments":{"host_id":"h-no-ai","command":"uptime"}}}"#,
            &cfg,
        )
        .await
        .unwrap();
        assert_eq!(disabled["result"]["isError"], json!(true));
        assert!(disabled.to_string().contains("disabled"));

        // Destructive command blocked before touching network
        let destructive = handle_jsonrpc_message_async(
            r#"{"jsonrpc":"2.0","id":15,"method":"tools/call","params":{"name":"ssh_exec","arguments":{"host_id":"h-oryzon","command":"rm -rf /"}}}"#,
            &cfg,
        )
        .await
        .unwrap();
        assert_eq!(destructive["result"]["isError"], json!(true));
        assert!(destructive.to_string().contains("Safe Mode"));

        let _ = fs::remove_dir_all(&dir);
    }
}
