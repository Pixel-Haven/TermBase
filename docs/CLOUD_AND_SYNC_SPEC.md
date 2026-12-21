# TermBase — Cloud Backend (`termbase-cloud`) & Suite `v1` (`tb1`) E2EE Specification

- **Service Name:** `termbase-cloud` (`cloud/` directory)
- **Tech Stack:** Go 1.26+ · PostgreSQL 18 (native `uuidv7()`, JSONB, row/advisory locks) · Single Multi-Arch Distroless OCI Image
- **Hosted SaaS Default (PixelHaven):** `https://api.termbase.app/v2` · `https://account.termbase.app` · `https://share.termbase.app` · `https://termbase.app/downloads/manifest.json`
- **Self-Hosted Open-Source Mode:** `PROFILE=selfhosted` — **zero outbound calls to `*.termbase.app`**, zero telemetry, billing unmounted, completely air-gappable with customer's own OIDC/SAML IdP.

---

## 1. Deployment Profiles: One Binary, Two Profiles

`termbase-cloud` compiles into a single Go binary and ships as one open-source distroless OCI image (`ghcr.io/pixel-haven/termbase-cloud`). Startup behavior is strictly governed by `PROFILE=saas|selfhosted` with fail-fast environment validation:

| Module | `PROFILE=saas` (PixelHaven Hosted Cloud) | `PROFILE=selfhosted` (Air-Gapped / Enterprise Self-Hosted) |
| :--- | :--- | :--- |
| `internal/identity` | Email/Passkey + GitHub/Google/Apple OAuth | **OIDC Authorization Code + PKCE** (Keycloak, Authentik, Zitadel, Okta, Entra ID; SAML via IdP broker) |
| `internal/oauth` | Public OAuth2 PKCE clients (`termbase-{macos,ios,linux,windows,cli}`) + RFC 9207 `iss` + RFC 9728 metadata | Identical OAuth2 PKCE server scoped strictly to the self-hosted origin |
| `internal/devices` | Device registry, device approval & remote revocation | Identical device registry (unlimited devices per seat) |
| `internal/entitlements` | Signs Ed25519 `termbase-entitlement+jwt` tokens per paid Pro/Team/Org plan | Signs Ed25519 `termbase-entitlement+jwt` tokens using operator's own Ed25519 JWKS (unlocking all Personal + Org/Team Vault features!) |
| `internal/vaults` & `internal/orgs` | Personal Vault + Organizations + nested Team Vaults with RBAC (`owner`, `admin`, `member`, `readonly`) | Identical Personal + Org + Team Vaults + optional OIDC group-to-role mapping + `termbase-cloud bootstrap` initial owner claim CLI |
| `internal/sync` | E2EE Sync (`/v2/sync/*`) for `personal`, `org:<id>`, and `team:<id>` scopes | Identical E2EE Sync + org-wide policy toggles (`keySync`, `hookSync`, `sessionLogSync`) |
| `internal/audit` | Security, vault access, membership & billing audit log | Full compliance audit log (sign-ins, vault grants, key rotations, device approvals/revocations, role changes, policy edits) with JSON/CSV export |
| `internal/updates` | Serves Ed25519-signed OTA metadata (`termbase-update-v1`) from `https://termbase.app/downloads/manifest.json` | **Zero external calls** by default; serves operator's local `UPDATE_MANIFEST_FILE` or internal `UPDATE_MANIFEST_URL` only if configured |
| `internal/ai` | Optional rate-limited daily free **Cloudflare Workers AI** relay (`POST /v2/ai/free-complete`, zero prompt logging/storage) | **Disabled by default** (zero external calls unless operator explicitly sets `CF_AI_ACCOUNT_ID` + `CF_AI_API_TOKEN`) |
| `internal/billing` | **Swipe Merchants API** (`https://api.swipe.mv`) USD/MVR subscriptions (`LINK`, `QR`, `CONTACT` VPA), webhooks & account-free one-time **Donate** | **Strictly disabled & unmounted** (`404` / never initialized; zero external gateway calls) |

### Self-Hosted Operational Guarantees
- **Proxy-Safe Client IP Extraction:** Explicit `CLIENT_IP_MODE` (`none` | `xff` with trusted CIDRs | `header` with trusted CIDRs).
- **Migrations:** Forward-only PostgreSQL 18 SQL migrations (`termbase-cloud migrate up`) using native `uuidv7()`.
- **Health & Observability:** Structured JSON logs to stdout (with strict redaction of tokens/headers), `GET /healthz`, `GET /readyz`, and `termbase-cloud healthcheck` subcommand for distroless containers.
- **Strict Air-Gap Invariant:** Verified in CI integration tests by asserting zero outbound HTTP/DNS traffic during boot, login, sync, and update checks when `PROFILE=selfhosted`.

