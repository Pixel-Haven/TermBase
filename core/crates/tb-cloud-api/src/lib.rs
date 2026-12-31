//! Typed `/v2` wire models, RFC 9457 Problem Details, canonical OpenAPI validation,
//! and full async `reqwest` HTTP client for `termbase-cloud`.

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use std::path::{Path, PathBuf};

use aws_lc_rs::digest::{Context as DigestContext, SHA256};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tb_core::{ErrorCode, Result, TermBaseError, VaultRole, VaultSyncPolicy};
use tb_keys::{decode_ed25519_jwk_x, sign_dpop_proof, verify_ota_signature};
use tokio::io::AsyncWriteExt;
use uuid::Uuid;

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

/// Response returned by `GET /v2/auth/providers`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthProvidersResponse {
    /// Whether Argon2id email/password sign-in is enabled.
    pub password: bool,
    /// Whether Google OIDC Sign-In is enabled on this server.
    pub google: bool,
}

/// OAuth2 token exchange / refresh response (`POST /oauth/token`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OAuthTokenResponse {
    /// Short-lived Ed25519 access JWT.
    pub access_token: String,
    /// Always `"Bearer"`.
    pub token_type: String,
    /// Access token TTL in seconds.
    pub expires_in: u64,
    /// Single-use rotating refresh token.
    pub refresh_token: Option<String>,
    /// Granted scope string.
    pub scope: String,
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
    /// Human-readable vault name (`Personal Vault`, org name, or `Org / Team`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    /// Owning organization UUID for org/team scopes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub organization_id: Option<String>,
    /// Owning organization display name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub organization_name: Option<String>,
    /// Team UUID for team scopes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team_id: Option<String>,
    /// Team display name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team_name: Option<String>,
    /// Organization or team URL slug.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slug: Option<String>,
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

/// Account-synced secondary/self-hosted TermBase server bookmark (`GET /v2/account/linked-servers`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkedServerRecord {
    /// Stable UUIDv7 assigned by the primary account server.
    pub id: String,
    /// Canonical `https://host[:port]` (or private LAN `http://...`) origin.
    pub origin: String,
    /// Human-friendly display label.
    pub label: String,
    /// Whether this secondary server's own Personal Vault should also be synced.
    #[serde(default)]
    pub include_personal_vault: bool,
    /// RFC 3339 creation timestamp.
    #[serde(default)]
    pub created_at: String,
    /// RFC 3339 last-update timestamp.
    #[serde(default)]
    pub updated_at: String,
}

/// Fast non-blocking reachability probe result for a primary or self-hosted TermBase server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerReachabilityReport {
    /// Whether `/healthz` responded with HTTP 2xx.
    pub reachable: bool,
    /// Probed server origin.
    pub origin: String,
    /// Server profile (`saas` or `selfhosted`) when reachable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// Server version string when reachable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Round-trip latency in milliseconds.
    pub latency_ms: u64,
    /// True when the server could not be reached over the current network (e.g. private LAN / VPN required).
    pub is_private_or_unreachable: bool,
    /// Short user-facing status badge label (`Online`, `Private / Unreachable`, `Timed Out`, `TLS Error`).
    pub status_label: String,
    /// Diagnostic detail when unreachable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// Formats a collision-free local vault identifier across Primary (`server_id == None`)
/// and Secondary/Self-Hosted (`server_id == Some(id)`) servers.
#[must_use]
pub fn format_scoped_vault_id(server_id: Option<&str>, wire_scope: &str) -> String {
    match server_id.map(str::trim).filter(|s| !s.is_empty()) {
        Some(sid) => format!("server:{sid}::{wire_scope}"),
        None => wire_scope.to_owned(),
    }
}

/// Parses a local vault identifier back into `(server_id, wire_scope)`.
/// Primary server scopes (`personal`, `org:<id>`, `team:<id>`) return `(None, scope)`.
#[must_use]
pub fn parse_scoped_vault_id(local_vault_id: &str) -> (Option<&str>, &str) {
    if let Some(rest) = local_vault_id.strip_prefix("server:")
        && let Some((sid, wire)) = rest.split_once("::")
        && !sid.is_empty()
        && !wire.is_empty()
    {
        return (Some(sid), wire);
    }
    (None, local_vault_id)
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
    /// True when the server has disabled automatic updates (air-gapped/managed).
    #[serde(default)]
    pub updates_disabled: Option<bool>,
    /// Optional human-readable server status message.
    #[serde(default)]
    pub message: Option<String>,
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

/// Async `/v2` HTTP client for `termbase-cloud` (supports SaaS and air-gapped self-hosted origins).
#[derive(Clone)]
pub struct CloudApiClient {
    origin: String,
    http: reqwest::Client,
}

#[allow(clippy::case_sensitive_file_extension_comparisons)]
fn is_private_or_local_host(host: &str) -> bool {
    let h = host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_ascii_lowercase();
    if h == "localhost"
        || h.ends_with(".localhost")
        || h.ends_with(".local")
        || h.ends_with(".internal")
        || h.ends_with(".lan")
        || h.ends_with(".home.arpa")
    {
        return true;
    }
    if let Ok(ip) = h.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
            std::net::IpAddr::V6(v6) => {
                v6.is_loopback()
                    || (v6.segments()[0] & 0xfe00) == 0xfc00
                    || (v6.segments()[0] & 0xffc0) == 0xfe80
            }
        };
    }
    false
}

