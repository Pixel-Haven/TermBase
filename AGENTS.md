# TermBase — Workspace Engineering Guide (`AGENTS.md`)

**TermBase** is an open-source (Apache-2.0), clean-room native SSH, SFTP, Mosh, Telnet, Serial, and Zero-Knowledge E2EE Vault platform built by **PixelHaven** (`https://termbase.app`), engineered with the exact same core-first philosophy, native speed, and visual discipline as PixelHaven's **QryBase** (`https://qrybase.dev`).

Read the relevant specification documents in `docs/` before creating or modifying any module:

- Product scope, protocol matrix, hosting model, pricing, and acceptance criteria: `docs/PRD.md`
- Monorepo layout, Rust core crate boundaries, terminal emulator pipeline, and FFI contracts: `docs/ARCHITECTURE.md`
- Go + PostgreSQL 18 backend (`termbase-cloud`), `/v2` API, Org/Team Vaults, Billing, OTA, and Suite `v1` (`tb1`) E2EE crypto: `docs/CLOUD_AND_SYNC_SPEC.md`
- Brand kit, pure-neutral charcoal color contract, and modern Termius-class spatial UI/UX parity spec: `docs/DESIGN_SYSTEM.md`
- Phased delivery milestones (`M0` → `M6`) and definitions of done: `docs/ROADMAP.md`

---

## Non-Negotiable Engineering Rules

1. **Strict Clean-Room Rule (IP Hygiene):**
   - **NEVER** copy, paste, decompile, reverse-engineer, or port source files, binaries, icons, assets, schemas, or comments from Termius, Tabby, SecureCRT, Royal TSX, or any proprietary or license-incompatible terminal/SSH client.
   - All Rust, Go, Swift, C#, HTML/CSS/JS, SQL, and visual assets in this repository MUST be authored cleanly from scratch against open RFCs, public documentation, and the specifications in `docs/`.
2. **Core-First Native Architecture (`core/` — Zero Electron, Zero WebView Terminals):**
   - **100% of business and protocol logic** lives once inside `core/` (`termbase-core` Rust workspace): SSHv2 (`russh`), SFTP (local↔remote & remote↔remote), Mosh, Telnet, Serial, local PTY, VT100/xterm-256color/truecolor terminal state emulator, Port Forwarding (`-L`/`-R`/`-D`), Jump Hosts/ProxyJump/AWS SSM/`kubectl exec`, Snippets + MultiExec broadcast, pre-connect/post-disconnect hook orchestration, `~/.ssh/config`/Termius/PuTTY importers, Production Safe Mode command guard, Suite `v1` (`tb1`) E2EE cryptography, Personal + Org/Team Sync engine, Inline AI Shell Composer, CLI (`termbase`), and local MCP server.
   - Platform shells (`apple/`, `linux/`, `windows/`) are thin, strictly native UI and terminal rendering layers consuming `core/` via direct Cargo linking (`linux/`) or UniFFI + zero-copy C Terminal/SFTP ABI (`apple/`, `windows/`). **Never embed Electron, Chromium, or WebView-based terminals (`xterm.js`).**
3. **Pure Neutral Charcoal UI Contract (ZERO Blue-Grey):**
   - Dark mode surfaces MUST use pure `R = G = B` neutral charcoal grays (`#191919`, `#1D1D1D`, `#1E1E1E`, `#222222`, `#232323`, `#2A2A2A`, `#333333`). Never introduce Tailwind slate, navy, or blue-grey tints.
   - Light mode surfaces MUST use pure neutral white/gray (`#FFFFFF`, `#F5F5F5`, `#F9F9F9`, `#EBEBEB`, `#DCDCDC`).
   - Workspace and tab environment accents are driven by the active host's environment classification (`PRODUCTION` crimson `#7A0909`/`#E5484D`, `STAGING` amber `#78350F`/`#D97706`, `LOCAL` emerald `#134E2A`/`#22C55E`).
   - UI geometry, keyboard shortcuts, and visual hierarchy MUST remain consistent across macOS, Linux, and Windows.
