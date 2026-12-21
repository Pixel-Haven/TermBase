# TermBase — Clean-Room System Architecture

- **Product:** TermBase by PixelHaven (`https://termbase.app`)
- **Core Stack:** Rust (`core/`) · Go + PostgreSQL 18 (`cloud/`) · Swift 6 / AppKit + SwiftUI (`apple/`) · Rust / GTK 4 + libadwaita (`linux/`) · C# / WinUI 3 Native AOT + Direct2D (`windows/`) · Static HTML/CSS/JS on Cloudflare Pages (`web/`)

---

## 1. Architectural Philosophy: Core-First, Zero Electron, Native Renderers

TermBase eliminates both Electron bloat and multi-language drift:

1. **Zero Electron, Zero WebView Terminals:** Every platform renders terminal glyph atlases and UI chrome natively (`Metal`/`CoreText` on macOS & iOS, `GSK`/`Pango` on Linux, `Direct2D`/`DirectWrite` on Windows).
2. **100% Unified Core (`core/`):** Every protocol (SSHv2, SFTP, Mosh, Telnet, Serial, Local PTY), the VT100/xterm-256color/truecolor terminal state machine, Port Forwarding, ProxyJump/SSM/`kubectl`, Snippets/MultiExec, Safe Mode guard, Hook lifecycle watchdog, Importers, Suite `v1` (`tb1`) E2EE crypto, Personal/Org/Team Sync, AI Composer, CLI, and MCP server live **once** in Rust.
3. **Single Crypto Provider (`aws-lc-rs`):** Every SSH handshake, TLS connection (`rustls`), HPKE/AES-GCM vault envelope, Ed25519 signature, and DPoP proof routes through `aws-lc-rs` + `rustls-native-certs`—no OpenSSL/ring duplication and full corporate root CA trust.

```mermaid
flowchart TB
    subgraph Shells["Thin Native UI & GPU Terminal Renderers (Zero Protocol / Crypto Logic)"]
        MAC["macOS\nSwift 6 · AppKit + SwiftUI · Metal/CoreText"]
        IOS["iOS & iPadOS\nSwift 6 · SwiftUI · Metal/CoreText + Extra Keys"]
        LIN["Linux\nRust · GTK 4 + libadwaita · GSK/Pango"]
        WIN["Windows\nC# · WinUI 3 (Native AOT) · Direct2D/DirectWrite"]
    end

    subgraph Bridge["FFI & High-Throughput Terminal Seam"]
        UNIFFI["UniFFI Async API\n(Vaults, Hosts, SFTP Queue, Tunnels, Sync, AI, Safe Mode)"]
        CABI["Zero-Copy C Terminal Frame ABI (tb-ffi)\n(Dirty-Row Packed Cell Slices · Input Bytes · Resize)"]
    end

    subgraph Core["core/ — Clean-Room Rust Workspace (termbase-core)"]
        DOMAIN["tb-core\n(Vault/Group/Host Models, Env Colors, Keymaps, Error Codes)"]
        TERM["tb-term\n(VT100/xterm-256color/Truecolor Grid, Scrollback, OSC 7/8/52/133, Search)"]
        PROTO["tb-ssh · tb-sftp · tb-mosh · tb-telnet · tb-serial · tb-pty"]
        NET["tb-tunnel (-L/-R/-D) · tb-jump (ProxyJump/SSM/kubectl) · tb-hooks"]
        OPS["tb-snippets (MultiExec) · tb-safemode · tb-import"]
        STORE["tb-storage & tb-records\n(Atomic 0600 Store, SQLite WAL Logs/History, 3-Way Record Merge)"]
        SYNC["tb-keys (Suite tb1) · tb-cloud-api · tb-account · tb-sync"]
        EXT["tb-ai · tb-mcp · tb-cli"]
    end

    subgraph Cloud["cloud/ — termbase-cloud (Go + PostgreSQL 18 Modular Monolith)"]
        API["api.termbase.app/v2 & account.termbase.app\n(or any Air-Gapped Self-Hosted HTTPS Origin)"]
    end

    MAC & IOS & WIN --> UNIFFI & CABI
    LIN --> DOMAIN & TERM & PROTO & NET & OPS & SYNC & EXT
    UNIFFI & CABI --> DOMAIN & TERM & PROTO & NET & OPS & SYNC & EXT
    PROTO --> DOMAIN
    NET --> PROTO & DOMAIN
    OPS --> TERM & PROTO & DOMAIN
    SYNC -->|"HTTPS /v2 + Bearer + DPoP"| API
```

