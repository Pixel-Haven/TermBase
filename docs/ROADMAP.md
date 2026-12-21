# TermBase — Phased Engineering Roadmap

- **Publisher:** PixelHaven (`https://termbase.app`)
- **Strategy:** Build clean-room foundations bottom-up (`core/` + `cloud/`), establish macOS as the flagship native Metal/CoreText visual reference, expand to Linux, Windows, and iOS/iPadOS on the exact same Rust core, then harden Org/Team Vaults, AI/MCP, Benchmarks, and signed GA distribution.

---

## Milestone 0: Project Foundation, Tooling & OpenAPI Contract (`M0`)

**Goal:** Lock repository structure, CI guardrails, brand assets, and canonical `/v2` API schema before writing application code.

- [x] Initialize `/Users/ncodex/Development/PixelHaven/TermBase` (`git init -b main`), Apache-2.0 `LICENSE`, `AGENTS.md`, `README.md`, and complete `docs/` specification suite.
- [x] Design TermBase pure-neutral anodized carbon + emerald SVG brand icon masters (`brand/icons/`; platform `.icns`, `.ico`, Xcode `AppIcon.appiconset`, and Linux hicolor raster exports generated in M3/M4 packaging).
- [x] Author canonical `core/openapi/v2.openapi.json` shared by `cloud/` (Go server) and `core/crates/tb-cloud-api` (Rust client).
- [x] Scaffold root Cargo workspace (`Cargo.toml`, `rust-toolchain.toml`, `deny.toml`, workspace `#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]`) and Go module (`cloud/go.mod`).
- [x] Configure GitHub Actions CI workflows across `core`, `cloud`, `apple`, `linux`, `windows`, and `web`.