impl CloudApiClient {
    /// Constructs a new `/v2` client targeting `origin` (no trailing slash).
    /// Allows `https://` for any server and `http://` for loopback / RFC1918 private LAN hosts.
    pub fn new(origin: &str) -> Result<Self> {
        let trimmed = origin.trim().trim_end_matches('/');
        let parsed = url::Url::parse(trimmed).map_err(|_| {
            TermBaseError::invalid_input(
                "termbase-cloud origin must be a valid https:// URL (or private LAN http://)",
            )
        })?;
        let scheme = parsed.scheme();
        let host = parsed.host_str().unwrap_or_default();
        if host.is_empty()
            || (scheme != "https" && !(scheme == "http" && is_private_or_local_host(host)))
        {
            return Err(TermBaseError::invalid_input(
                "termbase-cloud origin must use https:// (or http:// for private LAN/loopback)",
            ));
        }
        let http = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(20))
            .build()
            .map_err(|e| {
                TermBaseError::new(ErrorCode::TransportError, format!("HTTP init: {e}"))
            })?;
        Ok(Self {
            origin: trimmed.to_owned(),
            http,
        })
    }

    /// Returns the configured server origin.
    pub fn origin(&self) -> &str {
        &self.origin
    }

    /// Calls `GET /healthz`.
    pub async fn healthz(&self) -> Result<Value> {
        self.get_json("/healthz", None).await
    }

    /// Calls `GET /v2/auth/providers`.
    pub async fn auth_providers(&self) -> Result<AuthProvidersResponse> {
        let v = self.get_json("/v2/auth/providers", None).await?;
        serde_json::from_value(v)
            .map_err(|e| TermBaseError::new(ErrorCode::TransportError, e.to_string()))
    }

    /// Exchanges an OAuth2 PKCE authorization code via `POST /oauth/token`.
    pub async fn exchange_oauth_code(
        &self,
        client_id: &str,
        code: &str,
        redirect_uri: &str,
        code_verifier: &str,
    ) -> Result<OAuthTokenResponse> {
        let resp = self
            .http
            .post(format!("{}/oauth/token", self.origin))
            .form(&[
                ("grant_type", "authorization_code"),
                ("client_id", client_id),
                ("code", code),
                ("redirect_uri", redirect_uri),
                ("code_verifier", code_verifier),
            ])
            .send()
            .await
            .map_err(|e| TermBaseError::new(ErrorCode::TransportError, e.to_string()))?;
        parse_typed_response(resp).await
    }

    /// Rotates a single-use refresh token via `POST /oauth/token`.
    pub async fn refresh_token(
        &self,
        client_id: &str,
        refresh_token: &str,
    ) -> Result<OAuthTokenResponse> {
        let resp = self
            .http
            .post(format!("{}/oauth/token", self.origin))
            .form(&[
                ("grant_type", "refresh_token"),
                ("client_id", client_id),
                ("refresh_token", refresh_token),
            ])
            .send()
            .await
            .map_err(|e| TermBaseError::new(ErrorCode::TransportError, e.to_string()))?;
        parse_typed_response(resp).await
    }

    /// Calls `GET /v2/me`.
    pub async fn get_me(&self, access_token: &str) -> Result<Value> {
        self.get_json("/v2/me", Some(access_token)).await
    }

    /// Generates a fresh device identity bundle (`install_id`, `key_device_id`, `machine_id_hash`,
    /// `dsk_seed_b64`, `dsk_public_key_b64`, `dek_seed_b64`, `dek_public_key_b64`) for `POST /v2/devices`.
    pub fn generate_device_identity() -> Result<Value> {
        let (signing_seed_b64, signing_pub_b64, dek_seed_b64, encryption_pub_b64) =
            tb_keys::generate_device_keys_with_dek_seed_b64()?;
        let install_id = Uuid::now_v7().to_string();
        let key_device_id = Uuid::now_v7().to_string();
        let machine_id_hash = tb_keys::sha256_hex_str(&format!("termbase-device:{install_id}"));
        Ok(serde_json::json!({
            "install_id": install_id,
            "key_device_id": key_device_id,
            "machine_id_hash": machine_id_hash,
            "dsk_seed_b64": signing_seed_b64.as_str(),
            "dsk_public_key_b64": signing_pub_b64,
            "dek_seed_b64": dek_seed_b64.as_str(),
            "dek_public_key_b64": encryption_pub_b64,
        }))
    }

    /// Ensures a persisted device identity includes a persistent X25519 `dek_seed_b64`.
    /// Upgrades legacy Build <=18 identities in-place while preserving `install_id`, `key_device_id`,
    /// and `dsk_seed_b64`. Returns `(identity_json, upgraded)`.
    pub fn ensure_device_identity_with_dek(existing: Option<&Value>) -> Result<(Value, bool)> {
        if let Some(val) = existing
            && let Some(obj) = val.as_object()
        {
            let has_str = |k: &str| {
                obj.get(k)
                    .and_then(Value::as_str)
                    .is_some_and(|s| !s.trim().is_empty())
            };
            if has_str("install_id")
                && has_str("key_device_id")
                && has_str("machine_id_hash")
                && has_str("dsk_seed_b64")
                && has_str("dsk_public_key_b64")
            {
                if has_str("dek_seed_b64") && has_str("dek_public_key_b64") {
                    return Ok((val.clone(), false));
                }
                let (dek_seed, dek_pub) = tb_keys::generate_x25519_seed_and_pub()?;
                let mut upgraded = obj.clone();
                upgraded.insert(
                    "dek_seed_b64".to_owned(),
                    Value::String(tb_keys::encode_key_32_b64(&dek_seed)),
                );
                upgraded.insert(
                    "dek_public_key_b64".to_owned(),
                    Value::String(tb_keys::encode_key_32_b64(&dek_pub)),
                );
                return Ok((Value::Object(upgraded), true));
            }
        }
        Ok((Self::generate_device_identity()?, true))
    }

    /// Calls `GET /v2/devices`.
    pub async fn list_devices(&self, access_token: &str) -> Result<Value> {
        self.get_json("/v2/devices", Some(access_token)).await
    }

    /// Calls `GET /v2/sync/scopes/{scope}/recipients` to fetch active device public keys (DSK/DEK)
    /// authorized for `scope`. Transparently falls back to `GET /v2/devices` on older servers.
    pub async fn list_scope_recipients(&self, access_token: &str, scope: &str) -> Result<Value> {
        let path = format!("/v2/sync/scopes/{scope}/recipients");
        if let Ok(v) = self.get_json(&path, Some(access_token)).await {
            return Ok(v);
        }
        let devs = self.list_devices(access_token).await?;
        let rows = devs
            .get("devices")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let recipients: Vec<Value> = rows
            .into_iter()
            .filter(|d| d.get("revoked_at").is_none_or(Value::is_null))
            .map(|d| {
                serde_json::json!({
                    "account_id": "",
                    "device_id": d.get("id").and_then(Value::as_str).unwrap_or(""),
                    "key_device_id": d.get("key_device_id").and_then(Value::as_str).unwrap_or(""),
                    "platform": d.get("platform").and_then(Value::as_str).unwrap_or(""),
                    "name": d.get("name").and_then(Value::as_str).unwrap_or(""),
                    "dsk_public_key_b64": d.get("dsk_public_key_b64").and_then(Value::as_str).unwrap_or(""),
                    "dek_public_key_b64": d.get("dek_public_key_b64").and_then(Value::as_str).unwrap_or(""),
                })
            })
            .collect();
        Ok(serde_json::json!({ "recipients": recipients }))
    }

    /// Calls `POST /v2/devices` to register or refresh this installation's DSK/DEK keys.
    pub async fn register_device(&self, access_token: &str, body: &Value) -> Result<Value> {
        self.post_json("/v2/devices", Some(access_token), body)
            .await
    }

    /// Pushes a DPoP-signed sync batch using a base64url-encoded 32-byte Ed25519 DSK seed.
    pub async fn push_sync_changes_with_seed_b64(
        &self,
        access_token: &str,
        dsk_seed_b64: &str,
        scope: &str,
        payload: &Value,
    ) -> Result<Value> {
        let seed = tb_keys::decode_ed25519_seed_b64(dsk_seed_b64)?;
        let now_unix = i64::try_from(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs()),
        )
        .unwrap_or(0);
        let idem_key = format!("tb-sync-{}", Uuid::now_v7());
        self.push_sync_changes(access_token, &seed, scope, payload, &idem_key, now_unix)
            .await
    }

    /// Calls `GET /v2/orgs`.
    pub async fn list_orgs(&self, access_token: &str) -> Result<Value> {
        self.get_json("/v2/orgs", Some(access_token)).await
    }

    /// Probes `GET /healthz` with a fast 4-second timeout to determine whether a self-hosted
    /// or private-network TermBase server is reachable from the current network.
    pub async fn probe_reachability(&self) -> ServerReachabilityReport {
        let start = std::time::Instant::now();
        let url = format!("{}/healthz", self.origin);
        let probe_client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(4))
            .connect_timeout(std::time::Duration::from_secs(3))
            .build();
        let client = match probe_client {
            Ok(c) => c,
            Err(_) => self.http.clone(),
        };
        match client.get(&url).send().await {
            Ok(resp) => {
                let elapsed = u64::try_from(start.elapsed().as_millis()).unwrap_or(0);
                let status = resp.status();
                let body = resp.text().await.unwrap_or_default();
                if status.is_success() {
                    let parsed: Option<Value> = serde_json::from_str(&body).ok();
                    let profile = parsed
                        .as_ref()
                        .and_then(|v| v.get("profile"))
                        .and_then(Value::as_str)
                        .map(str::to_owned);
                    let version = parsed
                        .as_ref()
                        .and_then(|v| v.get("version"))
                        .and_then(Value::as_str)
                        .map(str::to_owned);
                    ServerReachabilityReport {
                        reachable: true,
                        origin: self.origin.clone(),
                        profile,
                        version,
                        latency_ms: elapsed,
                        is_private_or_unreachable: false,
                        status_label: "Online".to_owned(),
                        detail: None,
                    }
                } else {
                    ServerReachabilityReport {
                        reachable: false,
                        origin: self.origin.clone(),
                        profile: None,
                        version: None,
                        latency_ms: elapsed,
                        is_private_or_unreachable: true,
                        status_label: format!("HTTP {}", status.as_u16()),
                        detail: Some(format!(
                            "Server returned HTTP {} at /healthz",
                            status.as_u16()
                        )),
                    }
                }
            }
            Err(err) => {
                let elapsed = u64::try_from(start.elapsed().as_millis()).unwrap_or(0);
                let msg = err.to_string();
                let low = msg.to_ascii_lowercase();
                let status_label = if err.is_timeout() {
                    "Private / Timed Out"
                } else if low.contains("certificate") || low.contains("tls") || low.contains("ssl")
                {
                    "TLS Error"
                } else {
                    "Private / Unreachable"
                };
                ServerReachabilityReport {
                    reachable: false,
                    origin: self.origin.clone(),
                    profile: None,
                    version: None,
                    latency_ms: elapsed,
                    is_private_or_unreachable: true,
                    status_label: status_label.to_owned(),
                    detail: Some(msg),
                }
            }
        }
    }

    /// Calls `GET /v2/account/linked-servers`.
    pub async fn list_linked_servers(&self, access_token: &str) -> Result<Value> {
        self.get_json("/v2/account/linked-servers", Some(access_token))
            .await
    }

    /// Calls `POST /v2/account/linked-servers` to save (or update) a self-hosted server on the user's account.
    pub async fn add_linked_server(
        &self,
        access_token: &str,
        server_origin: &str,
        label: &str,
        include_personal_vault: bool,
    ) -> Result<Value> {
        let body = serde_json::json!({
            "origin": server_origin,
            "label": label,
            "include_personal_vault": include_personal_vault,
        });
        self.post_json("/v2/account/linked-servers", Some(access_token), &body)
            .await
    }

    /// Calls `PATCH /v2/account/linked-servers/{server_id}`.
    pub async fn update_linked_server(
        &self,
        access_token: &str,
        server_id: &str,
        label: Option<&str>,
        include_personal_vault: Option<bool>,
    ) -> Result<Value> {
        let mut map = serde_json::Map::new();
        if let Some(lbl) = label {
            map.insert("label".to_owned(), Value::String(lbl.to_owned()));
        }
        if let Some(inc) = include_personal_vault {
            map.insert("include_personal_vault".to_owned(), Value::Bool(inc));
        }
        self.patch_json(
            &format!("/v2/account/linked-servers/{server_id}"),
            Some(access_token),
            &Value::Object(map),
        )
        .await
    }

    /// Calls `DELETE /v2/account/linked-servers/{server_id}`.
    pub async fn delete_linked_server(&self, access_token: &str, server_id: &str) -> Result<()> {
        let resp = self
            .http
            .delete(format!(
                "{}/v2/account/linked-servers/{server_id}",
                self.origin
            ))
            .bearer_auth(access_token)
            .send()
            .await
            .map_err(|e| TermBaseError::new(ErrorCode::TransportError, e.to_string()))?;
        if resp.status().is_success() {
            Ok(())
        } else {
            let _: Value = parse_typed_response(resp).await?;
            Ok(())
        }
    }

    /// Calls `GET /v2/orgs/{org_id}` (returns org, members, nested teams, pending invitations).
    pub async fn get_org_detail(&self, access_token: &str, org_id: &str) -> Result<Value> {
        self.get_json(&format!("/v2/orgs/{org_id}"), Some(access_token))
            .await
    }

    /// Calls `POST /v2/orgs`.
    pub async fn create_org(&self, access_token: &str, body: &Value) -> Result<Value> {
        self.post_json("/v2/orgs", Some(access_token), body).await
    }

    /// Calls `POST /v2/orgs/{org_id}/teams` (supports nested `parent_team_id`).
    pub async fn create_team(
        &self,
        access_token: &str,
        org_id: &str,
        body: &Value,
    ) -> Result<Value> {
        self.post_json(
            &format!("/v2/orgs/{org_id}/teams"),
            Some(access_token),
            body,
        )
        .await
    }

    /// Calls `GET /v2/invitations` for unified incoming org & team invitations.
    pub async fn list_incoming_invitations(&self, access_token: &str) -> Result<Value> {
        self.get_json("/v2/invitations", Some(access_token)).await
    }

    /// Calls `POST /v2/invitations/{kind}/{invitation_id}/accept`.
    pub async fn accept_incoming_invitation(
        &self,
        access_token: &str,
        kind: &str,
        invitation_id: &str,
    ) -> Result<Value> {
        self.post_json(
            &format!("/v2/invitations/{kind}/{invitation_id}/accept"),
            Some(access_token),
            &Value::Object(serde_json::Map::new()),
        )
        .await
    }

    /// Calls `POST /v2/invitations/{kind}/{invitation_id}/decline`.
    pub async fn decline_incoming_invitation(
        &self,
        access_token: &str,
        kind: &str,
        invitation_id: &str,
    ) -> Result<()> {
        let resp = self
            .http
            .post(format!(
                "{}/v2/invitations/{kind}/{invitation_id}/decline",
                self.origin
            ))
            .bearer_auth(access_token)
            .send()
            .await
            .map_err(|e| TermBaseError::new(ErrorCode::TransportError, e.to_string()))?;
        if !resp.status().is_success() {
            return Err(TermBaseError::new(
                ErrorCode::TransportError,
                format!("decline invitation failed with HTTP {}", resp.status()),
            ));
        }
        Ok(())
    }

    /// Calls `GET /v2/sync/scopes`.
    pub async fn list_sync_scopes(&self, access_token: &str) -> Result<Value> {
        self.get_json("/v2/sync/scopes", Some(access_token)).await
    }

    /// Calls `GET /v2/sync/scopes/{scope}/changes`.
    pub async fn pull_sync_changes(
        &self,
        access_token: &str,
        scope: &str,
        cursor: Option<&str>,
    ) -> Result<Value> {
        let path = match cursor {
            Some(c) if !c.is_empty() => format!("/v2/sync/scopes/{scope}/changes?cursor={c}"),
            _ => format!("/v2/sync/scopes/{scope}/changes"),
        };
        self.get_json(&path, Some(access_token)).await
    }

    /// Pushes a DPoP-signed E2EE sync mutation batch with `Idempotency-Key`.
    pub async fn push_sync_changes(
        &self,
        access_token: &str,
        dsk_seed: &[u8; 32],
        scope: &str,
        payload: &Value,
        idempotency_key: &str,
        now_unix: i64,
    ) -> Result<Value> {
        let path = format!("/v2/sync/scopes/{scope}/changes");
        let htu = format!("{}{path}", self.origin);
        let jti = Uuid::now_v7().to_string();
        let dpop = sign_dpop_proof(dsk_seed, "POST", &htu, access_token, &jti, now_unix)?;
        let resp = self
            .http
            .post(htu)
            .bearer_auth(access_token)
            .header("DPoP", dpop)
            .header("Idempotency-Key", idempotency_key)
            .json(payload)
            .send()
            .await
            .map_err(|e| TermBaseError::new(ErrorCode::TransportError, e.to_string()))?;
        parse_typed_response(resp).await
    }

    /// Calls `GET /v2/updates/check` and returns the signed OTA response.
    pub async fn check_updates(
        &self,
        platform: &str,
        arch: &str,
        current_version: &str,
    ) -> Result<OtaUpdateCheckResponse> {
        self.check_updates_with_build(platform, arch, current_version, None)
            .await
    }

    /// Calls `GET /v2/updates/latest` with optional monotonic `current_build` and returns the signed OTA response.
    pub async fn check_updates_with_build(
        &self,
        platform: &str,
        arch: &str,
        current_version: &str,
        current_build: Option<u64>,
    ) -> Result<OtaUpdateCheckResponse> {
        self.check_updates_with_options(platform, arch, current_version, current_build, None)
            .await
    }

    /// Calls `GET /v2/updates/latest` with optional `current_build` and preferred artifact `format`
    /// (e.g. `"appimage"`, `"deb"`, `"rpm"`, `"tar.gz"`, `"setup.exe"`, `"zip"`).
    pub async fn check_updates_with_options(
        &self,
        platform: &str,
        arch: &str,
        current_version: &str,
        current_build: Option<u64>,
        preferred_format: Option<&str>,
    ) -> Result<OtaUpdateCheckResponse> {
        use std::fmt::Write as _;
        let mut path = format!(
            "/v2/updates/latest?platform={platform}&arch={arch}&current_version={current_version}"
        );
        if let Some(build) = current_build.filter(|b| *b > 0) {
            let _ = write!(path, "&current_build={build}");
        }
        if let Some(fmt) = preferred_format.map(str::trim).filter(|f| !f.is_empty()) {
            let _ = write!(path, "&format={fmt}");
        }
        let v = self.get_json(&path, None).await?;
        serde_json::from_value(v)
            .map_err(|e| TermBaseError::new(ErrorCode::TransportError, e.to_string()))
    }

    /// Queries `/v2/updates/latest` and verifies the response's Ed25519 signature against `/v2/entitlement-keys` JWKS.
    /// Returns `(response, signature_verified)`.
    pub async fn check_and_verify_updates(
        &self,
        platform: &str,
        arch: &str,
        current_version: &str,
        current_build: Option<u64>,
    ) -> Result<(OtaUpdateCheckResponse, bool)> {
        self.check_and_verify_updates_with_format(
            platform,
            arch,
            current_version,
            current_build,
            None,
        )
        .await
    }

    /// Queries `/v2/updates/latest` with an optional preferred format and verifies the Ed25519 signature.
    pub async fn check_and_verify_updates_with_format(
        &self,
        platform: &str,
        arch: &str,
        current_version: &str,
        current_build: Option<u64>,
        preferred_format: Option<&str>,
    ) -> Result<(OtaUpdateCheckResponse, bool)> {
        let resp = self
            .check_updates_with_options(
                platform,
                arch,
                current_version,
                current_build,
                preferred_format,
            )
            .await?;
        if resp.signature_b64.is_empty() || resp.signing_kid.is_empty() {
            return Ok((resp, false));
        }
        let jwks = self.get_json("/v2/entitlement-keys", None).await?;
        let keys = jwks
            .get("keys")
            .and_then(Value::as_array)
            .ok_or_else(|| TermBaseError::new(ErrorCode::CryptoError, "JWKS missing keys array"))?;
        let matched = keys
            .iter()
            .find(|k| {
                k.get("kid").and_then(Value::as_str) == Some(resp.signing_kid.as_str())
                    && k.get("kty").and_then(Value::as_str) == Some("OKP")
                    && k.get("crv").and_then(Value::as_str) == Some("Ed25519")
            })
            .and_then(|k| k.get("x").and_then(Value::as_str))
            .ok_or_else(|| {
                TermBaseError::new(
                    ErrorCode::CryptoError,
                    format!("OTA signing key '{}' not found in JWKS", resp.signing_kid),
                )
            })?;
        let pub_key = decode_ed25519_jwk_x(matched)?;
        Self::verify_update_response(&pub_key, platform, arch, &resp)?;
        Ok((resp, true))
    }

    /// Verifies an OTA update response signature against a 32-byte Ed25519 public key.
    pub fn verify_update_response(
        public_key_bytes: &[u8; 32],
        platform: &str,
        arch: &str,
        resp: &OtaUpdateCheckResponse,
    ) -> Result<()> {
        let lower_arch = arch.to_ascii_lowercase();
        let norm_arch = match lower_arch.as_str() {
            "amd64" | "x86_64" | "x64" => "x64",
            "aarch64" | "arm64" => "arm64",
            other => other,
        };
        let mut payload = format!(
            "{}|{platform}|{norm_arch}|{}|{}",
            resp.signature_domain, resp.latest_version, resp.build_number
        );
        if let Some(art) = &resp.artifact {
            payload.push('|');
            payload.push_str(&art.sha256.to_lowercase());
            payload.push('|');
            payload.push_str(&art.download_url);
        }
        verify_ota_signature(public_key_bytes, &payload, &resp.signature_b64)
    }

    async fn get_json(&self, path: &str, bearer: Option<&str>) -> Result<Value> {
        let mut req = self.http.get(format!("{}{path}", self.origin));
        if let Some(tok) = bearer {
            req = req.bearer_auth(tok);
        }
        let resp = req
            .send()
            .await
            .map_err(|e| TermBaseError::new(ErrorCode::TransportError, e.to_string()))?;
        parse_typed_response(resp).await
    }

    async fn post_json(&self, path: &str, bearer: Option<&str>, body: &Value) -> Result<Value> {
        let mut req = self.http.post(format!("{}{path}", self.origin)).json(body);
        if let Some(tok) = bearer {
            req = req.bearer_auth(tok);
        }
        let resp = req
            .send()
            .await
            .map_err(|e| TermBaseError::new(ErrorCode::TransportError, e.to_string()))?;
        parse_typed_response(resp).await
    }

    async fn patch_json(&self, path: &str, bearer: Option<&str>, body: &Value) -> Result<Value> {
        let mut req = self.http.patch(format!("{}{path}", self.origin)).json(body);
        if let Some(tok) = bearer {
            req = req.bearer_auth(tok);
        }
        let resp = req
            .send()
            .await
            .map_err(|e| TermBaseError::new(ErrorCode::TransportError, e.to_string()))?;
        parse_typed_response(resp).await
    }
}