---

## 2. Monorepo Directory Topology

```text
TermBase/
├── AGENTS.md
├── README.md
├── LICENSE                       # Apache-2.0
├── Cargo.toml                    # Root Rust workspace (core/crates/*)
├── rust-toolchain.toml           # Pinned stable Rust toolchain
├── deny.toml                     # cargo-deny license, advisory & dependency guardrails
├── brand/
│   ├── icons/                    # Vector SVG masters & generated .icns/.ico/AppIcon/hicolor
│   └── mockups/                  # Approved visual identity & UI specs
├── docs/                         # PRD, Architecture, Cloud/Sync, Design System, Roadmap
├── core/
│   ├── openapi/v2.openapi.json   # Canonical /v2 API contract shared with cloud/
│   └── crates/
│       ├── tb-core/              # Zero workspace deps: Vault/Group/Host/Keychain/Tunnel/Workspace models, Env, Errors
│       ├── tb-term/              # Clean-room VT100/xterm-256color/truecolor emulator, ring scrollback, dirty tracking
│       ├── tb-ssh/               # russh SSHv2 transport, certs, FIDO2/agent auth, host key pinning, multiplexing
│       ├── tb-sftp/              # Pipelined SFTP v3/v4 client, local↔remote & direct remote↔remote streaming, chmod
│       ├── tb-mosh/              # Clean-room Mosh SSP/UDP roaming transport + SSH bootstrap
│       ├── tb-telnet/            # Clean-room RFC 854/855/1073/1091 Telnet transport
│       ├── tb-serial/            # Cross-platform RS-232/USB-UART serial port transport
│       ├── tb-pty/               # Local PTY (Unix openpty + Windows ConPTY)
│       ├── tb-jump/              # Multi-hop ProxyJump chains, SOCKS5/HTTP proxy, AWS SSM, kubectl exec adapters
│       ├── tb-tunnel/            # Port forwarding engine (-L/-R/-D SOCKS5) + live byte/connection telemetry
│       ├── tb-hooks/             # Pre-connect/post-disconnect hook runner + crash-safe PID/PGID teardown ledger
│       ├── tb-snippets/          # Parameterized snippets + MultiExec broadcast multiplexer
│       ├── tb-safemode/          # Production Safe Mode command parser, built-in & custom regex rules, risk verdicts
│       ├── tb-import/            # ~/.ssh/config (Include-aware), Termius JSON/CSV, PuTTY session/.ppk importers
│       ├── tb-storage/           # Atomic 0600+fsync+rename config store, SQLite WAL session logs & FTS5 history
│       ├── tb-records/           # Canonical synced record IDs, wire schemas, ApprovalRequired classes, 3-way merge
│       ├── tb-keys/              # Zero-I/O Suite v1 (tb1) E2EE (HPKE X25519, AES-256-GCM, Ed25519, DPoP, SAS, QR)
│       ├── tb-cloud-api/         # Typed /v2 HTTP client + RFC 9457 Problem Details + Retry-After + OTA verification
│       ├── tb-account/           # OAuth2 PKCE, device registration, Ed25519 entitlements, Org/Team Vault lifecycle
│       ├── tb-sync/              # Offline-first Personal + Org + Team Vault E2EE Sync state machine
│       ├── tb-ai/                # Inline AI Shell Composer (OpenAI, Gemini, Claude, Ollama + CF Workers AI free tier)
│       ├── tb-mcp/               # Local authenticated JSON-RPC 2.0 MCP server + Safe Mode approval callback
│       ├── tb-cli/               # `termbase` CLI (ssh, sftp, tunnel, import, sync, mcp)
│       └── tb-ffi/               # UniFFI exports + Zero-Copy C Terminal Frame ABI (`include/termbase_ffi.h`)
├── cloud/                        # Go + PostgreSQL 18 modular monolith (see CLOUD_AND_SYNC_SPEC.md)
├── apple/                        # SwiftPM package (`TermBaseKit`, `TermBaseMac`, `TermBaseMobile`) + signing scripts
├── linux/                        # Native GTK 4 + libadwaita Rust app + Flatpak/deb/rpm packaging
├── windows/                      # C# WinUI 3 Native AOT solution (`TermBase.slnx`) + Direct2D renderer
└── web/                          # termbase.app Cloudflare Pages site, interactive demo, benchmarks, docs, portal, donate
```

