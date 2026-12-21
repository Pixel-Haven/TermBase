# TermBase — Product Requirements Document (PRD)

- **Product:** TermBase (`https://termbase.app`)
- **Publisher:** PixelHaven (Open-Source Product, Apache-2.0)
- **Document Status:** Approved for Milestone 0 Kickoff
- **Architecture Mode:** 100% Clean-Room Native (Rust Core + Native OS Shells + Go/PostgreSQL 18 Cloud)

---

## 1. Executive Summary & Problem Statement

Engineers managing Linux servers, cloud fleets, Kubernetes clusters, network switches, and IoT serial consoles currently face an unsatisfactory trade-off:

1. **Termius** sets the usability benchmark for cross-platform SSH vaulting, SFTP, port forwarding, snippets, and mobile SSH—but it is closed-source, Electron-based on desktop (heavy RAM footprint and sluggish cold starts), lacks self-hostable sync infrastructure, and locks essential sync, startup snippets, and team vaults behind steep recurring per-seat pricing ($10–$30+/user/month).
2. **Tabby** is open-source and extensible, but built on Electron/WebView (`xterm.js`), lacks first-class native iOS/iPadOS and zero-knowledge Org/Team vault sync, and carries high idle memory overhead.
3. **SecureCRT & Royal TSX** offer mature enterprise protocol support, but are proprietary, visually dated, expensive per-platform licenses, and lack modern zero-knowledge cross-platform E2EE sync or AI/MCP integration.
4. **Raw OpenSSH + local terminal emulators** (Ghostty, iTerm2, Alacritty, WezTerm) are fast, but provide no unified encrypted host/key vault, no visual dual-pane SFTP, no visual port-forwarding manager, no MultiExec snippet broadcast, no Production Safe Mode command guard, and no zero-knowledge team sync across desktop and mobile.

**TermBase by PixelHaven** solves this by delivering a **100% clean-room, Apache-2.0 open-source, strictly native** alternative to Termius across **macOS, iOS, iPadOS, Linux, and Windows**:

- **Zero Electron, Zero WebView Terminals:** A single shared Rust core (`termbase-core`) drives native GPU/system-text terminal rendering on every OS—achieving sub-300 ms cold starts and a fraction of Electron's memory footprint.
- **Termius-Class Spatial Ergonomics + Pure-Neutral Charcoal Craft:** Horizontal tab strip, 16-pane split Workspaces, `⌘K` Command Palette, hierarchical `Vaults → Groups → Hosts`, dedicated Keychain, dual-pane drag-and-drop SFTP (including native remote↔remote transfers), visual Port Forwarding manager, Snippets + MultiExec broadcast, Production Safe Mode command guard, and Inline AI Shell Composer (`⌘⇧K`).
- **Zero-Knowledge E2EE Personal + Org/Team Vaults:** End-to-end encrypted Suite `v1` (`tb1`) sync across all 5 OSes with per-vault key wrapping and RBAC (`Owner`, `Admin`, `Member`, `ReadOnly`).
- **Dual-Mode Cloud + Air-Gapped Self-Hosting:** Defaults out-of-the-box to PixelHaven's managed **TermBase Cloud** (`https://api.termbase.app`), while letting any individual or enterprise self-host the exact same Go + PostgreSQL 18 `termbase-cloud` container completely air-gapped with zero external calls.

---

## 2. Target Personas & Migration Goals