4. **Termius-Class Spatial Ergonomics & Responsiveness:**
   - Top horizontal tab strip with pinned `Vaults` launcher tab + open Terminal tabs, SFTP tabs, Port Forwarding dashboard, and saved multi-pane Workspaces (`⌘W`/`Ctrl+W` closes active tab, with confirmation before closing the last window; newly opened tabs auto-select).
   - Horizontal and vertical split panes (up to 16 panes per workspace tab), global `⌘K` (`Ctrl+K`) Command Palette, hierarchical `Vaults → Groups → Hosts`, dedicated Keychain, dual-pane drag-and-drop SFTP, visual Port Forwarding manager/wizard, Snippets + MultiExec broadcast bar, and Inline AI Shell Composer (`⌘⇧K` / `Ctrl+Shift+K`).
   - **Non-blocking async I/O everywhere:** DNS resolution, SSH handshakes, SFTP listings, tunnel binds, vault sync, and OTA checks MUST run off the UI thread with subtle background progress indicators.
   - **Visible OTA update feedback:** Manual update checks MUST always surface explicit UI feedback (checking, up to date, update available with signed release notes, or clear error)—never fail or succeed silently.
   - **Guaranteed hook teardown:** Pre-connect/post-disconnect scripts and active tunnels MUST be tracked via an OS lifecycle ledger so teardown executes cleanly on tab close, app quit, and crash/force-quit recovery.
5. **Dual-Mode Hosting Integrity (`PROFILE=saas|selfhosted`):**
   - Native apps default out-of-the-box to PixelHaven's managed **TermBase Cloud** (`https://api.termbase.app` / `https://account.termbase.app`).
   - Users MUST be able to switch to any self-hosted `termbase-cloud` HTTPS origin at runtime in Account/Welcome settings (or via MDM policy) without rebuilding binaries.
   - Self-hosted deployments (`PROFILE=selfhosted`) MUST run **completely air-gapped**: zero outbound calls to `*.termbase.app`, zero telemetry, billing routes unmounted, and Cloudflare AI relay disabled unless explicitly configured by the operator.
6. **Zero-Knowledge Security, Production Safe Mode & Apple Keychain Hygiene:**
   - SSH private keys, certificates, passphrases, host passwords, snippets, and vault records leave a device **only** inside **Suite `v1` (`tb1`) E2EE envelopes** (`HPKE X25519` + `AES-256-GCM` + `Ed25519` signatures + `HKDF-SHA256`).
   - Never log private keys, passwords, tokens, recovery keys, or session command secrets. Wrap all sensitive buffers in `secrecy` / `zeroize` in Rust and explicitly zeroize buffers in Go.
   - **Production Safe Mode** MUST evaluate commands before transmission to the remote PTY on protected hosts (`rm -rf`, `mkfs`, `dd`, `shutdown`, `reboot`, `kubectl delete`, `DROP DATABASE`, custom regex rules) and require explicit confirmation (with optional biometric Touch ID / Face ID / Windows Hello / Polkit verification).
   - **Apple Signing & Keychain Access-Group Hygiene:** macOS release builds MUST use Developer ID signing with designated requirement pinned to bundle ID + Apple CA + Team OU and a consistent Keychain access group (`<TEAM_ID>.app.termbase.shared`) so OTA updates never trigger repeated macOS Keychain access prompts.