---

## 3. Strict Rust Crate Dependency Invariants

Enforced automatically in CI via `cargo-deny` and workspace lint rules:

1. **`tb-core` depends on NO other workspace crate.** Pure data structures, enums (`Protocol`, `EnvironmentTier`, `VaultRole`, `SafeModeLevel`, `ErrorCode`, `KeymapPreset`), and transport descriptors.
2. **`tb-term` depends ONLY on `tb-core` (plus unicode width/grapheme crates).** Zero network, zero filesystem, zero Tokio runtime—100% deterministic, fuzzable (`cargo-fuzz`), and benchmarkable via `vtebench`-style harnesses.
3. **`tb-keys` performs ZERO I/O.** No `tokio`, no filesystem, no network, no SQLite—pure deterministic Suite `v1` (`tb1`) cryptography over `aws-lc-rs` with `zeroize`/`secrecy`, verified by KAT vectors.
4. **Protocol crates (`tb-ssh`, `tb-sftp`, `tb-mosh`, `tb-telnet`, `tb-serial`, `tb-pty`) never depend on GUI or sync crates.** They implement a unified async `SessionStream` trait emitting raw byte chunks and accepting input/resize/signal events.
5. **No `unwrap()`, `expect()`, or `panic!()` in production library crates.** Every crate enables `#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]` outside `#[cfg(test)]`.

---

## 4. High-Throughput Terminal & Zero-Copy FFI Pipeline

Rendering a 200×60 terminal at 120 FPS during heavy stdout bursts (`cat` 100 MB log) requires avoiding per-character allocations across FFI:

### 4.1 Packed Terminal Grid (`tb-term`)
- Each screen row stores contiguous `#[repr(C)]` fixed-size **`TermCell`** structs (16 bytes each: UTF-32 codepoint or grapheme-pool index, foreground/background color mode + 24-bit RGB or palette index, bitflags for bold/italic/underline/wide/dirty/selected).
- A per-row `dirty_gen: u64` counter + `damage_bounds` bitset tracks which rows mutated since the last rendered frame.
- `DEC 2026` synchronized updates pause frame publication until the TUI app signals end-of-frame, eliminating flicker in `vim`, `nvim`, `htop`, and `tmux`.
- Output bursts are coalesced on a background Tokio reader task into bounded ring frames (~8 ms cadence at 120 Hz) so the UI thread never stalls or queues stale frames.

### 4.2 Zero-Copy C Terminal Frame ABI (`tb-ffi`)
- **Why C ABI alongside UniFFI:** Passing 12,000 terminal cells per frame through serialized UniFFI structs burns CPU and causes ARC/GC spikes. Instead:
  - **UniFFI** handles structured async operations: Vault CRUD, Host connection setup, SFTP directory/transfer events, Port Forwarding rules, Sync status, Safe Mode confirmations, AI Composer completions, and OTA update checks.
  - **`tb-ffi` C ABI** exposes a lock-protected snapshot lease (`tb_term_lock_frame` / `tb_term_unlock_frame`) returning raw pointers (`*const TermCell`) to only the dirty rows + cursor state + selection spans + OSC 8 hyperlink bounds.
  - Swift (`Metal`/`CoreText`), GTK 4 (`GSK`), and C# (`Direct2D` via `[LibraryImport("tb_ffi")]`) render directly from that contiguous byte buffer with zero per-cell allocations, then release the lease.

### 4.3 Dual-Pane & Remote↔Remote SFTP Pipeline (`tb-sftp`)
- Local↔Remote transfers use asynchronous pipelined SFTP requests (configurable window size, default 32–64 in-flight 64 KiB packets) with backpressure and SHA-256 optional verification.
- **Native Remote↔Remote transfers:** `tb-sftp` pipes read chunks from Host A's SFTP channel directly into a bounded in-memory ring buffer (`4 MiB` cap) draining concurrently into Host B's SFTP channel—no temporary local disk write, no plaintext sensitive files left in `/tmp`, and full progress/pause/cancel control.

---

## 5. Production Safe Mode & Guaranteed Hook Teardown