---

## 2. Canonical `/v2` HTTP API Surface (`core/openapi/v2.openapi.json`)

All JSON APIs use `application/json`; all errors conform to **RFC 9457 Problem Details** (`type`, `title`, `status`, `detail`, `code`); `429` responses include `Retry-After`.

### 2.1 Discovery & OAuth2 (`account.<domain>`)
- `GET /.well-known/oauth-protected-resource` (RFC 9728) & `GET /.well-known/openid-configuration` (RFC 9207 `iss` parameter)
- `GET /oauth/authorize` (PKCE `S256`, scopes `openid email offline_access app`)
- `POST /oauth/token` (auth code exchange + single-use rotating refresh tokens with reuse detection)
- `POST /oauth/revoke` (RFC 7009 token-family revocation)

### 2.2 Account, Devices & Entitlements (`/v2`)
- `GET /v2/me` — Signed-in profile, email verification status, server profile/capabilities, active orgs, teams, and vaults
- `GET /v2/devices` · `POST /v2/devices` · `PATCH /v2/devices/{device_id}` · `DELETE /v2/devices/{device_id}`
- `POST /v2/devices/{device_id}/entitlement` — Short-lived Ed25519 JWS (`typ: "termbase-entitlement+jwt"`), bound to `iss`, `aud: "termbase-app"`, `mid` (machine ID hash), `exp - iat <= 14 days` (or `<= 366 days` offline grace)
- `GET /v2/entitlement-keys` — Ed25519 JWKS (RFC 7517, `kid` = RFC 7638 thumbprint)

### 2.3 Organizations, Team Vaults & RBAC (`/v2/orgs`, `/v2/vaults`)
- **Vault Hierarchy:** Every user has a `personal` vault; an Organization owns an org-wide vault (`org:<org_id>`) plus zero or more nested **Team Vaults** (`team:<team_id>`).
- **Strict 4-Tier RBAC:**

| Role | Read Hosts / Keys / Snippets | Create / Edit Vault Items | Invite / Manage Members & Rotate Vault Key | Delete Vault / Billing / Org Settings |
| :--- | :---: | :---: | :---: | :---: |
| **`owner`** | ✅ | ✅ | ✅ | ✅ |
| **`admin`** | ✅ | ✅ | ✅ | Org/Vault settings (not Org delete/transfer) |
| **`member`** | ✅ | ✅ | ❌ | ❌ |
| **`readonly`** | ✅ (decrypt & connect only) | ❌ (`403` enforced server-side) | ❌ | ❌ |

- Endpoints:
  - `GET/POST /v2/orgs` · `GET/PATCH/DELETE /v2/orgs/{org_id}`
  - `GET/POST/PATCH/DELETE /v2/orgs/{org_id}/members/{member_id}` (role changes & removals require step-up auth `max_age=0` and trigger E2EE Vault Key rotation!)
  - `GET/POST /v2/orgs/{org_id}/teams` (creates a Team Vault with its own isolated E2EE Vault Key `VK` and sync scope `team:<team_id>`)
  - `GET/POST/PATCH/DELETE /v2/orgs/{org_id}/teams/{team_id}/members/{member_id}`
  - `GET/POST/DELETE /v2/orgs/{org_id}/invitations` · `POST /v2/invitations/{invitation_id}/accept`
  - `GET /v2/orgs/{org_id}/audit-events` — Paginated, filterable compliance audit log

### 2.4 Zero-Knowledge E2EE Sync Engine (`/v2/sync`)
- `GET /v2/sync/scopes` — Lists caller's authorized vault scopes (`personal`, `org:<id>`, `team:<id>`), caller RBAC role, `epoch`, `horizon` (highest revision), payload ceilings, poll interval (`60s` default + SSE/long-poll fast wake optional), idempotency TTL (`24h`), and vault policies. Supports `ETag` + `304 Not Modified`.
- `GET /v2/sync/scopes/{scope}/changes?cursor=&limit=` — Without cursor: consistent paged snapshot; with cursor: monotonic revision delta including tombstones. Wrong-epoch or expired cursor returns `422 cursor_expired`.
- `POST /v2/sync/scopes/{scope}/changes` — Requires **`Idempotency-Key`** + **DPoP proof** (Ed25519 device signing key `DSK`). Max **500 items/batch**, **256 KiB/record**, **4 MiB/request**. Enforces RBAC (blocks `readonly` writes with `403`), OCC `base_version`, and RFC 7396 merge patch; returns per-item `applied | conflict | rejected` (`secret_key`, `too_large`, `bad_kind`, `policy`, `readonly`).
- `PUT/DELETE /v2/sync/scopes/{scope}/stopped` — Report/clear device key-verification stop state.
- `DELETE /v2/sync/key-device` — Revoke current key device on Sign Out.

