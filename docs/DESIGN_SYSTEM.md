# TermBase by PixelHaven — Design System & Termius-Class UI/UX Contract

- **Brand:** TermBase *(an open-source product by **PixelHaven** · `termbase.app`)*
- **Primary Slogan:** **"Connect at native speed. Own the vault."**
- **Cross-Platform Parity:** Identical spatial geometry, pure-neutral charcoal tokens, and keyboard muscle memory across **macOS**, **Linux**, and **Windows**, plus purpose-built touch ergonomics on **iOS & iPadOS**.

---

## 1. Visual Identity & Pure-Neutral Charcoal Color Contract

> **STRICT DESIGN RULE (ZERO BLUE-GREY):** Never use Tailwind slate, navy, or blue-tinted grays (`#0B0F17`, `#1E293B`, `#0F172A`) anywhere in the application chrome or marketing site. Every dark and light structural surface MUST be **pure neutral `R = G = B` grayscale**, sharing exact visual DNA with PixelHaven's **QryBase**.

### 1.1 App Icon Direction (M0 Target)
- Pure anodized carbon rounded-square base (`#1A1A1A`) + brushed silver-white outer rim (`#F2F2F2`) + geometric stacked terminal prompt / vault chassis glyph accented with **TermBase Emerald (`#22C55E`)**—zero blue-grey haze, crisp legibility at `1024px`, `64px`, and monochrome `16px` menu-bar/tray sizes.

### 1.2 Canonical Cross-Platform Design Tokens

```css
:root {
  /* Pure Neutral Dark Mode (Strict R = G = B) */
  --tb-dark-rail:         #191919; /* Tab strip backdrop, vault rail & bottom status bar */
  --tb-dark-toolbar:      #1D1D1D; /* Top active toolbar, split pane header & MultiExec bar */
  --tb-dark-canvas:       #1E1E1E; /* Primary terminal background & SFTP file canvas */
  --tb-dark-panel:        #222222; /* Vault sidebar, Keychain inspector, Command Palette & modals */
  --tb-dark-zebra:        #232323; /* Alternating host/SFTP/tunnel list rows */
  --tb-dark-hover:        #2A2A2A; /* Subtle row/tab/button hover state */
  --tb-dark-active-tab:   #2D2D2D; /* Active horizontal tab pill */
  --tb-dark-border:       #333333; /* Crisp 1px pure-neutral hairline divider */
  --tb-dark-text:         #E5E5E5; /* Primary UI & default terminal foreground */
  --tb-dark-muted:        #8E8E8E; /* Secondary metadata, host IPs, timestamps */
  --tb-dark-subtle:       #555555; /* Disabled controls, empty-state hints */

  /* Pure Neutral Light Mode (Strict R = G = B) */
  --tb-light-rail:        #EBEBEB;
  --tb-light-toolbar:     #F2F2F2;
  --tb-light-canvas:      #FFFFFF;
  --tb-light-panel:       #F5F5F5;
  --tb-light-zebra:       #F9F9F9;
  --tb-light-hover:       #E8E8E8;
  --tb-light-border:      #DCDCDC;
  --tb-light-text:        #1A1A1A;
  --tb-light-muted:       #737373;
  --tb-light-subtle:      #A3A3A3;

  /* TermBase Brand Accent (Default / Connected / Local State) */
  --tb-brand-emerald:     #22C55E;
  --tb-brand-emerald-lt:  #16A34A;

  /* Dynamic Environment Chrome (Tab Accent, Top Session Banner, Safe Mode Pill) */
  --tb-env-prod-banner:   #7A0909;
  --tb-env-prod-border:   #B91C1C;
  --tb-env-prod-accent:   #E5484D;

  --tb-env-stg-banner:    #78350F;
  --tb-env-stg-border:    #B45309;
  --tb-env-stg-accent:    #D97706;

  --tb-env-local-banner:  #134E2A;
  --tb-env-local-border:  #22C55E;
  --tb-env-local-accent:  #22C55E;

  /* MultiExec Broadcast & Safe Mode Guard Overlays */
  --tb-broadcast-bg:      rgba(217, 119, 6, 0.20);
  --tb-broadcast-prod-bg: rgba(229, 72, 77, 0.24);
  --tb-safemode-danger:   #E5484D;
}
```