### 5.1 Safe Mode Command Intercept (`tb-safemode`)
- Operates on a non-blocking **line shadow buffer** synchronized with terminal input + bracketed-paste payloads + snippet/MultiExec dispatches.
- When `Enter` (or multi-line paste containing `\n`/`\r`, or snippet/MultiExec run) is triggered on a host with `SafeModeLevel::Alert` or `Guarded`:
  1. `tb-safemode` tokenizes the candidate command (handling `sudo`, `doas`, subshells, pipes, `;`/`&&`/`||`, `xargs`, `sh -c`).
  2. Evaluates built-in high-risk rules (`rm -rf`, `mkfs`, `dd`, `shutdown`/`reboot`/`halt`, `kubectl delete`, `terraform destroy`, `DROP DATABASE`, `chmod -R 777`, etc.) and user/org custom regex rules.
  3. On match, holds the newline byte, emits a typed `SafeModeChallenge` event to the UI shell showing the matched rule, exact command, target host(s), and environment badge.
  4. Only transmits bytes after explicit user confirmation (and OS biometric verification when `Guarded` + biometric policy is enabled).

### 5.2 Guaranteed Pre-Connect & Post-Disconnect Teardown (`tb-hooks`)
- Pre-connect hooks run in an isolated child process group (`setpgid` on Unix, Job Object with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` on Windows).
- Every active session with a post-disconnect hook writes an atomic entry into `<app_data>/runtime/active-hooks.json` (`0600`) containing session ID, hook spec hash, and spawned helper PGIDs.
- Teardown executes deterministically on:
  1. Individual tab/pane disconnect or close (`⌘W`).
  2. Window close or graceful application quit (`⌘Q`).
  3. Signal trap (`SIGTERM`/`SIGINT`) on CLI/daemon sessions.
  4. **Force-quit / crash recovery:** On next app launch (or lightweight detached session-reaper process waiting on parent PID exit), orphaned `active-hooks.json` entries execute their registered post-disconnect cleanup hooks idempotently and reap leaked tunnel/VPN child processes.
- **Sync Safety:** Hook commands on synced Vault records are classified `ApprovalRequired` and require explicit local SHA-256 fingerprint approval before execution.

---

## 6. Platform Seams (Host Injection Traits)

Every OS-specific capability enters `termbase-core` through explicit host traits:

| Seam | macOS & iOS (`apple/`) | Linux (`linux/`) | Windows (`windows/`) |
| :--- | :--- | :--- | :--- |
| **Secret Vault & Keychain Hygiene** | Apple Keychain (`ThisDeviceOnly` for `DSK`/`DEK`; consistent `<TEAM_ID>.app.termbase.shared` access group + Developer ID designated requirement pinned to Bundle ID + Apple CA + Team OU so OTA updates never re-prompt) + Secure Enclave SSH keys | Secret Service / Keyring via `oo7` | Windows Credential Manager (`TermBase/*`, chunked > 2560 B) |
| **OAuth Browser & Redirect** | `ASWebAuthenticationSession`, custom scheme `app.termbase:/oauth/callback` | `gtk::UriLauncher`, RFC 8252 loopback `127.0.0.1:0` | Shell URI launch, RFC 8252 loopback `127.0.0.1:0` |
| **Machine ID Derivation** | Hardware UUID → HMAC-SHA256 (`app.termbase.apple`) | `/etc/machine-id` → HMAC-SHA256 (`app.termbase.linux`) | `HKLM\...\MachineGuid` → HMAC-SHA256 (`app.termbase.windows`) |
| **Biometric Safe Mode & Vault Unlock** | Touch ID / Face ID (`LocalAuthentication`) | Polkit / OS authentication prompt | Windows Hello (`UserConsentVerifier`) |
| **SSH Agent Integration** | `SSH_AUTH_SOCK` + TermBase Vault Agent socket | `SSH_AUTH_SOCK` + TermBase Vault Agent socket | Named Pipe `\\.\pipe\openssh-ssh-agent` / Pageant + TermBase Vault Agent |
| **Managed Policy (MDM)** | Managed `NSUserDefaults` / MobileConfig | `/etc/termbase/policy.json` | Registry `HKLM\Software\Policies\PixelHaven\TermBase` |
| **OTA Update Verification** | Ed25519-signed manifest (`termbase-update-v1`) + SHA-256 + visible status UI | Ed25519-signed manifest / Flatpak / package-manager aware banner | Ed25519-signed manifest + signed MSIX installer |
