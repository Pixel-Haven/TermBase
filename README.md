# TermBase

> **Connect at native speed. Own the vault.**  
> An open-source, clean-room native SSH, SFTP, Mosh, Telnet, Serial & Zero-Knowledge E2EE Vault client built by **PixelHaven** ([termbase.app](https://termbase.app)).

---

## Overview

**TermBase** is a clean-room, multi-platform native alternative to **Termius** built for **macOS, iOS, iPadOS, Linux, and Windows** using the exact same engineering philosophy, pure-neutral design contract, and self-hostable cloud architecture as PixelHaven's **QryBase** ([qrybase.dev](https://qrybase.dev)):

- **100% Native UI, Zero Electron / Zero WebView Terminals:** Shared Rust engine (`core/`) powering native AppKit/SwiftUI + Metal/CoreText (`apple/`), GTK 4 + libadwaita (`linux/`), and WinUI 3 Native AOT + Direct2D (`windows/`).
- **Complete Protocol & Ops Workbench:** SSHv2, dual-pane SFTP (local↔remote & remote↔remote), Mosh, Telnet, Serial, local PTY, visual Port Forwarding (`-L`/`-R`/`-D`), multi-hop `ProxyJump` / AWS SSM / `kubectl exec`, Snippets + MultiExec broadcast, pre-connect/post-disconnect hooks with guaranteed teardown, Production Safe Mode command guard, and Inline AI Shell Composer (`⌘⇧K`).
- **Zero-Knowledge E2EE Personal + Org/Team Vault Sync (Suite `v1` / `tb1`):** HPKE `X25519` + `AES-256-GCM` + `Ed25519` signatures, destination-bound secret envelopes, SAS device approval, per-vault key wrapping, and RBAC (`Owner` / `Admin` / `Member` / `ReadOnly`).
- **Dual-Mode Cloud Backend (`cloud/`):** Defaults out of the box to PixelHaven's managed **TermBase Cloud** (`https://api.termbase.app`), or switch at runtime to your own completely air-gapped self-hosted **Go + PostgreSQL 18** `termbase-cloud` instance (`PROFILE=selfhosted`) with zero external calls.
- **100% Free & Open Source (Apache-2.0):** Every core client protocol, importer (`~/.ssh/config`, Termius JSON/CSV, PuTTY), AI BYOK composer, CLI, and local MCP server works locally offline with no forced login.

---

## Documentation Index

| Document | Purpose |
| :--- | :--- |
| [AGENTS.md](AGENTS.md) | Clean-room rules, architecture invariants, and CI quality gates |
| [docs/PRD.md](docs/PRD.md) | Product requirements, protocol & feature matrix, hosting/pricing model, benchmarks |
| [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) | Shared Rust workspace (`termbase-core`), terminal emulator pipeline, FFI & native shells |
| [docs/CLOUD_AND_SYNC_SPEC.md](docs/CLOUD_AND_SYNC_SPEC.md) | `termbase-cloud` (Go + PostgreSQL 18), `/v2` API, Org/Team Vaults, Suite `v1` E2EE, Billing & OTA |
| [docs/DESIGN_SYSTEM.md](docs/DESIGN_SYSTEM.md) | Pure-neutral charcoal palette, Termius-class spatial layout, mobile UX & keymap |
| [docs/MCP.md](docs/MCP.md) | Local MCP server (`termbase mcp serve`) setup for Claude, Cursor, Antigravity & Codex (zero Keychain access) |
| [docs/ROADMAP.md](docs/ROADMAP.md) | Phased engineering milestones (`M0` → `M6`) and exit criteria |

---

## Planned Repository Structure

| Path | Description |
| :--- | :--- |
| `core/` | Shared clean-room Rust workspace (`tb-core`, `tb-term`, `tb-ssh`, `tb-sftp`, `tb-mosh`, `tb-serial`, `tb-tunnel`, `tb-safemode`, `tb-keys`, `tb-sync`, `tb-import`, `tb-ai`, `tb-mcp`, `tb-cli`, `tb-ffi`) + `core/openapi/v2.openapi.json` |
| `cloud/` | Go + PostgreSQL 18 modular monolith (`termbase-cloud`, `PROFILE=saas\|selfhosted`), Docker Compose & Helm chart |
| `apple/` | Native macOS (AppKit/SwiftUI) + iOS/iPadOS (SwiftUI) apps with Developer ID signing & Keychain access-group hygiene |
| `linux/` | Native Linux app (Rust + GTK 4 + libadwaita) |
| `windows/` | Native Windows app (C# + WinUI 3 + Native AOT) |
| `web/` | Static Cloudflare Pages site (`termbase.app`): interactive workbench demo, honest multi-OS benchmarks, docs, USD/MVR pricing, Account/Org portal, Donate, and AI Agents / MCP guide |

---

## Code Signing Policy

Free code signing provided by [SignPath.io](https://signpath.io/), certificate by [SignPath Foundation](https://signpath.org/).

- **Windows:** Authenticode signing via SignPath Foundation (`Pixel-Haven/TermBase` GitHub Actions provenance).
- **macOS:** Signed with Apple Developer ID (`PIXEL HAVEN PVT LTD`, Team `7F88H7T599`) and notarized by Apple.
- **Linux:** OpenPGP-signed releases (embedded RPM signatures + detached `.asc` signatures on packages and `SHA256SUMS.txt.asc`) with key fingerprint `1EC1 B293 C9F2 216F 8F2B A7B9 C750 5A6C 1D3F 7ED1` ([`https://termbase.app/gpg.asc`](https://termbase.app/gpg.asc)).
- **Privacy:** This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it.

See [CODE_SIGNING_POLICY.md](CODE_SIGNING_POLICY.md) for full signing roles, verification commands, and security details.

---

## License

Apache License 2.0 — see [LICENSE](LICENSE).