### 2.5 Ed25519-Signed OTA Updates (`/v2/updates`)
- `GET /v2/updates/check?platform={macos|linux|windows|ios}&arch={arm64|x64}&current_version={semver}`
  - Returns `{ update_available, latest_version, build_number, release_notes, artifact: { filename, download_url, size_bytes, sha256 }, signature_domain: "termbase-update-v1", signature_b64, signing_kid }`.
  - Clients verify the Ed25519 signature offline against pinned PixelHaven (or self-hosted operator) public keys **and** verify the downloaded binary's SHA-256 checksum before installing.

### 2.6 Billing, Donations & Free AI Relay (`PROFILE=saas` Only)
- **Swipe Merchants API (`internal/billing`):**
  - `GET /v2/pricing` — Live plan catalog in `USD` and `MVR` (Pro Monthly/Annual, Team/Org per-seat Monthly/Annual).
  - `POST /v2/billing/checkout` — Creates a Swipe payment (`LINK`, `QR`, or `CONTACT` VPA) in `USD` or `MVR`.
  - `GET /v2/billing/subscription` · `POST /v2/billing/webhooks/swipe` (HMAC-verified webhook activating/renewing entitlements idempotently).
  - `POST /v2/donations` · `GET /v2/donations/{id}` — Account-free one-time Swipe supporter donations (`MVR` or `USD`, optional supporter name & message).
- **Cloudflare Workers AI Free Daily Tier (`internal/ai`):**
  - `POST /v2/ai/free-complete` — Rate-limited daily free completion relay for the Inline AI Shell Composer (`@cf/qwen/qwen2.5-coder-32b-instruct` or configurable model). Enforces strict payload size limits and daily per-account/IP quota; **zero prompts or responses are persisted or logged**.

---

## 3. Suite `v1` (`tb1`) Zero-Knowledge E2EE Cryptography (`core/crates/tb-keys`)

Zero custom cryptographic primitives—100% standard RFC constructions over `aws-lc-rs`, with all key material wrapped in `zeroize::Zeroizing` / `secrecy::SecretBox`:

| Purpose | Standard Construction |
| :--- | :--- |
| **Asymmetric Key Wrapping** | HPKE Base Mode single-shot (RFC 9180): `DHKEM(X25519, HKDF-SHA256)` + `HKDF-SHA256` + `AES-256-GCM` |
| **Record & Secret Envelopes** | `AES-256-GCM` (96-bit CSPRNG nonce, 128-bit tag, ISO/IEC 7816-4 bucket padding `64..4096` B to reduce length leakage) |
| **Key Derivation** | `HKDF-SHA256` (RFC 5869) with length-prefixed domain separation: `LP("termbase/v1/<label>") \|\| LP("tb1") \|\| LP(origin)` |
| **Signatures & DPoP** | Pure `Ed25519` (RFC 8032) |
| **Hashes & Commitments** | `SHA-256` (FIPS 180-4) |

### 3.1 Key Hierarchy (Personal + Per-Vault Org/Team Isolation)
1. **Recovery Key (`R`):** 256 random bits + 24-bit checksum formatted as 56 Crockford Base32 characters (14 groups of 4). Never leaves user custody; shown once at genesis with a mandatory 2-group confirmation challenge.
2. **Identity Key (`IK`, Ed25519):** Derived ephemerally from `R` via HKDF (`termbase/v1/identity`); never persisted on any device. Certifies each Account Key version (`av`).
3. **Account Keys (`ASK` Ed25519, `AEK` X25519, version `av`):** Stored in each approved device's OS Keychain/Vault and sealed in the Recovery Blob under `R`. Rotates on device revocation or account recovery.
4. **Device Keys (`DSK` Ed25519 for DPoP & wrap signatures, `DEK` X25519):** Generated per install (`key_device_id` UUIDv4), stored `ThisDeviceOnly` in OS Keychain / Secret Service / Credential Manager. Never synced.
5. **Per-Vault Keys (`VK`, 256-bit symmetric, monotonically versioned `kv`):**
   - Each vault (`personal`, `org:<id>`, `team:<id>`) has its **own independent 256-bit `VK`**.
   - `VK` is HPKE-wrapped and Ed25519-signed individually to each authorized vault member's verified `AEK`.
   - **Backward-Chaining Key Ring:** Rotating `VK` (required when a member is removed, demoted, or a key is compromised) generates `VK_(v+1)` and seals `VK_v` inside a 36-byte Key Ring entry encrypted under `VK_(v+1)` so newly added members can decrypt historical vault records without linear key wrap explosion—while removed members cannot decrypt any record created or updated under `VK_(v+1)`.

