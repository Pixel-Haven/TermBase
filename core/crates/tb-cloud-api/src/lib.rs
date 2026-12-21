//! Typed `/v2` wire models for `termbase-cloud` and canonical OpenAPI schema contract verification.

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use serde::{Deserialize, Serialize};
use tb_core::{VaultRole, VaultSyncPolicy};

/// Canonical embedded OpenAPI 3.1.0 specification shared between `cloud/` and `tb-cloud-api`.
pub const OPENAPI_V2_JSON: &str = include_str!("../../../openapi/v2.openapi.json");

/// Deployment profile reported by `termbase-cloud` (`/healthz`, `/v2/me`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServerProfile {
    /// PixelHaven managed TermBase Cloud (`https://api.termbase.app`).
    Saas,
    /// Air-gapped / enterprise self-hosted `termbase-cloud`.
    Selfhosted,
}

/// RFC 9457 Problem Details payload returned by all `/v2` error responses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProblemDetails {
    /// Problem type URI.
    #[serde(rename = "type")]
    pub problem_type: String,
    /// Short human-readable summary.
    pub title: String,
    /// HTTP status code (`400..=599`).
    pub status: u16,
    /// Sanitized detail message.
    pub detail: String,
    /// Optional request instance URI.
    pub instance: Option<String>,
    /// Stable machine-readable TermBase error code.
    pub code: String,
    /// Optional `Retry-After` guidance in seconds (present on `429`).
    pub retry_after_seconds: Option<u64>,
}

/// Sync protocol payload and timing ceilings advertised by `GET /v2/sync/scopes`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncLimits {
    /// Maximum mutations allowed per `POST /v2/sync/scopes/{scope}/changes` batch (`500`).
    pub max_batch_items: u32,
    /// Maximum serialized bytes per single record (`262144` = 256 KiB).
    pub max_record_bytes: u32,
    /// Maximum HTTP request body size (`4194304` = 4 MiB).
    pub max_request_bytes: u32,
    /// Recommended background polling interval in seconds (`60`).
    pub poll_interval_seconds: u32,
    /// Server-side `Idempotency-Key` retention TTL in seconds (`86400` = 24h).
    pub idempotency_ttl_seconds: u32,
}

impl Default for SyncLimits {
    fn default() -> Self {
        Self {
            max_batch_items: 500,
            max_record_bytes: 262_144,
            max_request_bytes: 4_194_304,
            poll_interval_seconds: 60,
            idempotency_ttl_seconds: 86_400,
        }
    }
}

/// Authorized sync scope summary returned by `GET /v2/sync/scopes`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncScopeDescriptor {
    /// Scope wire identifier (`personal`, `org:<uuid>`, `team:<uuid>`).
    pub scope: String,
    /// Caller's RBAC role for this scope.
    pub role: VaultRole,
    /// Current scope epoch.
    pub epoch: u64,
    /// Highest committed revision in this epoch.
    pub horizon: u64,
    /// Effective vault sync policies.
    pub policy: VaultSyncPolicy,
    /// Whether this device has reported a key-verification stop state.
    pub stopped: bool,
    /// Whether an admin/owner action requires rotating the Vault Key (`VK`).
    pub vault_key_rotation_required: Option<bool>,
}

/// Downloadable OTA artifact metadata returned by `GET /v2/updates/check`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OtaArtifact {
    /// Artifact filename.
    pub filename: String,
    /// Signed release download URL.
    pub download_url: String,
    /// Exact artifact size in bytes.
    pub size_bytes: u64,
    /// Lowercase hex SHA-256 digest (64 hex chars).
    pub sha256: String,
}