/// Validates that an OTA server or download URL uses HTTPS (or loopback HTTP for local development).
pub fn validate_ota_url(raw: &str) -> Result<url::Url> {
    let parsed = url::Url::parse(raw.trim()).map_err(|e| {
        TermBaseError::new(ErrorCode::InvalidInput, format!("invalid update URL: {e}"))
    })?;
    let host = parsed.host_str().unwrap_or_default().to_ascii_lowercase();
    let is_loopback = host == "localhost" || host == "127.0.0.1" || host == "::1";
    if parsed.scheme() == "https" || (parsed.scheme() == "http" && is_loopback) {
        Ok(parsed)
    } else {
        Err(TermBaseError::new(
            ErrorCode::InvalidInput,
            "refused insecure non-HTTPS OTA update URL",
        ))
    }
}

/// Streams an OTA artifact to `dest_path`, reporting `(received_bytes, total_bytes)` progress and
/// strictly verifying its SHA-256 digest against the Ed25519-signed `expected_sha256` hex string.
/// Removes `dest_path` if the download fails or the checksum mismatches.
pub async fn download_and_verify_ota_artifact<F>(
    download_url: &str,
    expected_sha256: &str,
    expected_size_bytes: u64,
    dest_path: &Path,
    mut on_progress: F,
) -> Result<PathBuf>
where
    F: FnMut(u64, u64),
{
    let validated = validate_ota_url(download_url)?;
    let expected = expected_sha256.trim().to_ascii_lowercase();
    if expected.len() != 64 || !expected.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(TermBaseError::new(
            ErrorCode::CryptoError,
            "OTA artifact is missing a valid 64-character SHA-256 checksum",
        ));
    }

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(300))
        .user_agent("TermBase-OTA/0.1.0")
        .build()
        .map_err(|e| TermBaseError::new(ErrorCode::TransportError, e.to_string()))?;

    let mut resp = client.get(validated).send().await.map_err(|e| {
        TermBaseError::new(ErrorCode::TransportError, format!("download failed: {e}"))
    })?;
    if !resp.status().is_success() {
        return Err(TermBaseError::new(
            ErrorCode::TransportError,
            format!("download returned HTTP {}", resp.status()),
        ));
    }

    let total_bytes = resp.content_length().unwrap_or(0).max(expected_size_bytes);

    let mut file = tokio::fs::File::create(dest_path).await.map_err(|e| {
        TermBaseError::new(ErrorCode::StorageError, format!("create staging file: {e}"))
    })?;

    let mut hasher = DigestContext::new(&SHA256);
    let mut received: u64 = 0;
    let mut last_reported: u64 = 0;

    let stream_res: Result<()> = async {
        while let Some(chunk) = resp.chunk().await.map_err(|e| {
            TermBaseError::new(ErrorCode::TransportError, format!("read stream: {e}"))
        })? {
            file.write_all(&chunk).await.map_err(|e| {
                TermBaseError::new(ErrorCode::StorageError, format!("write staging file: {e}"))
            })?;
            hasher.update(&chunk);
            received = received.saturating_add(chunk.len() as u64);
            if received.saturating_sub(last_reported) >= 131_072 {
                last_reported = received;
                on_progress(received, total_bytes);
            }
        }
        file.flush().await.map_err(|e| {
            TermBaseError::new(ErrorCode::StorageError, format!("flush staging file: {e}"))
        })?;
        file.sync_all().await.map_err(|e| {
            TermBaseError::new(ErrorCode::StorageError, format!("sync staging file: {e}"))
        })?;
        Ok(())
    }
    .await;

    drop(file);

    if let Err(err) = stream_res {
        let _ = tokio::fs::remove_file(dest_path).await;
        return Err(err);
    }

    on_progress(received, total_bytes.max(received));

    let digest = hasher.finish();
    let mut actual_hex = String::with_capacity(64);
    for b in digest.as_ref() {
        use std::fmt::Write as _;
        let _ = write!(&mut actual_hex, "{b:02x}");
    }
    if actual_hex != expected {
        let _ = tokio::fs::remove_file(dest_path).await;
        return Err(TermBaseError::new(
            ErrorCode::CryptoError,
            format!(
                "SHA-256 mismatch! Expected {}…, got {}…",
                &expected[..16],
                &actual_hex[..16]
            ),
        ));
    }

    Ok(dest_path.to_path_buf())
}

