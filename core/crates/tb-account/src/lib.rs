//! OAuth2 PKCE (S256) flow generation, Google Sign-In shortcut builder,
//! runtime server origin switching (`PROFILE=saas` or self-hosted HTTPS),
//! and session management.

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use aws_lc_rs::digest::{self, SHA256};
use aws_lc_rs::rand::{SecureRandom, SystemRandom};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use tb_cloud_api::{CloudApiClient, OAuthTokenResponse, ServerProfile};
use tb_core::{
    DEFAULT_CLOUD_ACCOUNT_ORIGIN, DEFAULT_CLOUD_API_ORIGIN, ErrorCode, Result, TermBaseError,
};
use url::Url;
use zeroize::Zeroizing;

/// Runtime cloud endpoint configuration supporting managed TermBase Cloud or self-hosted origins.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloudOriginConfig {
    /// API origin (e.g. `https://api.termbase.app` or `https://termbase.acme.internal`).
    pub api_origin: String,
    /// Account / OAuth2 origin (e.g. `https://account.termbase.app` or same self-hosted origin).
    pub account_origin: String,
    /// Detected server deployment profile.
    pub profile: ServerProfile,
}

impl Default for CloudOriginConfig {
    fn default() -> Self {
        Self {
            api_origin: DEFAULT_CLOUD_API_ORIGIN.to_owned(),
            account_origin: DEFAULT_CLOUD_ACCOUNT_ORIGIN.to_owned(),
            profile: ServerProfile::Saas,
        }
    }
}

impl CloudOriginConfig {
    /// Constructs a validated self-hosted HTTPS origin configuration.
    pub fn selfhosted(origin: &str) -> Result<Self> {
        let trimmed = origin.trim().trim_end_matches('/');
        if !trimmed.starts_with("https://") {
            return Err(TermBaseError::invalid_input(
                "self-hosted TermBase server origin must use https://",
            ));
        }
        Ok(Self {
            api_origin: trimmed.to_owned(),
            account_origin: trimmed.to_owned(),
            profile: ServerProfile::Selfhosted,
        })
    }
}

/// Generated OAuth2 Authorization Code + PKCE (S256) request parameters.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PkceRequest {
    /// Full browser URL to open at `/oauth/authorize`.
    pub authorize_url: String,
    /// High-entropy CSRF `state` value to match on callback.
    pub state: String,
    /// High-entropy PKCE `code_verifier` (keep private until `/oauth/token`).
    pub code_verifier: String,
    /// Computed `S256` challenge.
    pub code_challenge: String,
    /// Configured redirect URI.
    pub redirect_uri: String,
}

impl PkceRequest {
    /// Generates a new OAuth2 PKCE S256 transaction targeting `api_origin`.
    pub fn generate(
        api_origin: &str,
        client_id: &str,
        redirect_uri: &str,
        provider_hint: Option<&str>,
    ) -> Result<Self> {
        let rng = SystemRandom::new();
        let mut ver_bytes = Zeroizing::new([0u8; 48]);
        let mut state_bytes = Zeroizing::new([0u8; 24]);
        rng.fill(ver_bytes.as_mut())
            .map_err(|_| TermBaseError::new(ErrorCode::CryptoError, "CSPRNG verifier failed"))?;
        rng.fill(state_bytes.as_mut())
            .map_err(|_| TermBaseError::new(ErrorCode::CryptoError, "CSPRNG state failed"))?;

        let code_verifier = URL_SAFE_NO_PAD.encode(ver_bytes.as_ref());
        let state = URL_SAFE_NO_PAD.encode(state_bytes.as_ref());
        let challenge_sum = digest::digest(&SHA256, code_verifier.as_bytes());
        let code_challenge = URL_SAFE_NO_PAD.encode(challenge_sum.as_ref());

        let base = format!("{}/oauth/authorize", api_origin.trim_end_matches('/'));
        let mut url = Url::parse(&base)
            .map_err(|e| TermBaseError::invalid_input(format!("invalid API origin URL: {e}")))?;
        {
            let mut q = url.query_pairs_mut();
            q.append_pair("response_type", "code");
            q.append_pair("client_id", client_id);
            q.append_pair("redirect_uri", redirect_uri);
            q.append_pair("scope", "openid email offline_access app");
            q.append_pair("state", &state);
            q.append_pair("code_challenge", &code_challenge);
            q.append_pair("code_challenge_method", "S256");
            if let Some(p) = provider_hint
                && !p.trim().is_empty()
            {
                q.append_pair("provider", p.trim());
            }
        }

        Ok(Self {
            authorize_url: url.into(),
            state,
            code_verifier,
            code_challenge,
            redirect_uri: redirect_uri.to_owned(),
        })
    }
}

/// Exchanges a callback authorization code using [`CloudApiClient`].
pub async fn exchange_code(
    api_origin: &str,
    client_id: &str,
    code: &str,
    redirect_uri: &str,
    code_verifier: &str,
) -> Result<OAuthTokenResponse> {
    let client = CloudApiClient::new(api_origin)?;
    client
        .exchange_oauth_code(client_id, code, redirect_uri, code_verifier)
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selfhosted_origin_requires_https() {
        assert!(CloudOriginConfig::selfhosted("http://termbase.local").is_err());
        let cfg = CloudOriginConfig::selfhosted("https://termbase.acme.internal/").unwrap();
        assert_eq!(cfg.api_origin, "https://termbase.acme.internal");
        assert_eq!(cfg.profile, ServerProfile::Selfhosted);
    }

    #[test]
    fn pkce_generate_builds_valid_google_authorize_url() {
        let req = PkceRequest::generate(
            "https://api.termbase.app",
            "termbase-macos",
            "app.termbase://oauth/callback",
            Some("google"),
        )
        .unwrap();
        assert!(req.authorize_url.contains("code_challenge_method=S256"));
        assert!(req.authorize_url.contains("provider=google"));
        assert!(req.code_verifier.len() >= 43);
        assert!(req.state.len() >= 16);
    }
}