**Exit Criteria:** Empty Rust workspace and Go module pass `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `go test -race ./...`, and OpenAPI validation cleanly in CI.

---

## Milestone 1: `termbase-cloud` — Go + PostgreSQL 18 Modular Monolith (`M1`)

**Goal:** Turnkey dual-mode backend (`PROFILE=saas|selfhosted`) powering Personal + Org/Team E2EE Sync, Audit Logs, OTA updates, Swipe Billing, and optional Cloudflare AI relay.

- [x] Forward-only PostgreSQL 18 SQL migrations (`uuidv7()` PKs for accounts, devices, organizations, teams, RBAC members, invitations, sync scopes/records, idempotency keys, subscriptions, donations, audit events).
- [x] `internal/identity` + `internal/oauth`: OAuth2 Authorization Code + PKCE (`S256`), RFC 9207 `iss`, RFC 9728 discovery, upstream OIDC integration for `PROFILE=selfhosted`, and `termbase-cloud bootstrap` owner CLI.
- [x] `internal/devices` + `internal/entitlements`: Device registry, Ed25519 JWKS (`/v2/entitlement-keys`), signed `termbase-entitlement+jwt` issuance.
- [x] `internal/orgs` + `internal/vaults` + `internal/sync`: Personal + Org + Team Vault scopes with strict 4-tier RBAC (`owner`/`admin`/`member`/`readonly`), `/v2/sync/scopes` & `/changes` (OCC `base_version`, RFC 7396 merge patch, 24h `Idempotency-Key`, DPoP verification, server-side plaintext secret-key rejection, SAS device approval state machine).
- [x] `internal/audit`: Structured compliance audit log across auth, vaults, membership, device revocations, and policy edits.
- [x] `internal/updates`: Ed25519-signed OTA check endpoint (`termbase-update-v1`), zero egress in `PROFILE=selfhosted` unless custom mirror configured.
- [x] `internal/billing` (Swipe Merchants API USD/MVR subscriptions + account-free Donate, strictly unmounted in `PROFILE=selfhosted`) & `internal/ai` (Cloudflare Workers AI daily free relay, zero persistence, disabled by default in `PROFILE=selfhosted`).
- [x] Multi-arch distroless `Dockerfile`, `cloud/deploy/docker-compose.yml`, and Kubernetes Helm chart (`cloud/deploy/helm/termbase-cloud/`) with air-gap `NetworkPolicy`.

**Exit Criteria:** `docker compose up` boots a full self-hosted `termbase-cloud` locally; `go test -race ./...` passes full integration tests against PostgreSQL 18 (including air-gap zero-egress assertions for `PROFILE=selfhosted`).

---

## Milestone 2: `termbase-core` — Clean-Room Rust Protocols, Terminal & E2EE (`M2`)

**Goal:** Complete UI-free engine powering every OS shell.

- [x] `tb-core` & `tb-term`: Clean-room VT100/xterm-256color/24-bit Truecolor emulator (ring scrollback, reflow, SGR, Unicode grapheme/CJK width, OSC 7/8/52/133, `DEC 2026` synchronized output, dirty-row bitset, scrollback search).
- [x] Protocol transports: `tb-ssh` (`russh` over `aws-lc-rs`, pubkey/cert/FIDO2/2FA/agent, strict host-key pinning, multiplexing), `tb-sftp` (pipelined local↔remote & direct remote↔remote streaming, chmod, atomic remote edit), `tb-mosh`, `tb-telnet`, `tb-serial`, `tb-pty`.
- [x] `tb-jump`, `tb-tunnel` (`-L`/`-R`/`-D` SOCKS5 with live telemetry), `tb-hooks` (pre-connect/post-disconnect with crash/force-quit PID/PGID teardown ledger), and `tb-snippets` (parameterized templates + MultiExec broadcast).
- [x] `tb-safemode`: Destructive command analyzer (`rm -rf`, `mkfs`, `dd`, `shutdown`, `kubectl delete`, `DROP DATABASE`, custom regex) + risk verdicts.
- [x] `tb-import`: `~/.ssh/config` (with `Include` globs), Termius JSON/CSV, and PuTTY session/key importers.
- [x] `tb-keys` (zero-I/O Suite `v1` / `tb1` HPKE X25519 + AES-256-GCM + Ed25519 + backward-chaining Key Ring + destination-bound secret envelopes + SAS/QR KAT vectors), `tb-records`, `tb-storage`, `tb-cloud-api`, `tb-account`, and `tb-sync` (live integration tested against `M1` `termbase-cloud`).
- [x] `tb-ai` (BYOK OpenAI/Gemini/Claude/Ollama + Cloudflare free daily tier), `tb-mcp` (local authenticated MCP server with Safe Mode gate), `tb-cli` (`termbase`), and `tb-ffi` (UniFFI + Zero-Copy C Terminal Frame ABI).

**Exit Criteria:** All Rust crates pass `fmt`, `clippy -D warnings`, unit/property tests, Suite `v1` KAT vectors, live SSH/SFTP/tunnel containerized tests, and live E2EE Personal + Org/Team sync round-trips against `termbase-cloud`.

---

## Milestone 3: macOS Flagship Native App (`M3`)

**Goal:** Ship the daily-driver macOS reference app (`apple/Sources/TermBaseMac`) matching `docs/DESIGN_SYSTEM.md` pixel-for-pixel.

- [x] Pure-neutral charcoal Dark & Light themes (`#191919`–`#232323` / `#FFFFFF`–`#F5F5F5`) + dynamic environment chrome (`PRODUCTION`, `STAGING`, `LOCAL`).
- [x] Native `Metal` / `CoreText` terminal renderer consuming `tb-ffi` zero-copy dirty-row snapshots at 120 FPS.
- [x] Horizontal tab strip (`Vaults` launcher + auto-selected session tabs + `⌘W` last-window confirmation), 16-pane split Workspaces, global `⌘K` Command Palette, hierarchical `Vaults → Groups → Hosts`, dedicated Keychain, dual-pane drag-and-drop SFTP (local↔remote & remote↔remote), visual Port Forwarding manager/wizard, Snippets + MultiExec broadcast bar, Production Safe Mode sheet (with Touch ID), and Inline AI Shell Composer (`⌘⇧K`).
- [x] Non-blocking async connection/sync loading indicators + visible Ed25519-signed OTA update checker.
- [x] Standalone Developer ID signed & notarized `TermBase.app` + DMG bundler pinning `codesign` designated requirement (`Bundle ID + Apple CA + Team OU`) and consistent Keychain access group (`<TEAM_ID>.app.termbase.shared`) so updates never re-prompt for Keychain access.

