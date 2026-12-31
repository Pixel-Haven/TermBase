# TermBase Local MCP Server (`termbase mcp serve`)

TermBase includes a native, zero-dependency **Model Context Protocol (MCP)** stdio server (`JSON-RPC 2.0`, protocol `2024-11-05`) built directly into the `termbase` CLI binary.

Any MCP-compatible AI coding agent — **Claude Code, Claude Desktop, Cursor, Antigravity, OpenAI Codex, Windsurf, VS Code Copilot**, or custom stdio clients — can inspect your TermBase vaults, folders, saved connections, snippets, tunnels, workspaces, and pinned host keys, and execute **Safe-Mode-gated SSH & SFTP operations** directly against your saved connections.

---

## Security Architecture: ZERO Keychain Access

> **Hard Invariant — Enforced in Rust Core (`tb-mcp`)**  
> Keychain items, SSH private keys, passwords, passphrases, OAuth tokens, refresh tokens, hook commands, and Suite `tb1` Vault Keys are **STRICTLY NEVER EXPOSED** over MCP.

- **No Keychain tools or resources exist** in the MCP schema (`tools/list` and `resources/list` never advertise any Keychain endpoint; requests to `termbase://keychain` or unknown tools are rejected).
- **Zero credential metadata leakage:** `list_hosts`, `get_host`, `list_groups`, and `list_vaults` strictly strip `keychain_item_id`, `default_keychain_item_id`, `pre_connect_hook`, `post_disconnect_hook`, and Keychain counts.
- **In-process transparent authentication:** When an AI agent runs `ssh_exec`, `sftp_list`, `sftp_read`, or `sftp_stat` against a saved host (`host_id` or `label`), `termbase` reads the credential locally inside the Rust process (`zeroize::Zeroizing<String>`), authenticates the `russh` session directly, immediately zeroizes the buffer, and returns **only** stdout/stderr/exit-code or SFTP file output. The AI agent never sees or touches any secret.
- **Per-host AI privacy (`ai_policy`):** Any host configured with `ai_policy = never` is completely blocked from `ssh_exec` and `sftp_*`.
- **Production Safe Mode (`tb-safemode`):**
  - **Default mode (`termbase mcp serve`):** Read-only diagnostics are allowed; mutating and destructive remote commands are **blocked**.
  - **Strict read-only mode (`termbase mcp serve --read-only`):** Blocks mutating and destructive commands across **all** environments (including `local` and `default`).
  - **Mutating opt-in mode (`termbase mcp serve --allow-mutating`):** Allows non-destructive mutating commands (Production hosts additionally require `confirm_mutating: true`). Destructive commands (`rm -rf`, `mkfs`, `dd`, `shutdown`, `reboot`, `kubectl delete`, `DROP DATABASE`, etc.) remain **blocked**.
- **Live vault reload:** Every MCP request reads the latest `vault.json` and `vault_names.json` from disk (`~/.config/termbase/`), so connections and synced org/team vaults added in the desktop app appear immediately with no server restart.

---

## Finding the `termbase` Binary

Every TermBase desktop install bundles the `termbase` CLI & MCP server out of the box:

| Platform | Default Bundled Path |
| :--- | :--- |
| **macOS** | `/Applications/TermBase.app/Contents/Helpers/termbase` *(also in `termbase-cli-*.tar.gz`)* |
| **Windows** | `%LOCALAPPDATA%\Programs\TermBase\cli\termbase.exe` *(also added to `PATH` by the installer as `termbase`)* |
| **Linux (`.deb` / `.rpm`)** | `/usr/bin/termbase` *(on `PATH` as `termbase`)* |
| **Linux (`.AppImage`)** | `/path/to/TermBase-0.1.0-linux-amd64.AppImage` *(automatically dispatches `mcp serve` to the bundled CLI)* |
| **Linux (`.tar.gz` + `install.sh`)** | `~/.local/bin/termbase` |

> **Tip:** In the TermBase desktop app (macOS, Windows, and Linux), click the **MCP icon** in the top-right toolbar or open the Command Palette (`⌘K` / `Ctrl+K`) → **AI Agents & MCP Server…** to copy a pre-filled config with your exact detected binary path.
>
> You can also generate ready-to-paste config directly from the CLI:
> ```bash
> termbase mcp config --client claude-code
> termbase mcp config --client cursor
> termbase mcp config --client antigravity
> termbase mcp config --client codex
> termbase mcp config --client vscode
> ```

---

## Setup Instructions by AI Agent

### 1. Claude Code (CLI)

**macOS:**
```bash
claude mcp add termbase -- "/Applications/TermBase.app/Contents/Helpers/termbase" mcp serve
```

**Windows (PowerShell):**
```powershell
claude mcp add termbase -- "$env:LOCALAPPDATA\Programs\TermBase\cli\termbase.exe" mcp serve
```

**Linux:**
```bash
claude mcp add termbase -- termbase mcp serve
```

*(Append `--allow-mutating` if you want to opt into non-destructive mutating commands.)*

---

### 2. Claude Desktop

Edit your Claude Desktop config file:
- **macOS:** `~/Library/Application Support/Claude/claude_desktop_config.json`
- **Windows:** `%APPDATA%\Claude\claude_desktop_config.json`
- **Linux:** `~/.config/Claude/claude_desktop_config.json`