### 3.2 Critical SSH/Vault Security Invariants
- **Destination-Bound Secret Envelopes:** Every SSH private key, certificate, passphrase, or host password stored in a `secret_envelope` encrypts:
  ```json
  {
    "v": 1,
    "secret_kind": "ssh_private_key | host_password | key_passphrase",
    "secret": "...",
    "dest": {
      "protocol": "ssh",
      "host": "10.0.4.12",
      "port": 22,
      "username": "deploy",
      "jump_chain_hash": "sha256:..."
    }
  }
  ```
  with immutable AAD `(origin, scope, parent_kind, record_id, secret_kind, kv)`. If a compromised sync server mutates a host's `hostname`, `port`, or `jump_chain` to redirect credentials to an attacker-controlled server, the client detects the `dest` mismatch and **refuses to release the credential**.
- **Approval-Required Field Classes (`tb-records`):** Every synced record field is strictly classified at compile time (unclassified fields fail CI tests):
  - `Inert`: display label, icon, group placement, notes, tags, terminal theme.
  - `ApprovalRequired`: `hostname`, `port`, `jump_chain`, `proxy_command`, `pre_connect_script`, `post_disconnect_script`, `startup_snippet`, weaker `safe_mode_level`, looser `ai_policy`, `agent_forwarding=true`. Changes to these fields from a remote sync peer highlight clearly and require local confirmation before first execution!
  - `DeviceOnly`: local OS file paths, local Keychain handles, window geometry, active local PTY sessions.
- **SAS Device Approval (Commit-then-Reveal):** Adding a new device `N` runs a 10-minute TTL SHA-256 commit-then-reveal protocol producing 5 EFF wordlist words (~64 bits) compared out-of-band on an existing approved device `A` before `A` certifies `N` and wraps `(ASK, AEK)`.
- **Teammate Key Verification:** Pin-on-first-use (TOFU) with loud key-change alerts, 6-word EFF fingerprint phrases (~77 bits), and scannable `TBF1:` QR codes.
- **Server-Side Defense-in-Depth:** `termbase-cloud` rejects any plaintext sync patch containing credential-like field names (`password`, `private_key`, `passphrase`, `secret`, `token`, `pem`) outside an opaque encrypted `secret_envelope` (`rejected: "secret_key"`).

---

## 4. Core PostgreSQL 18 Schema Blueprint (`cloud/migrations/`)

```sql
-- All primary keys use native PostgreSQL 18 uuidv7()
accounts           (id, email, display_name, email_verified_at, locked_at, created_at)
account_identities (id, account_id, provider, issuer, subject, encrypted_idp_refresh, last_revalidated_at)
devices            (id, account_id, machine_id_hash, install_id, platform, name, app_version, os_version, key_device_id, revoked_at, last_seen_at)
organizations      (id, name, slug, seat_limit, policy_json JSONB, created_at)
org_members        (id, organization_id, account_id, role, has_seat, invited_by, joined_at)
                   -- role CHECK (role IN ('owner', 'admin', 'member', 'readonly'))
teams              (id, organization_id, name, slug, created_at)
team_members       (id, team_id, account_id, role, added_by, joined_at)
                   -- role CHECK (role IN ('owner', 'admin', 'member', 'readonly'))
invitations        (id, organization_id, team_id, email, role, token_hash, expires_at, accepted_at)
sync_scopes        (id, scope_type, owner_id, epoch, epoch_revision, head_revision, updated_at)
                   -- scope_type IN ('personal', 'org', 'team')
sync_records       (scope_id, kind, record_id, version, revision, fields JSONB, deleted_at, updated_by, updated_device, updated_at)
                   -- PK (scope_id, kind, record_id), INDEX (scope_id, revision)
idempotency_keys   (account_id, scope_id, key, request_sha256, status_code, response_body JSONB, expires_at)
subscriptions      (id, account_id, organization_id, plan_code, billing_cycle, currency, status, swipe_tx_id, current_period_end, updated_at)
donations          (id, currency, amount_minor, payment_type, swipe_tx_id, status, supporter_name, message, created_at)
audit_events       (id, organization_id, actor_account_id, actor_device_id, action, target_type, target_id, metadata JSONB, ip_addr, created_at)
```

---

## 5. Self-Hosted Reference Deployments (`cloud/deploy/`)

Ship two turnkey open-source templates inside `cloud/deploy/`:
1. **Docker Compose (`cloud/deploy/docker-compose.yml`):** `postgres:18-alpine` + `termbase-cloud` (`PROFILE=selfhosted`, automatic `migrate up` + `serve`) + optional Caddy TLS reverse proxy—live in under 2 minutes.
2. **Kubernetes Helm Chart (`cloud/deploy/helm/termbase-cloud/`):** Stateless Deployment, pre-upgrade migration Job hook, Secret/ExternalSecret key injection, HPA, and strict air-gap `NetworkPolicy` blocking all external egress by default.