**Exit Criteria:** `swift test` green; verified zero Keychain re-prompt across consecutive signed DMG updates; cold start `< 250 ms` and idle RSS `< 65 MB` on Apple Silicon.

---

## Milestone 4: Native Linux, Windows & iOS/iPadOS Apps (`M4`)

**Goal:** Deliver native daily-driver parity across all remaining OSes over the exact same `termbase-core`.

- [x] **Linux (`linux/`):** Native Rust + GTK 4 + libadwaita + GSK/Pango terminal renderer, direct Cargo linking to `core/`, Secret Service (`oo7`), Polkit Safe Mode, Flatpak (`app.termbase.TermBase.yml`), `.deb`, `.rpm`, and AppImage builds in CI.
- [x] **Windows (`windows/`):** Native C# + WinUI 3 (Native AOT) + Direct2D/DirectWrite terminal renderer over `[LibraryImport("tb_ffi")]`, Windows Credential Manager, Windows Hello Safe Mode, signed MSIX & Winget packaging in CI.
- [x] **iOS & iPadOS (`apple/Sources/TermBaseMobile`):** SwiftUI universal app over shared `TermBaseKit` + `XCFramework`, customizable Extra Keys bar, Spacebar/screen drag trackpad, double-tap Tab, hardware keyboard support, Secure Enclave SSH keys + Face ID, and mobile SFTP.

**Exit Criteria:** Green CI builds and smoke tests for macOS, iOS, Linux, and Windows; cross-OS E2EE Vault sync verified live between macOS, Linux, Windows, and iOS.

---

## Milestone 5: Cloud Transports, Org/Team Vault Polish & AI/MCP (`M5`)

**Goal:** Complete advanced SRE/team workflows and agent integrations.

- [x] Production-hardened **AWS SSM Session Manager** & **`kubectl exec`** interactive terminal transports + auto-discovery wizards.
- [x] Full **Org & Team Vault** management UX inside native apps and web Account Portal (`Owner`/`Admin`/`Member`/`ReadOnly` grants, member removal → automatic Vault Key `VK` rotation, SAS teammate verification, Audit Log viewer).
- [x] Local **MCP Server (`termbase mcp`)** + CLI polish with interactive Safe Mode approval prompts for Claude Code, Cursor, Codex, and Antigravity.

**Exit Criteria:** End-to-end automated tests verifying member removal blocks access to newly rotated vault records, AWS SSM / `kubectl` session execution, and MCP Safe Mode write gating.

---

## Milestone 6: `termbase.app` Web Launch, Honest Multi-OS Benchmarks & Security Audit (`M6`)

**Goal:** Launch `https://termbase.app` on Cloudflare Pages and `https://api.termbase.app` on Coolify, backed by transparent benchmarks and third-party crypto review.

- [x] Static Cloudflare Pages site (`web/`):
  - Pure-neutral marketing home with **interactive terminal / SFTP / port-forwarding demo workbench**.
  - **Honest multi-OS (`macOS | Linux | Windows`) benchmarks** vs. Termius, Tabby, SecureCRT, and Royal TSX (open benchmark harness script in `benchmarks/`, transparent reporting including ties).
  - Docs (`docs.html`), USD/MVR Pricing (`pricing.html`), Account & Org/Team Portal (`portal.html`), account-free Swipe Donate (`donate.html`), and AI Agents / MCP Guide (`agents.html`, `llms.txt`, `llms-full.txt`).
  - `_worker.js` routing `/downloads/*` to GitHub Releases `v*` + Ed25519-signed `manifest.json`.
- [ ] Production Coolify deployment (`termbase-cloud` + `termbase-postgres` on PixelHaven Coolify + Cloudflare DNS for `termbase.app`) — ready in `docs/PROD_READINESS.md`, awaiting operator go-live confirmation.
- [ ] External cryptographic review of Suite `v1` (`tb1`) E2EE (`tb-keys`), SBOM + signed release provenance before v1.0 GA.