```json
{
  "mcpServers": {
    "termbase": {
      "command": "/Applications/TermBase.app/Contents/Helpers/termbase",
      "args": ["mcp", "serve"]
    }
  }
}
```

*(On Windows use `"command": "C:\\Users\\<you>\\AppData\\Local\\Programs\\TermBase\\cli\\termbase.exe"` or `"termbase"`; on Linux use `"/usr/bin/termbase"` or your `.AppImage` path.)*

---

### 3. Cursor

Add to `~/.cursor/mcp.json` (global) or `.cursor/mcp.json` (project):

```json
{
  "mcpServers": {
    "termbase": {
      "command": "/Applications/TermBase.app/Contents/Helpers/termbase",
      "args": ["mcp", "serve"]
    }
  }
}
```

---

### 4. Antigravity (Google Antigravity / Gemini)

Add to `~/.gemini/antigravity/mcp_config.json`:

```json
{
  "mcpServers": {
    "termbase": {
      "command": "/Applications/TermBase.app/Contents/Helpers/termbase",
      "args": ["mcp", "serve"]
    }
  }
}
```

---

### 5. OpenAI Codex CLI

Add to `~/.codex/config.toml`:

```toml
[mcp_servers.termbase]
command = "/Applications/TermBase.app/Contents/Helpers/termbase"
args = ["mcp", "serve"]
```

---

### 6. VS Code (Copilot MCP)

Add to `.vscode/mcp.json`:

```json
{
  "servers": {
    "termbase": {
      "type": "stdio",
      "command": "/Applications/TermBase.app/Contents/Helpers/termbase",
      "args": ["mcp", "serve"]
    }
  }
}
```

---

## CLI Flags & Environment Variables

| Option / Env | Description |
| :--- | :--- |
| `--vault <path>` / `TERMBASE_VAULT_PATH` | Override path to `vault.json` (default: `~/.config/termbase/vault.json`). |
| `--read-only` | Strict read-only mode — blocks mutating & destructive commands on every host regardless of environment. |
| `--allow-mutating` | Opt into non-destructive mutating commands via `ssh_exec` (Production hosts still require `confirm_mutating: true`; destructive commands remain blocked). |

---

## Available MCP Tools (14)

### Vaults, Folders & Inventory (Read-Only, Zero Secrets)
| Tool | Description |
| :--- | :--- |
| `list_vaults` | List Personal, Organization, Team, and linked self-hosted vaults with human-readable names and resource counts (never Keychain counts). |
| `list_groups` | List host folders/groups (optional `vault_id` filter) with hierarchy and host counts. |
| `list_hosts` | List saved connections (filterable by `vault_id`, `group_id`, `environment`, `protocol`, `tag`, `query`). Omits Keychain IDs & secrets. |
| `get_host` | Fetch full non-secret metadata + associated tunnels for a single host by `host_id` or `label`. |
| `list_snippets` | List saved command snippets and runbooks (filterable by `vault_id` and `query`). |
| `list_tunnels` | List saved SSH port-forwarding rules (`-L`, `-R`, `-D`, filterable by `vault_id` and `host_id`). |
| `list_workspaces` | List saved split-pane terminal workspace layouts (filterable by `vault_id`). |
| `list_known_hosts` | List public TOFU SHA-256 host key & RDP certificate fingerprints pinned on this device. |

### Safe Mode, Reachability, SSH & SFTP Operations
| Tool | Description |
| :--- | :--- |
| `check_safemode` | Evaluate a command against TermBase Production Safe Mode for a `host_id`/`label` or `environment`. |
| `test_connection` | Probe live TCP reachability and latency (ms) to a saved host (`timeout_seconds`: 1–15, default 5). |
| `ssh_exec` | Run a command on a saved SSH host (`host_id` or `label`, `command`, `timeout_seconds` 1–120 default 30, `confirm_mutating`). Authenticates locally without exposing credentials; enforces `ai_policy` & Safe Mode; caps output at 256 KiB. |
| `sftp_list` | List a remote directory on a saved SSH host (`host_id` or `label`, `path` default `.`). |
| `sftp_read` | Read up to `max_bytes` (default 64 KiB, max 512 KiB) of a remote file on a saved SSH host via native SFTP. |
| `sftp_stat` | Inspect remote file/directory metadata (type, size, POSIX permissions, mtime). |

---

## Available MCP Resources (5)

- `termbase://vaults` — All Personal, Organization, and Team vaults (`application/json`)
- `termbase://hosts` — All saved host metadata (`application/json`, zero secrets)
- `termbase://snippets` — Saved operational snippets (`application/json`)
- `termbase://tunnels` — Saved port-forwarding definitions (`application/json`)
- `termbase://workspaces` — Saved split-pane workspace layouts (`application/json`)

*(Keychain resources do not exist and are rejected if requested.)*

---

## Quick Verification Smoke Test

Verify your MCP server responds cleanly over stdio before wiring it into an AI agent:

```bash
printf '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}\n{"jsonrpc":"2.0","method":"notifications/initialized"}\n{"jsonrpc":"2.0","id":2,"method":"tools/list"}\n{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"list_vaults","arguments":{}}}\n' \
  | /Applications/TermBase.app/Contents/Helpers/termbase mcp serve
```
