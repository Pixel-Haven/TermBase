//! Inline AI Shell Composer (`⌘⇧K` / `Ctrl+Shift+K`) supporting OpenAI, Gemini, Claude,
//! Ollama/OpenAI-compatible BYOK endpoints, and TermBase Cloud Cloudflare Workers AI relay.
//! Every generated command is automatically evaluated by `tb-safemode`.

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tb_core::{AiPolicy, EnvironmentTier, ErrorCode, Result, SafeModeLevel, TermBaseError};
use tb_safemode::{RiskLevel, SafeModeGuard, SafeModeVerdict};
use zeroize::Zeroizing;

/// Configured AI backend provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiProvider {
    /// OpenAI API or ChatGPT OAuth bearer token.
    OpenAi,
    /// Google Gemini API key or OAuth token.
    Gemini,
    /// Anthropic Claude API key.
    Claude,
    /// Local Ollama or custom OpenAI-compatible HTTP endpoint.
    Ollama,
    /// Rate-limited TermBase Cloud Cloudflare Workers AI daily free relay (`PROFILE=saas`).
    CloudflareFreeRelay,
}

/// Configuration for dispatching a single AI shell command synthesis request.
#[derive(Clone)]
pub struct AiRequestConfig {
    /// Target provider.
    pub provider: AiProvider,
    /// Provider API key or bearer token (zeroized on drop; optional for local Ollama).
    pub api_key: Option<Zeroizing<String>>,
    /// Base URL override (required for custom Ollama/OpenAI-compatible, or TermBase Cloud origin for relay).
    pub base_url: Option<String>,
    /// Model identifier override.
    pub model: Option<String>,
}

/// Request payload describing the user's goal and minimal non-secret terminal context.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShellComposeRequest {
    /// Natural-language instruction (e.g. "find largest 10 log files modified today").
    pub prompt: String,
    /// Target OS hint (e.g. "linux", "macos").
    pub target_os: String,
    /// Target shell hint (e.g. "bash", "zsh", "sh").
    pub target_shell: String,
    /// Host environment tier for Safe Mode evaluation.
    pub environment: EnvironmentTier,
    /// Active Safe Mode enforcement level.
    pub safe_mode_level: SafeModeLevel,
    /// Host AI privacy policy.
    pub ai_policy: AiPolicy,
    /// Whether the user explicitly approved sending context for `AiPolicy::Ask`.
    pub user_approved_context: bool,
}

/// AI-synthesized shell command paired with its `tb-safemode` risk evaluation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShellComposeResponse {
    /// Provider used to synthesize the command.
    pub provider: AiProvider,
    /// Generated command line (single command or short pipeline).
    pub command: String,
    /// Short explanation returned by the model.
    pub explanation: String,
    /// Risk tier assigned by `tb-safemode`.
    pub risk: RiskLevel,
    /// Whether Safe Mode blocks direct execution without confirmation.
    pub blocked_by_safemode: bool,
    /// Detailed Safe Mode verdict.
    pub safemode_verdict: SafeModeVerdict,
}

/// Ensures host AI privacy policy allows dispatching a composer request.
pub fn check_ai_policy(policy: AiPolicy, user_approved_context: bool) -> Result<()> {
    match policy {
        AiPolicy::Always => Ok(()),
        AiPolicy::Ask if user_approved_context => Ok(()),
        AiPolicy::Ask => Err(TermBaseError::new(
            ErrorCode::PermissionDenied,
            "host AI policy requires explicit user confirmation before sending context",
        )),
        AiPolicy::Never => Err(TermBaseError::new(
            ErrorCode::PermissionDenied,
            "AI Shell Composer is disabled by host policy",
        )),
    }
}