### 1.3 Typography
- **UI Chrome:** Native OS system UI font (`SF Pro` on macOS/iOS, `Adwaita Sans`/`Inter` on Linux, `Segoe UI Variable` on Windows), crisp `12px–13px` dense desktop hierarchy.
- **Terminal, Host Addresses, Fingerprints & SFTP Sizes:** `SF Mono` / `JetBrains Mono` (user-configurable font family, size, line-height, and ligatures), with `tabular-nums` (`tnum`) enabled in SFTP tables, Port Forwarding throughput counters, and Keychain fingerprints.

---

## 2. Modern Termius-Class Spatial Layout (Desktop: macOS, Linux, Windows)

### 2.1 Top Horizontal Tab Strip (`36px`, `#191919`, `1px solid #333333`)
- **Pinned Far-Left `Vaults` Launcher Tab (`⌘1`):** Always accessible; houses `Hosts`, `SFTP`, `Port Forwarding`, `Keychain`, `Snippets`, `Workspaces`, `Known Hosts`, and `Logs`.
- **Dynamic Session Tabs:** Open Terminal tabs, Split-Pane Workspace tabs, standalone SFTP tabs, and Local Shell tabs sit horizontally to the right of `Vaults`.
  - Each tab carries a `3px` top/left environment color indicator (`PRODUCTION` crimson, `STAGING` amber, `LOCAL` emerald), connection state dot (connected/connecting spinner/reconnecting/disconnected), title, and close `×` button.
  - **Tab Ergonomics Contract:**
    - Opening any new host, local shell, SFTP, or workspace tab **auto-selects** the new tab immediately.
    - `⌘W` / `Ctrl+W` closes the active pane (if inside a split workspace) or the active tab.
    - Attempting to close the **last open window** with active remote sessions displays a crisp native confirmation dialog (`Cancel` / `Disconnect & Close`) and executes guaranteed post-disconnect hook teardown before exit.
    - Dragging a tab onto an existing terminal pane snaps it into a horizontal or vertical split; dragging out detaches into a new window.
- **Far-Right Quick Actions:** `[ + Local ]`, `[ ⌘K Palette ]`, Sync status pill (subtle spinner while syncing, green E2EE lock when synced, amber badge if approval/offline), and Account/Server indicator (`TermBase Cloud` or custom self-hosted host).

### 2.2 The `Vaults` Launcher View (3-Column Master-Detail)
1. **Left Navigation Rail (`210px`, `#222222`):**
   - **Vault Switcher Dropdown** at top (`Personal Vault`, `Org: Acme Corp`, `Team: Platform SRE`, `All Vaults`) with E2EE lock + RBAC role badge (`Owner` / `Admin` / `Member` / `ReadOnly`).
   - Primary sections:
     - `Hosts` (with collapsible nested `Groups` tree underneath)
     - `SFTP`
     - `Port Forwarding`
     - `Keychain`
     - `Snippets`
     - `Workspaces`
     - `Known Hosts`
     - `Session Logs`
   - Bottom pinned utilities: `Import…` (`~/.ssh/config`, Termius, PuTTY), `Check for Updates` (always shows visible inline/toast status!), and `Settings`.
