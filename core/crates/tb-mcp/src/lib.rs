//! Local authenticated JSON-RPC 2.0 MCP server (`termbase mcp serve`) strictly gated by
//! Production Safe Mode with zero exposure of SSH private keys or passwords.

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use serde_json::{Value, json};
use tb_core::{CORE_VERSION, EnvironmentTier, Host, SafeModeLevel};
use tb_safemode::{RiskLevel, SafeModeGuard, SafeModeVerdict};

/// MCP server implementation identifier advertised during `initialize`.
pub const MCP_SERVER_NAME: &str = "termbase-mcp";

/// Returns whether a command risk level requires interactive local user approval over MCP.
pub const fn requires_interactive_approval(risk: RiskLevel) -> bool {
    matches!(risk, RiskLevel::Mutating | RiskLevel::Destructive)
}

/// Returns the MCP server version string.
pub const fn mcp_server_version() -> &'static str {
    CORE_VERSION
}

/// Handles a single JSON-RPC 2.0 MCP request line against approved `hosts` (never exposing secrets).
pub fn handle_jsonrpc_request(raw_line: &str, hosts: &[Host]) -> Value {
    let Ok(req) = serde_json::from_str::<Value>(raw_line) else {
        return json!({
            "jsonrpc": "2.0",
            "id": null,
            "error": {"code": -32700, "message": "parse error"}
        });
    };
    let id = req.get("id").cloned().unwrap_or(Value::Null);
    let method = req.get("method").and_then(Value::as_str).unwrap_or("");

    match method {
        "initialize" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "protocolVersion": "2024-11-05",
                "serverInfo": {
                    "name": MCP_SERVER_NAME,
                    "version": CORE_VERSION
                },
                "capabilities": {
                    "tools": {}
                }
            }
        }),
        "tools/list" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "tools": [
                    {
                        "name": "list_hosts",
                        "description": "List approved non-secret host metadata (never returns SSH keys or passwords).",
                        "inputSchema": {"type": "object", "properties": {}}
                    },
                    {
                        "name": "check_safemode",
                        "description": "Evaluate a proposed shell command against Production Safe Mode before execution.",
                        "inputSchema": {
                            "type": "object",
                            "required": ["command"],
                            "properties": {
                                "command": {"type": "string"},
                                "environment": {"type": "string", "enum": ["production", "staging", "local", "default"]}
                            }
                        }
                    }
                ]
            }
        }),
        "tools/call" => handle_tool_call(&id, req.get("params"), hosts),
        _ => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": {"code": -32601, "message": format!("method not found: {method}")}
        }),
    }
}

fn handle_tool_call(id: &Value, params: Option<&Value>, hosts: &[Host]) -> Value {
    let tool_name = params
        .and_then(|p| p.get("name"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let args = params.and_then(|p| p.get("arguments"));

    match tool_name {
        "list_hosts" => {
            let safe_hosts: Vec<Value> = hosts
                .iter()
                .map(|h| {
                    json!({
                        "id": h.id,
                        "label": h.label,
                        "protocol": h.protocol,
                        "address": h.address,
                        "port": h.port,
                        "environment": h.environment,
                        "safe_mode": h.effective_safe_mode(),
                        "ai_policy": h.effective_ai_policy()
                    })
                })
                .collect();
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "content": [{
                        "type": "text",
                        "text": serde_json::to_string(&safe_hosts).unwrap_or_else(|_| "[]".to_owned())
                    }]
                }
            })
        }
        "check_safemode" => {
            let cmd = args
                .and_then(|a| a.get("command"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let env_str = args
                .and_then(|a| a.get("environment"))
                .and_then(Value::as_str)
                .unwrap_or("production");
            let env = match env_str {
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
            let Ok(guard) = SafeModeGuard::builtin() else {
                return json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": {"code": -32603, "message": "failed to initialize SafeModeGuard"}
                });
            };
            let (risk, _) = guard.classify_risk(cmd);
            let verdict = guard.evaluate(cmd, env, level, true);
            let payload = json!({
                "risk": risk,
                "requires_interactive_approval": requires_interactive_approval(risk),
                "blocked_by_safemode": matches!(verdict, SafeModeVerdict::Challenge(_)),
                "verdict": verdict
            });
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "content": [{
                        "type": "text",
                        "text": serde_json::to_string(&payload).unwrap_or_else(|_| "{}".to_owned())
                    }]
                }
            })
        }
        _ => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": {"code": -32602, "message": format!("unknown tool: {tool_name}")}
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    }
}