/// Synthesizes a shell command using the selected AI provider and evaluates it through `tb-safemode`.
pub async fn compose_shell_command(
    cfg: &AiRequestConfig,
    req: &ShellComposeRequest,
) -> Result<ShellComposeResponse> {
    check_ai_policy(req.ai_policy, req.user_approved_context)?;
    if req.prompt.trim().is_empty() {
        return Err(TermBaseError::invalid_input("AI prompt must not be empty"));
    }

    let system_prompt = format!(
        "You are TermBase Shell Composer. Convert the user's request into a single safe {} command for {}. Respond strictly as JSON: {{\"command\":\"...\",\"explanation\":\"...\"}}. Never include markdown fences.",
        req.target_shell, req.target_os
    );
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|e| {
            TermBaseError::new(ErrorCode::TransportError, format!("HTTP client init: {e}"))
        })?;

    let raw_text = dispatch_provider(&client, cfg, req, &system_prompt).await?;

    let (command, explanation) = parse_command_json(&raw_text);
    let guard = SafeModeGuard::builtin()?;
    let (risk, _) = guard.classify_risk(&command);
    let safemode_verdict = guard.evaluate(&command, req.environment, req.safe_mode_level, true);
    let blocked_by_safemode = matches!(safemode_verdict, SafeModeVerdict::Challenge(_));

    Ok(ShellComposeResponse {
        provider: cfg.provider,
        command,
        explanation,
        risk,
        blocked_by_safemode,
        safemode_verdict,
    })
}

async fn dispatch_provider(
    client: &reqwest::Client,
    cfg: &AiRequestConfig,
    req: &ShellComposeRequest,
    system_prompt: &str,
) -> Result<String> {
    match cfg.provider {
        AiProvider::OpenAi | AiProvider::Ollama => {
            call_openai_compatible(client, cfg, req, system_prompt).await
        }
        AiProvider::Gemini => call_gemini(client, cfg, req, system_prompt).await,
        AiProvider::Claude => call_claude(client, cfg, req, system_prompt).await,
        AiProvider::CloudflareFreeRelay => call_cf_relay(client, cfg, req).await,
    }
}

async fn call_openai_compatible(
    client: &reqwest::Client,
    cfg: &AiRequestConfig,
    req: &ShellComposeRequest,
    system_prompt: &str,
) -> Result<String> {
    let default_base = if cfg.provider == AiProvider::OpenAi {
        "https://api.openai.com"
    } else {
        "http://127.0.0.1:11434"
    };
    let base = cfg
        .base_url
        .as_deref()
        .unwrap_or(default_base)
        .trim_end_matches('/');
    let model = cfg
        .model
        .as_deref()
        .unwrap_or(if cfg.provider == AiProvider::OpenAi {
            "gpt-4o-mini"
        } else {
            "qwen2.5-coder:7b"
        });
    let mut http_req = client
        .post(format!("{base}/v1/chat/completions"))
        .json(&json!({
            "model": model,
            "temperature": 0.1,
            "messages": [
                {"role": "system", "content": system_prompt},
                {"role": "user", "content": req.prompt}
            ]
        }));
    if let Some(key) = &cfg.api_key {
        http_req = http_req.bearer_auth(key.as_str());
    }
    let body: Value = send_json(http_req).await?;
    Ok(body
        .pointer("/choices/0/message/content")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned())
}

async fn call_gemini(
    client: &reqwest::Client,
    cfg: &AiRequestConfig,
    req: &ShellComposeRequest,
    system_prompt: &str,
) -> Result<String> {
    let key = cfg
        .api_key
        .as_ref()
        .ok_or_else(|| TermBaseError::invalid_input("Gemini API key or OAuth token is required"))?;
    let model = cfg.model.as_deref().unwrap_or("gemini-2.5-flash");
    let url =
        format!("https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent");
    let http_req = client
        .post(url)
        .header("x-goog-api-key", key.as_str())
        .json(&json!({
            "systemInstruction": {"parts": [{"text": system_prompt}]},
            "contents": [{"parts": [{"text": req.prompt}]}],
            "generationConfig": {"temperature": 0.1}
        }));
    let body: Value = send_json(http_req).await?;
    Ok(body
        .pointer("/candidates/0/content/parts/0/text")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned())
}

