//! Inline AI Shell Composer (`⌘⇧K` / `Ctrl+Shift+K`) supporting OpenAI, Gemini, Claude,
//! Ollama/OpenAI-compatible BYOK endpoints, and the optional Cloudflare Workers AI free tier
//! (Milestone 0 foundation stub).

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use tb_core::{AiPolicy, Result, TermBaseError};

/// Configured AI backend provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AiProvider {
    /// OpenAI BYOK API.
    OpenAi,
    /// Google Gemini BYOK API.
    Gemini,
    /// Anthropic Claude BYOK API.
    Claude,
    /// Local Ollama or custom OpenAI-compatible endpoint.
    Ollama,
    /// Rate-limited TermBase Cloud Cloudflare Workers AI daily free relay (`PROFILE=saas`).
    CloudflareFreeRelay,
}

/// Ensures host AI privacy policy allows dispatching a composer request.
pub fn check_ai_policy(policy: AiPolicy, user_approved_context: bool) -> Result<()> {
    match policy {
        AiPolicy::Always => Ok(()),
        AiPolicy::Ask if user_approved_context => Ok(()),
        AiPolicy::Ask => Err(TermBaseError::new(
            tb_core::ErrorCode::PermissionDenied,
            "host AI policy requires explicit user confirmation before sending context",
        )),
        AiPolicy::Never => Err(TermBaseError::new(
            tb_core::ErrorCode::PermissionDenied,
            "AI Shell Composer is disabled by host policy",
        )),
    }
}