| Persona | Primary Pain Point | TermBase Value Proposition |
| :--- | :--- | :--- |
| **Termius Switcher** | Loves Termius's vault/host/SFTP/mobile workflow, frustrated by Electron memory bloat, closed source, and $120–$360/yr per-seat pricing. | Familiar tab/workspace/vault UX, 1-click Termius JSON/CSV + `~/.ssh/config` import, native speed, Apache-2.0 open source, self-hostable or affordable managed sync. |
| **SRE / DevOps / Platform Engineer** | Juggles dozens of production/staging bastions, AWS SSM, `kubectl exec`, SSH tunnels, and multi-host rollouts; terrified of running destructive commands on the wrong host. | Color-coded environment chrome (`PRODUCTION` crimson / `STAGING` amber / `LOCAL` emerald), Production Safe Mode command guard with biometric step-up, MultiExec broadcast, visual tunnels, pre/post hooks with guaranteed teardown. |
| **Network & Embedded Systems Engineer** | Needs SSH + Serial RS-232/USB-UART + Telnet + Mosh in one lightweight native client without paying for SecureCRT. | Native Serial, Telnet, Mosh, and SSHv2 compiled directly into `termbase-core` on macOS, Linux, and Windows. |
| **Engineering Team / Security-Conscious Org** | Needs shared Org/Team SSH vaults, key rotation, least-privilege RBAC, audit logs, and zero-trust compliance—potentially fully air-gapped. | Zero-knowledge E2EE Org & Team Vaults (`Owner`/`Admin`/`Member`/`ReadOnly`), destination-bound secret envelopes, audit trails, OIDC/SAML self-hosted `termbase-cloud` with zero egress. |
| **AI-Assisted Developer** | Wants fast command lookup and agent-driven diagnostics without handing raw SSH private keys or unguarded prod shells to LLMs. | Inline AI Shell Composer (`⌘⇧K`) with BYOK + free daily tier, per-host AI privacy controls, and local authenticated MCP server gated by Safe Mode approvals. |

---

## 3. Open-Source & Dual-Mode Hosting Economics

TermBase uses the exact same sustainable open-source + self-hostable + managed-cloud model as **QryBase**:

| Mode | Server Origin | Capabilities & Economics |
| :--- | :--- | :--- |
| **Local / Offline Mode (Free Forever)** | None required | **100% of local client features are free & open-source (Apache-2.0)** with zero forced login: unlimited local Vaults/Hosts/Keys, SSHv2, dual-pane SFTP (local↔remote & remote↔remote), Mosh, Telnet, Serial, local PTY, Port Forwarding, ProxyJump/SSM/`kubectl`, Workspaces, Snippets, MultiExec, Safe Mode, Importers, BYOK AI Composer, `termbase` CLI, and local MCP server. |
| **TermBase Cloud (Default Managed SaaS)** | `https://api.termbase.app` & `https://account.termbase.app` | Preconfigured out of the box. Paid **Pro** (Personal E2EE Sync + Unlimited Devices + Session Log Sync) and **Team / Org** (Unlimited Org & Team E2EE Vaults, RBAC, Audit Logs, Seat Management, SAML/OIDC SSO) plans fund PixelHaven development. Payments powered by **Swipe Merchants API** (`USD` & `MVR`), plus account-free **one-time Donations**. |
| **Self-Hosted `termbase-cloud` (Open Source)** | Operator's custom HTTPS origin (e.g. `https://termbase.acme.internal`) | Single multi-arch Go + PostgreSQL 18 container (`PROFILE=selfhosted`). Switch server origin at runtime in the app or via MDM policy—zero recompilation. Connects to operator's own OIDC/SAML IdP, issues its own Ed25519 entitlements unlocking full Personal + Org/Team E2EE Sync and Audit Logs, and runs **100% air-gapped** with zero calls to `*.termbase.app` and zero telemetry. |

---

## 4. Platform Strategy

Every OS ships a **100% native UI and native terminal renderer** backed by `termbase-core`:

| Platform | Minimum OS | Native UI & Terminal Stack | Core Bridge | Distribution |
| :--- | :--- | :--- | :--- | :--- |
| **macOS** | macOS 14+ (Apple Silicon & Intel) | Swift 6 · AppKit + SwiftUI · Metal / CoreText native terminal canvas | UniFFI + Zero-Copy C Terminal ABI (`XCFramework`) | Developer ID Signed & Notarized DMG (Ed25519 OTA), Homebrew Cask (`termbase`), GitHub Releases |
| **iOS & iPadOS** | iOS / iPadOS 18+ | Swift 6 · SwiftUI · Metal / CoreText terminal + Extra Keys Bar + Touch Trackpad + Mobile SFTP | UniFFI + Zero-Copy C Terminal ABI (`XCFramework`) | Apple App Store / TestFlight |
| **Linux** | Modern GNOME / Freedesktop (x64 & arm64) | Rust · GTK 4 + libadwaita · GSK / Pango native terminal widget | Direct Cargo workspace linking | Flatpak (Flathub), `.deb`, `.rpm`, AppImage |
| **Windows** | Windows 10 1903+ / Windows 11 (x64 & arm64) | C# · WinUI 3 (Native AOT) · Direct2D / DirectWrite native terminal canvas | UniFFI + Zero-Copy C Terminal ABI (`tb_ffi.dll`) | Signed MSIX, Winget, GitHub Releases |

---

## 5. Complete Functional Requirements