2. **Center Workspace Grid / List (`#1E1E1E`):**
   - Top action bar: instant fuzzy search input (`Filter hosts, groups, tags…`), quick-connect address bar (`user@host:port` + `Enter` to connect immediately), `[ + New Host ]`, `[ + New Group ]`, and compact Card / Dense List toggle.
   - Collapsible **Groups** section followed by **Hosts** rows/cards showing protocol pill (`SSH`, `MOSH`, `SERIAL`, `TELNET`, `SSM`, `K8S`), bold label, monospace `user@address:port`, jump-chain badge (`via bastion-prod`), and colored environment tag (`PRODUCTION`, `STAGING`, `LOCAL`).
   - Double-click (or `Enter`) opens the SSH terminal tab; hover quick-icons offer 1-click **SFTP** or **Edit**.
3. **Right Slide-Over Inspector (`320px`, `#222222`, collapsible):**
   - Clean, non-modal editor for creating/editing Hosts, Groups, Keychain items, Port Forwards, or Snippets without losing list context.
   - Explicitly marks inherited Group settings (`Inherited from Production Bastion`) with 1-click override.

### 2.3 Active Terminal & Split-Pane Workspace View
- **Full-Width Environment Banner (when host is `PRODUCTION` or `STAGING`, optional compact bar on `LOCAL`):**
  - Solid `26px` banner (`#7A0909` crimson for `PRODUCTION`, `#78350F` amber for `STAGING`) reading:  
    `PRODUCTION · SSHv2 (Ed25519) · deploy@prod-api-01 (via bastion-sg) · Safe Mode: Guarded`
  - Right-aligned pane utilities: `[ SFTP ]`, `[ Split ◫ ]`, `[ Snippets ]`, `[ Broadcast ]`, `[ AI ⌘⇧K ]`, `[ Tunnels ]`.
- **Multi-Pane Split Canvas (`#1E1E1E`):**
  - Up to **16 resizable panes** per workspace tab (arbitrary nested horizontal & vertical splits) separated by `1px #333333` dividers (active focused pane outlined with subtle `#555555` or active environment border).
  - Subtle non-blocking connection/reconnect overlay when handshaking or running a pre-connect hook (with live step progress + `Cancel` button—UI never freezes).
- **MultiExec Broadcast Bar (Docked Top/Bottom When Active):**
  - High-contrast amber bar (or **crimson pulsing border** if any targeted pane is `PRODUCTION`):  
    `BROADCASTING TO 4 OF 4 PANES (2 PRODUCTION) · [ Select Panes ] [ Send Snippet ] [ Stop Broadcast (Esc) ]`
- **Inline AI Shell Composer (`⌘⇧K` / `Ctrl+Shift+K`):**
  - Compact floating `#222222` overlay (`1px solid #3A3A3A`) anchored at the bottom of the active pane:
    - Prompt input (`Describe the command you want…`) + provider badge (`Claude`, `Gemini`, `OpenAI`, `Ollama`, or `Free Daily Tier: 18/20 left`).
    - Preview box showing the generated command in syntax-highlighted monospace, 1-line explanation, Safe Mode risk badge (`Read-Only` emerald / `Mutating` amber / `Destructive` crimson), and `[ Insert into Prompt (↩) ]` `[ Copy ]` `[ Cancel (Esc) ]`—never auto-executes silently.
- **Production Safe Mode Confirmation Sheet:**
  - Centered pure-neutral `#222222` modal with `#E5484D` crimson header when a destructive command is intercepted before hitting the remote PTY:
    - Displays target host(s) + environment pill, matched rule (`Recursive Force Delete`), exact intercepted command in monospace, and `[ Cancel (Esc) ]` vs `[ Authenticate & Run ]` (Touch ID / Face ID / Windows Hello / Polkit when `Guarded`).

### 2.4 Dual-Pane SFTP View
- Side-by-side equal-width panes (`#1E1E1E` / `#232323` zebra rows, `24px` dense height).
- Each pane header has a **Target Selector** (`Local Machine` or any saved SSH Host—enabling both **Local ↔ Remote** and **Remote ↔ Remote** transfers), editable breadcrumb path bar, Up/Refresh/New Folder/Hidden-Files toggles, and `Open Terminal Here`.
- Full drag-and-drop between panes, keyboard navigation, inline text file editor tab, and a compact bottom **Transfer Queue Drawer** displaying active parallel transfers, throughput (`MB/s`), progress bars, and `Pause`/`Retry`/`Cancel`.

