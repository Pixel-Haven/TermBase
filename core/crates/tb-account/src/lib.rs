//! OAuth2 PKCE flow orchestration, device registry, Ed25519 entitlement verification,
//! and runtime server origin switching (`PROFILE=saas` or self-hosted HTTPS origin)
//! (Milestone 0 foundation stub).

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use tb_cloud_api::ServerProfile;
use tb_core::{DEFAULT_CLOUD_ACCOUNT_ORIGIN, DEFAULT_CLOUD_API_ORIGIN, Result, TermBaseError};

/// Runtime cloud endpoint configuration supporting managed TermBase Cloud or self-hosted origins.
#[derive(Debug, Clone, PartialEq, Eq)]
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selfhosted_origin_requires_https() {
        assert!(CloudOriginConfig::selfhosted("http://termbase.local").is_err());
        let cfg = CloudOriginConfig::selfhosted("https://termbase.acme.internal/").unwrap();
        assert_eq!(cfg.api_origin, "https://termbase.acme.internal");
        assert_eq!(cfg.account_origin, "https://termbase.acme.internal");
        assert_eq!(cfg.profile, ServerProfile::Selfhosted);
    }
}