async fn call_claude(
    client: &reqwest::Client,
    cfg: &AiRequestConfig,
    req: &ShellComposeRequest,
    system_prompt: &str,
) -> Result<String> {
    let key = cfg
        .api_key
        .as_ref()
        .ok_or_else(|| TermBaseError::invalid_input("Anthropic Claude API key is required"))?;
    let model = cfg.model.as_deref().unwrap_or("claude-3-5-sonnet-latest");
    let http_req = client
        .post("https://api.anthropic.com/v1/messages")
        .header("x-api-key", key.as_str())
        .header("anthropic-version", "2023-06-01")
        .json(&json!({
            "model": model,
            "max_tokens": 512,
            "system": system_prompt,
            "messages": [{"role": "user", "content": req.prompt}]
        }));
    let body: Value = send_json(http_req).await?;
    Ok(body
        .pointer("/content/0/text")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned())
}

async fn call_cf_relay(
    client: &reqwest::Client,
    cfg: &AiRequestConfig,
    req: &ShellComposeRequest,
) -> Result<String> {
    let key = cfg.api_key.as_ref().ok_or_else(|| {
        TermBaseError::new(
            ErrorCode::AuthFailed,
            "sign in to TermBase Cloud to use the free daily AI relay",
        )
    })?;
    let base = cfg
        .base_url
        .as_deref()
        .unwrap_or("https://api.termbase.app")
        .trim_end_matches('/');
    let http_req = client
        .post(format!("{base}/v2/ai/free-complete"))
        .bearer_auth(key.as_str())
        .json(&json!({
            "prompt": req.prompt,
            "target_os": req.target_os,
            "target_shell": req.target_shell
        }));
    let body: Value = send_json(http_req).await?;
    Ok(body.get("command").and_then(Value::as_str).map_or_else(
        || body.to_string(),
        |cmd| {
            json!({
                "command": cmd,
                "explanation": body.get("explanation").and_then(Value::as_str).unwrap_or("")
            })
            .to_string()
        },
    ))
}

async fn send_json(req: reqwest::RequestBuilder) -> Result<Value> {
    let resp = req.send().await.map_err(|e| {
        TermBaseError::new(ErrorCode::TransportError, format!("AI HTTP failed: {e}"))
    })?;
    let status = resp.status();
    let text = resp
        .text()
        .await
        .map_err(|e| TermBaseError::new(ErrorCode::TransportError, format!("AI body read: {e}")))?;
    if !status.is_success() {
        return Err(TermBaseError::new(
            ErrorCode::TransportError,
            format!("AI provider returned HTTP {status}: {text}"),
        ));
    }
    serde_json::from_str(&text)
        .map_err(|e| TermBaseError::new(ErrorCode::TransportError, format!("AI JSON decode: {e}")))
}

fn parse_command_json(raw: &str) -> (String, String) {
    let trimmed = raw
        .trim()
        .trim_start_matches("```json")
        .trim_start_matches("```")
        .trim_end_matches("```")
        .trim();
    if let Ok(val) = serde_json::from_str::<Value>(trimmed)
        && let Some(cmd) = val.get("command").and_then(Value::as_str)
    {
        let exp = val
            .get("explanation")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        return (cmd.trim().to_owned(), exp);
    }
    (
        trimmed.lines().next().unwrap_or("").trim().to_owned(),
        String::new(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_fenced_json_and_checks_policy() {
        let (cmd, exp) = parse_command_json(
            "```json\n{\"command\":\"df -h\",\"explanation\":\"disk usage\"}\n```",
        );
        assert_eq!(cmd, "df -h");
        assert_eq!(exp, "disk usage");
        assert!(check_ai_policy(AiPolicy::Never, true).is_err());
        assert!(check_ai_policy(AiPolicy::Ask, false).is_err());
        assert!(check_ai_policy(AiPolicy::Ask, true).is_ok());
    }
}