### 2.5 Visual Port Forwarding Manager
- Card & table view of all saved tunnels grouped by Vault/Host.
- Visual 3-node diagram per rule:  
  `[ Local 127.0.0.1:5432 ] ──▶ [ SSH bastion-prod ] ──▶ [ Target db-primary.internal:5432 ]`
- One-click Start/Stop toggle, active status dot, live TX/RX throughput, connection counter, and a guided **New Port Forward Wizard** (`Local -L` / `Remote -R` / `Dynamic -D SOCKS5`).

---

## 3. Mobile UX (iOS & iPadOS — `apple/Sources/TermBaseMobile`)

- **iPadOS:** Full collapsible `Vaults` sidebar, horizontal tab bar, split-pane terminal workspaces, external Magic/Bluetooth keyboard parity (full `⌘K`, `⌘T`, `⌘W`, `⌘D`, `⌘⇧K`), and dual-pane SFTP.
- **iOS:**
  - Compact navigation stack (`Vaults → Groups → Hosts`), environment-tinted row accents, and swipe-to-connect / swipe-for-SFTP actions.
  - **Customizable Extra Keys Accessory Bar** pinned above the software keyboard: `Esc`, `Tab`, `Ctrl` (sticky toggle), `Alt/Meta`, `|`, `/`, `-`, `~`, arrow keys, `F1–F12`, and 1-tap `Snippets` / `AI Composer` drawer (automatically hides when a physical hardware keyboard is attached).
  - **Precision Touch Gestures:** Long-press & drag anywhere on the terminal (or slide across Spacebar) for smooth variable-speed arrow-key navigation; double-tap to send `Tab`; pinch-to-zoom font size.
  - **Hardware Biometric Security:** Face ID / Touch ID vault lock, Secure Enclave non-exportable SSH keys, and biometric Production Safe Mode prompts.

---

## 4. Default Cross-Platform Keymap

Ships cleanly across macOS, Linux, and Windows (user-rebindable in Settings):

| Action | macOS | Windows / Linux |
| :--- | :--- | :--- |
| Global Command Palette | `⌘ K` | `Ctrl + K` |
| Quick Tab Switcher | `⌘ J` | `Ctrl + J` |
| Open `Vaults` Launcher Tab | `⌘ 1` | `Ctrl + 1` |
| New Local Shell Tab | `⌘ T` | `Ctrl + T` |
| Close Active Pane / Tab | `⌘ W` | `Ctrl + W` |
| Split Pane Right (Vertical) | `⌘ D` | `Ctrl + Shift + D` |
| Split Pane Down (Horizontal) | `⇧ ⌘ D` | `Ctrl + Shift + E` |
| Focus / Zoom Active Pane | `⇧ ⌘ ↩` | `Ctrl + Shift + Enter` |
| Move Focus Between Panes | `⌥ ⌘ ←/→/↑/↓` | `Ctrl + Alt + ←/→/↑/↓` |
| Toggle MultiExec Broadcast | `⌥ ⌘ I` | `Ctrl + Alt + I` |
| Open Inline AI Shell Composer | `⇧ ⌘ K` | `Ctrl + Shift + K` |
| Open SFTP for Active Host | `⇧ ⌘ F` | `Ctrl + Shift + F` |
| Search Terminal Scrollback | `⌘ F` | `Ctrl + Shift + F` (or `Ctrl + F` in non-terminal views) |
| Snippets Quick Picker | `⇧ ⌘ S` | `Ctrl + Shift + S` |
| Clear Scrollback | `⌘ ⌫` / `⌃ L` | `Ctrl + Shift + K` / `Ctrl + L` |