async fn parse_typed_response<T: for<'de> Deserialize<'de>>(resp: reqwest::Response) -> Result<T> {
    let status = resp.status();
    let text = resp
        .text()
        .await
        .map_err(|e| TermBaseError::new(ErrorCode::TransportError, e.to_string()))?;
    if !status.is_success() {
        return Err(TermBaseError::new(
            if status.as_u16() == 401 {
                ErrorCode::AuthFailed
            } else if status.as_u16() == 403 {
                ErrorCode::PermissionDenied
            } else {
                ErrorCode::TransportError
            },
            format!("HTTP {status}: {text}"),
        ));
    }
    serde_json::from_str(&text)
        .map_err(|e| TermBaseError::new(ErrorCode::TransportError, format!("decode JSON: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;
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
            "/v2/auth/providers",
            "/oauth/authorize",
            "/oauth/google/start",
            "/oauth/google/callback",
            "/oauth/token",
            "/oauth/revoke",
            "/v2/me",
            "/v2/account/linked-servers",
            "/v2/account/linked-servers/{server_id}",
            "/v2/devices",
            "/v2/orgs",
            "/v2/orgs/{org_id}/teams",
            "/v2/invitations",
            "/v2/invitations/{kind}/{invitation_id}/accept",
            "/v2/invitations/{kind}/{invitation_id}/decline",
            "/v2/sync/scopes",
            "/v2/updates/check",
            "/v2/updates/latest",
            "/v2/billing/payments/{payment_id}",
        ];
        for required in required_paths {
            assert!(paths.contains_key(required), "missing path: {required}");
        }

        let mut op_ids = HashSet::new();
        for (path_key, item) in paths {
            let item_obj = item.as_object().expect("path item must be an object");
            for method in ["get", "post", "put", "patch", "delete"] {
                if let Some(op) = item_obj.get(method) {
                    let op_id = op["operationId"]
                        .as_str()
                        .unwrap_or_else(|| panic!("missing operationId for {method} {path_key}"));
                    assert!(op_ids.insert(op_id.to_owned()), "dup opId: {op_id}");
                }
            }
        }

        let mut refs = Vec::new();
        collect_refs(&doc, &mut refs);
        for r in refs {
            assert!(pointer_exists(&doc, &r), "dangling $ref: {r}");
        }
    }

    #[test]
    fn validate_ota_url_enforces_https_or_loopback() {
        assert!(validate_ota_url("https://termbase.app/downloads/app.exe").is_ok());
        assert!(validate_ota_url("http://127.0.0.1:8080/downloads/app.exe").is_ok());
        assert!(validate_ota_url("http://localhost:8080/downloads/app.exe").is_ok());
        assert!(validate_ota_url("http://evil.example/downloads/app.exe").is_err());
        assert!(validate_ota_url("file:///etc/passwd").is_err());
    }

    #[test]
    fn scoped_vault_id_round_trips_primary_and_linked_servers() {
        assert_eq!(format_scoped_vault_id(None, "personal"), "personal");
        assert_eq!(format_scoped_vault_id(None, "org:123"), "org:123");
        assert_eq!(parse_scoped_vault_id("personal"), (None, "personal"));
        assert_eq!(parse_scoped_vault_id("org:123"), (None, "org:123"));

        let linked = format_scoped_vault_id(Some("srv-abc"), "org:999");
        assert_eq!(linked, "server:srv-abc::org:999");
        assert_eq!(parse_scoped_vault_id(&linked), (Some("srv-abc"), "org:999"));
    }

    #[test]
    fn cloud_api_client_accepts_https_and_private_lan_http() {
        assert!(CloudApiClient::new("https://api.termbase.app").is_ok());
        assert!(CloudApiClient::new("https://termbase.corp.internal:8443").is_ok());
        assert!(CloudApiClient::new("http://127.0.0.1:8080").is_ok());
        assert!(CloudApiClient::new("http://10.0.4.12:8080").is_ok());
        assert!(CloudApiClient::new("http://192.168.1.50:8080").is_ok());
        assert!(CloudApiClient::new("http://vault.corp.internal:8080").is_ok());
        assert!(CloudApiClient::new("http://public.example.com").is_err());
        assert!(CloudApiClient::new("ftp://10.0.4.12").is_err());
    }
}