/// Ed25519-signed OTA check response (`GET /v2/updates/check`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OtaUpdateCheckResponse {
    /// Whether a newer release is available.
    pub update_available: bool,
    /// Latest semantic version.
    pub latest_version: String,
    /// Monotonic build number.
    pub build_number: u64,
    /// Human-readable release notes markdown.
    pub release_notes: String,
    /// Artifact metadata when an update is available.
    pub artifact: Option<OtaArtifact>,
    /// Fixed signature domain (`termbase-update-v1`).
    pub signature_domain: String,
    /// Base64-encoded Ed25519 signature over canonical manifest payload.
    pub signature_b64: String,
    /// Signing key identifier (`kid`).
    pub signing_kid: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use std::collections::HashSet;

    fn collect_refs(value: &Value, refs: &mut Vec<String>) {
        match value {
            Value::Object(map) => {
                if let Some(Value::String(r)) = map.get("$ref") {
                    refs.push(r.clone());
                }
                for v in map.values() {
                    collect_refs(v, refs);
                }
            }
            Value::Array(arr) => {
                for v in arr {
                    collect_refs(v, refs);
                }
            }
            _ => {}
        }
    }

    fn pointer_exists(root: &Value, ref_str: &str) -> bool {
        let Some(ptr) = ref_str.strip_prefix('#') else {
            return false;
        };
        root.pointer(ptr).is_some()
    }

    #[test]
    fn canonical_openapi_v2_is_valid_and_complete() {
        let doc: Value = serde_json::from_str(OPENAPI_V2_JSON)
            .expect("core/openapi/v2.openapi.json must be valid JSON");

        assert_eq!(doc["openapi"].as_str(), Some("3.1.0"));
        assert_eq!(doc["info"]["version"].as_str(), Some("2.0.0"));

        let paths = doc["paths"]
            .as_object()
            .expect("OpenAPI document must define paths");

        let required_paths = [
            "/healthz",
            "/readyz",
            "/.well-known/oauth-protected-resource",
            "/.well-known/openid-configuration",
            "/oauth/authorize",
            "/oauth/token",
            "/oauth/revoke",
            "/v2/me",
            "/v2/devices",
            "/v2/devices/{device_id}",
            "/v2/devices/{device_id}/entitlement",
            "/v2/entitlement-keys",
            "/v2/orgs",
            "/v2/orgs/{org_id}",
            "/v2/orgs/{org_id}/members",
            "/v2/orgs/{org_id}/members/{member_id}",
            "/v2/orgs/{org_id}/teams",
            "/v2/orgs/{org_id}/teams/{team_id}",
            "/v2/orgs/{org_id}/teams/{team_id}/members",
            "/v2/orgs/{org_id}/teams/{team_id}/members/{member_id}",
            "/v2/orgs/{org_id}/invitations",
            "/v2/orgs/{org_id}/invitations/{invitation_id}",
            "/v2/invitations/{invitation_id}/accept",
            "/v2/orgs/{org_id}/audit-events",
            "/v2/sync/scopes",
            "/v2/sync/scopes/{scope}/changes",
            "/v2/sync/scopes/{scope}/stopped",
            "/v2/sync/key-device",
            "/v2/updates/check",
            "/v2/pricing",
            "/v2/billing/checkout",
            "/v2/billing/subscription",
            "/v2/billing/webhooks/swipe",
            "/v2/donations",
            "/v2/donations/{donation_id}",
            "/v2/ai/free-complete",
        ];

        for required in required_paths {
            assert!(
                paths.contains_key(required),
                "missing required OpenAPI path: {required}"
            );
        }

        // Verify unique operationIds across every HTTP method.
        let mut op_ids = HashSet::new();
        for (path_key, item) in paths {
            let item_obj = item.as_object().expect("path item must be an object");
            for method in ["get", "post", "put", "patch", "delete"] {
                if let Some(op) = item_obj.get(method) {
                    let op_id = op["operationId"]
                        .as_str()
                        .unwrap_or_else(|| panic!("missing operationId for {method} {path_key}"));
                    assert!(
                        op_ids.insert(op_id.to_owned()),
                        "duplicate operationId: {op_id}"
                    );
                }
            }
        }

        // Verify every internal JSON pointer $ref resolves cleanly.
        let mut refs = Vec::new();
        collect_refs(&doc, &mut refs);
        assert!(!refs.is_empty(), "expected component $ref definitions");
        for r in refs {
            assert!(
                pointer_exists(&doc, &r),
                "dangling OpenAPI $ref pointer: {r}"
            );
        }

        // Verify security schemes and RFC 9457 ProblemDetails exist.
        assert!(
            doc.pointer("/components/securitySchemes/BearerAuth")
                .is_some()
        );
        assert!(
            doc.pointer("/components/securitySchemes/DPoPAuth")
                .is_some()
        );
        assert!(
            doc.pointer("/components/securitySchemes/SwipeWebhookSignature")
                .is_some()
        );
        assert!(doc.pointer("/components/schemas/ProblemDetails").is_some());
    }
}