### 5.1 Protocols & Session Transports (`core/`)
1. **SSHv2 (First-Class Engine):**
   - Pure-Rust in-process `russh` stack over `aws-lc-rs` (consistent across all 5 OSes including iOS).
   - Authentication: Ed25519, RSA (SHA-2), ECDSA, OpenSSH Certificates (`*-cert-v01@openssh.com`), FIDO2/WebAuthn hardware keys (`sk-ssh-ed25519`, `sk-ecdsa-sha2-nistp256`), Apple Secure Enclave non-exportable keys, password, keyboard-interactive (TOTP/Duo/PAM 2FA), and SSH Agent forwarding (macOS/Linux `SSH_AUTH_SOCK`, Windows OpenSSH pipe / Pageant, and TermBase's built-in Vault SSH Agent).
   - Host key verification: strict TOFU / `known_hosts` pinning with visual fingerprint comparison and loud MITM change blocking (never silently accept changed host keys).
   - Session multiplexing (multiple shell/SFTP/tunnel channels over one authenticated SSH transport) + keepalive & automatic reconnect with state indicator.
2. **SFTP (Dual-Pane + Remote↔Remote):**
   - Integrated SFTP tab and side-by-side dual-pane browser (`Local ↔ Remote` and **`Remote ↔ Remote`** direct streamed transfer piped asynchronously in Rust core without requiring manual local staging).
   - Drag-and-drop upload/download, recursive folder transfer, transfer queue with speed/ETA/pause/resume/cancel, inline remote file editor (downloads to restricted `0600` temp file or in-memory buffer, atomic upload on save), GUI `chmod` octal/symbolic permissions editor, symlink inspection, hidden-file toggle, and one-click "Open Terminal Here".
3. **Mosh (Mobile Shell):**
   - Clean-room SSP/UDP roaming session client bootstrapped over SSH so connections survive Wi-Fi↔5G switches, laptop sleep/wake, and high-latency cellular links with local echo prediction.
4. **Telnet:**
   - Clean-room RFC 854/855/1073/1091 (`NAWS`, `TTYPE`, `SGA`, `ECHO`) client for legacy appliances and network lab gear, clearly labeled as plaintext with an amber unencrypted badge.
5. **Serial (RS-232 / USB-UART):**
   - Native serial device enumeration (`/dev/cu.*`, `/dev/ttyUSB*`/`ttyACM*`, `COM*`), configurable baud rate (`9600`–`4000000`), data bits (`5–8`), parity (`N/E/O`), stop bits (`1/1.5/2`), hardware/software flow control (`RTS/CTS`, `XON/XOFF`), local echo, line-ending translation (`CR`/`LF`/`CRLF`), break signal dispatch, and optional hex dump view.
6. **Local PTY:**
   - Native local shell tabs (`zsh`, `bash`, `fish`, PowerShell, WSL2, cmd) integrated into the exact same tab/split/workspace/snippet model.
7. **Jump Hosts, Proxies & Cloud Transports:**
   - Multi-hop **Host Chains (`ProxyJump`)** configured visually per host or inherited from a Group.
   - SOCKS5 & HTTP `CONNECT` proxy traversal.
   - **AWS Systems Manager (SSM) Session Manager** transport adapter (zero open port 22).
   - **`kubectl exec`** interactive pod/container terminal transport (context/namespace/pod/container picker).
   - Custom `ProxyCommand` support (opt-in local execution with Safe Mode consent on synced records).

### 5.2 Terminal Emulator Engine (`tb-term`)
- Complete clean-room VT100 / VT220 / VT520 / `xterm-256color` / 24-bit Truecolor state machine:
  - Alternate screen buffer, configurable scrollback ring buffer (default `50,000` lines), reflow on resize.
  - Full SGR attributes (bold, dim, italic, underline styles incl. curly/colored, blink, inverse, strikethrough, invisible), Unicode grapheme clusters, East Asian wide characters, emoji, and box-drawing glyphs.
  - Mouse tracking (`X10`, `UTF-8`, `SGR 1006`), bracketed paste (`2004`), focus reporting (`1004`), Kitty keyboard protocol (`CSI u`), synchronized output (`DEC 2026` — zero tearing in TUI apps like `vim`/`htop`/`tmux`).
  - OSC sequences: `OSC 0/2` window title, `OSC 7` current working directory (powers "Open SFTP at CWD"), `OSC 8` clickable hyperlinks, `OSC 52` clipboard (with configurable read/write policy), `OSC 133` shell integration prompts (command jump & block selection).
  - Fast incremental regex/literal scrollback search (`⌘F` / `Ctrl+F`) with match highlighting.
  - Session transcript logging (optional, local-only by default, ANSI-stripped or raw `.cast` asciinema export).

### 5.3 Vaults, Keychain, Port Forwarding, Snippets & Workspaces
1. **Hierarchical `Vaults → Groups → Hosts`:**
   - **Personal Vault** (local or E2EE synced) + **Organization Vaults** + **Team Vaults** (E2EE synced with RBAC).
   - Nested **Groups** with inherited settings (default username, Keychain identity, jump host chain, environment label, theme, keepalive, pre/post hooks) overridable per host.
   - Tags, favorites, recents, and instant fuzzy filtering.
   - Environment classification per Host/Group: `PRODUCTION` (crimson), `STAGING` (amber), `LOCAL` (emerald), or `DEFAULT` (neutral).
2. **Dedicated Keychain:**
   - Centralized management of SSH private keys (generate Ed25519/RSA/ECDSA/FIDO2/Secure Enclave directly in-app), OpenSSH certificates, reusable Identities (username + auth method), and passwords.
   - One-click `ssh-copy-id` key deployment to a host.
   - Local OS secret storage isolation (Apple Keychain with consistent access group, Linux Secret Service / `oo7`, Windows Credential Manager).
3. **Visual Port Forwarding Manager & Wizard:**
   - Dedicated `Port Forwarding` view showing all saved and active tunnels (`Local -L`, `Remote -R`, `Dynamic -D` SOCKS5) with visual topology diagram (`Local :5432 ──▶ Bastion ──▶ db.internal:5432`), live state badge, byte counters, active connection count, and 1-click toggle.
   - Auto-start tunnels on host connect or run standalone without opening a shell tab.
4. **Snippets & MultiExec Broadcast:**
   - Reusable command templates organized in folders/tags with interactive variable placeholders (`{{service_name}}`, `{{namespace}}`), optional startup-snippet binding per host/group, and 1-click run or insert-without-executing.
   - **MultiExec Broadcast Mode:** Select all or a subset of split panes/tabs to simultaneously mirror keystrokes or dispatch snippets. Displays a high-visibility warning bar listing target pane count and highlighting if any `PRODUCTION` pane is targeted.
5. **Saved Workspaces & Split Panes:**
   - Arrange up to 16 terminal/SFTP panes in nested horizontal/vertical splits within a single tab; drag any tab onto another to split; zoom/focus a single pane (`⌘⇧↩`).
   - Save any multi-pane layout + host bindings + tunnel rules as a named **Workspace** for 1-click restoration (and optional E2EE sync).
6. **Pre-Connect & Post-Disconnect Scripts (Guaranteed Teardown):**
   - Attach local pre-connect hooks (e.g., VPN dial, AWS SSO refresh, port knock, bastion tunnel prep) and post-disconnect cleanup hooks per host or group.
   - Every active hook/child process group is tracked in an atomic local lifecycle ledger (`session-hooks.lock`) so post-disconnect teardown runs reliably on tab close, window close, normal app quit, **and** crash/force-quit recovery on next launch or helper watchdog exit.
   - Synced hooks are classified `ApprovalRequired`—a synced record can NEVER execute arbitrary local shell commands without explicit local user review & pin!

### 5.4 Production Safe Mode, Importers, AI Shell Composer & MCP
1. **Production Safe Mode Command Guard:**
   - Configurable per environment/host (`Off`, `Alert`, `Guarded`). Defaults to **`Alert`** on `STAGING` and **`Guarded`** on `PRODUCTION`.
   - Parses typed commands (Enter dispatch), pasted multi-line blocks, snippet dispatches, and MultiExec broadcasts **in `core/` before bytes hit the remote PTY**.
   - Built-in rule set intercepts high-risk patterns (`rm -rf` / root/glob deletes, `mkfs.*`, `dd of=/dev/*`, `wipefs`, `fdisk`/`parted`, `shutdown`/`reboot`/`halt`/`poweroff`, `chmod -R 777`, `chown -R`, fork bombs, `iptables -F`, `kubectl delete`, `helm uninstall`, `terraform destroy`, `DROP DATABASE`/`TRUNCATE`, `systemctl stop`/`disable` on critical units) plus user-defined custom regex rules.
   - `Guarded` mode can require **OS Biometric Auth** (Touch ID / Face ID / Windows Hello / Polkit) before releasing the command.
2. **One-Click Importers (`tb-import`):**
   - `~/.ssh/config` (with recursive `Include` glob resolution, `Host` patterns, `ProxyJump`, `IdentityFile`, `LocalForward`/`RemoteForward`/`DynamicForward`).
   - **Termius JSON & CSV** export importer (hosts, groups, tags, port forwards, snippets—clean-room parser).
   - **PuTTY** saved sessions (Windows Registry `.reg` / Linux `~/.putty/sessions`) & `.ppk` key conversion.
3. **Inline AI Shell Composer (`⌘⇧K` / `Ctrl+Shift+K`):**
   - Floating pure-neutral command bar anchored cleanly inside the active terminal pane: describe a task in natural language (e.g., *"find top 10 largest files under /var/log modified today"*), receive a concise shell command + 1-line explanation + Safe Mode risk badge, and insert into the prompt (never auto-executed without explicit user confirmation).
   - **Providers:** BYOK (**OpenAI**, **Google Gemini**, **Anthropic Claude**, **Ollama** / custom OpenAI-compatible local endpoints) + optional **Cloudflare Workers AI Free Daily Tier** relayed via `termbase-cloud` (`PROFILE=saas`, zero prompt persistence).
   - **Strict Privacy Policy:** Per-host / per-environment AI policy (`Always`, `Ask`, `Never` — defaults to `Ask` on `PRODUCTION` with zero terminal scrollback sent unless explicitly opted in).
4. **CLI (`termbase`) & Local MCP Server (`tb-mcp`):**
   - `termbase ssh <host>`, `termbase sftp ...`, `termbase tunnel up/down`, `termbase import ssh-config`, `termbase mcp serve`.
   - Local authenticated **Model Context Protocol (MCP)** server allowing AI coding agents (Claude Code, Cursor, Codex, Antigravity) to list approved hosts, run read-only diagnostics, fetch logs, or propose state-changing commands—**strictly gated by Safe Mode and per-host approval prompts, with zero exposure of SSH private keys or passwords to the MCP client**.

---

## 6. Marketing Site, Benchmarks & Portal (`web/`)

Deployed as a static site on **Cloudflare Pages** (`termbase.app`, `www.termbase.app`, `docs.termbase.app`, `account.termbase.app`, `share.termbase.app`, with `_worker.js` redirecting `/downloads/*` to GitHub Releases `v*`):

1. **Interactive Workbench Demo (`index.html`):** Browser-runnable simulation of TermBase's pure-neutral UI showcasing Terminal tabs/splits, dual-pane SFTP, visual Port Forwarding, Safe Mode interception on `PRODUCTION`, and Inline AI Composer.
2. **Honest Multi-OS Benchmarks (`macOS | Linux | Windows`):** Reproducible, open benchmark suite comparing **TermBase** against **Termius**, **Tabby**, **SecureCRT**, and **Royal TSX** across Cold Start Time, Idle RAM (1 session & 10 sessions), Terminal Throughput (`cat` / `vtebench` FPS), SFTP Transfer Speed, Binary Size, and Annual Team Cost—**reporting honestly even where a native competitor ties or wins**, while highlighting 100% free Apache-2.0 open source + built-in zero-knowledge E2EE sync.
3. **Full Web Surfaces:** Documentation (`docs.html`), Pricing with live **USD / MVR** toggle & Swipe checkout (`pricing.html`), Account / Org / Team Portal (`portal.html`), account-free One-Time Swipe Donate (`donate.html`), and dedicated **AI Agents & MCP Guide** (`agents.html`, `llms.txt`, `llms-full.txt`).

---

## 7. Non-Functional Requirements & Performance Targets

- **Cold Start:** `< 250 ms` on Apple Silicon macOS & Linux; `< 400 ms` on Windows Native AOT.
- **Idle Memory Footprint:** `< 65 MB` RSS with 1 active SSH session; `< 110 MB` with 10 concurrent sessions (vs. 350–750 MB for Electron SSH clients).
- **Terminal Rendering:** Sustained `120 FPS` on ProMotion/high-refresh displays under heavy stdout bursts (`yes`, `cat` large logs) via zero-copy dirty-row snapshots and synchronized output (`DEC 2026`).
- **SFTP Throughput:** Saturates local gigabit / WAN links using pipelined async read/write windows (configurable window depth, default 32–64 concurrent 64 KiB requests).
- **Offline & Air-Gap Resilience:** Full local operation, cached Ed25519 entitlements (14-day online / 366-day offline grace), deterministic sync outbox reconciliation on reconnect, and zero outbound calls in `PROFILE=selfhosted`.

---

## 8. Milestone 0 Decisions (Locked)

1. **Product Name & Primary Domain:** **TermBase** · `https://termbase.app` (`api.termbase.app`, `account.termbase.app`, `docs.termbase.app`, `share.termbase.app`).
2. **Open-Source License:** **Apache-2.0** across the entire monorepo.
3. **Billing & Donations Provider (`PROFILE=saas`):** **Swipe Merchants API** (`https://api.swipe.mv`) supporting `USD` and `MVR` (`LINK`, `QR`, `CONTACT` VPA) for Pro/Team subscriptions and one-time Donate (completely unmounted in `PROFILE=selfhosted`).
4. **AI Free Daily Tier (`PROFILE=saas`):** Optional Cloudflare Workers AI relay (`POST /v2/ai/free-complete`, zero persistence/logging, disabled in `PROFILE=selfhosted` unless explicitly configured).