7. **Strict Cross-Platform 1:1 UI/UX & Feature Parity (ZERO Half-Assing):**
   - **EVERY platform — macOS, Windows, Linux, and all future platforms including mobile (iOS, iPadOS, Android) — MUST achieve full 1:1 parity in both UI/UX and functionality.**
   - **NEVER** half-ass, stub, placeholder, defer, or ship a stripped-down version of any feature on Windows, Linux, or mobile while implementing the full version only on macOS (or vice versa).
   - Every new screen, modal, protocol, tab type, split-pane capability, terminal/RDP canvas feature, SFTP transfer action, tunnel control, Safe Mode guard, AI composer, Command Palette, Org/Team Vault workflow, Settings panel, theme mode, keyboard shortcut, and native installer MUST be implemented to the same complete standard across ALL platforms in the same effort—never as a static text placeholder or "coming soon" stub.
   - Every desktop platform MUST ship real native installers (macOS `.dmg` + `.zip`, Windows setup `.exe` + portable `.zip`, Linux `.deb`, `.rpm`, `.AppImage`, and `.tar.gz`), with the primary GUI binary cleanly named and smoke-tested in CI so it always launches its full native UI (never confused with the headless CLI binary).

---

## Planned Monorepo Layout

```text
TermBase/
├── AGENTS.md                 # Workspace engineering rules (this file)
├── README.md                 # Public overview, architecture summary & quickstart
├── LICENSE                   # Apache License 2.0
├── Cargo.toml                # Root Rust workspace (core/crates/*)
├── brand/                    # Vector SVG masters, generated platform icons & mockups
├── docs/                     # PRD, Architecture, Cloud/Sync, Design System, Roadmap
├── core/                     # Shared clean-room Rust workspace (termbase-core + UniFFI/C ABI)
│   ├── openapi/              # Canonical v2.openapi.json shared with cloud/
│   └── crates/               # Modular zero-UI Rust crates (tb-*)
├── cloud/                    # Go + PostgreSQL 18 modular monolith (termbase-cloud)
├── apple/                    # Native macOS (AppKit/SwiftUI) + iOS/iPadOS (SwiftUI) apps
├── linux/                    # Native Linux app (Rust + GTK 4 + libadwaita)
├── windows/                  # Native Windows app (C# + WinUI 3 + Native AOT)
├── web/                      # termbase.app Cloudflare Pages site, demo, benchmarks, portal, docs
└── .github/workflows/        # Multi-OS CI (Apple, Linux, Windows, Cloud, Web)
```

---

## Quality & Testing Gates (Required Before Merging)

- **Rust (`core/`):**
  - `cargo fmt --check`
  - `cargo clippy --all-targets -- -D warnings`
  - `cargo test`
  - **Strict production crate lint:** Deny `unwrap()`, `expect()`, and `panic!()` in all non-test library code (`#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]`); return typed errors with stable error codes.
- **Go (`cloud/`):**
  - `gofmt -l .` (clean)
  - `golangci-lint run`
  - `go test -race ./...` (including integration tests against containerized PostgreSQL 18 for migrations, OAuth2 PKCE, Personal/Org/Team E2EE Sync OCC, RBAC, Swipe billing, OTA verification, and air-gap `PROFILE=selfhosted` assertions).
- **Apple (`apple/`):**
  - `swift test` across `TermBaseKit` + `TermBaseMac` / `TermBaseMobile` + codesign designated-requirement & Keychain access-group verification in release bundling scripts.
- **Linux (`linux/`) & Windows (`windows/`):**
  - Native GTK 4 (`cargo test` / `clippy`) and WinUI 3 Native AOT build + FFI interop smoke tests in GitHub Actions.
- **Crypto & API Contracts:**
  - Known-Answer Test (KAT) vectors for Suite `v1` (`tb1`) HPKE, Ed25519, Key Ring chaining, destination-bound envelopes, and SAS verification.
  - OpenAPI `v2.openapi.json` schema & round-trip conformance tests shared between `cloud/` and `core/`.
- **Web (`web/`):**
  - Static link/HTML/JS validation, `_worker.js` routing tests, and honest multi-OS benchmark reproduction scripts.
- **Commits:**
  - Conventional Commits (`feat(core): ...`, `fix(apple): ...`, `docs(spec): ...`). Never commit secrets, `.env` files, private keys, or signing certificates.
