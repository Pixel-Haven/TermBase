//! `termbase` CLI entrypoint (`version`, `hosts`, `ssh`, `sftp`, `tunnel`, `serial`,
//! `sync`, `import`, `safemode`, `keygen`, `mcp serve`).

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use std::env;
use std::fs;
use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use tb_cloud_api::CloudApiClient;
use tb_core::{CORE_VERSION, EnvironmentTier, SafeModeLevel};
use tb_import::{ImportSourceFormat, discover_local_sources, parse_import, supported_importers};
use tb_keys::{encode_recovery_key, generate_random_key_32};
use tb_mcp::{McpServerConfig, handle_jsonrpc_message_async};
use tb_rdp::{DEFAULT_RDP_PORT, probe_tcp as rdp_probe_tcp};
use tb_safemode::{SafeModeGuard, SafeModeVerdict};
use tb_serial::list_ports;
use tb_sftp::SftpClient;
use tb_ssh::{KnownHostsStore, SshAuth, SshClient, SshConnectParams};
use tb_storage::{load_vault, save_vault_atomic};
use tb_tunnel::{TunnelTelemetry, run_local_forward};
use tokio::net::TcpStream;
use tokio::sync::{Mutex, watch};
use zeroize::Zeroizing;

fn default_vault_path() -> PathBuf {
    if let Ok(p) = env::var("TERMBASE_VAULT_PATH")
        && !p.trim().is_empty()
    {
        return PathBuf::from(p);
    }
    let home = env::var("HOME")
        .or_else(|_| env::var("USERPROFILE"))
        .unwrap_or_else(|_| ".".to_owned());
    PathBuf::from(home)
        .join(".config")
        .join("termbase")
        .join("vault.json")
}

fn default_known_hosts_path() -> PathBuf {
    default_vault_path().with_file_name("known_hosts.json")
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--version" | "-V" | "version") => {
            println!("termbase {CORE_VERSION}");
            ExitCode::SUCCESS
        }
        None | Some("--help" | "-h" | "help") => {
            println!("TermBase CLI {CORE_VERSION} — Connect at native speed. Own the vault.");
            println!("Usage:");
            println!("  termbase version");
            println!("  termbase hosts list");
            println!("  termbase import list");
            println!(
                "  termbase import <auto|termius|termius-csv|ssh-config|putty|mobaxterm|tabby|securecrt|royaltsx|mremoteng|electerm|iterm2|rdp> <path> [--save]"
            );
            println!("  termbase ssh <user@host> [--port N] [--cmd CMD]");
            println!("  termbase rdp probe <host> [--port 3389]");
            println!("  termbase sftp ls <user@host> <remote_path> [--port N]");
            println!("  termbase tunnel -L <bind_addr> <target_host> <target_port>");
            println!("  termbase serial list");
            println!("  termbase sync status [--origin URL]");
            println!("  termbase safemode check <command>");
            println!("  termbase keygen recovery");
            println!("  termbase mcp serve [--vault PATH] [--allow-mutating] [--read-only]");
            println!(
                "  termbase mcp config [--client claude-code|claude-desktop|cursor|antigravity|codex|vscode|generic] [--allow-mutating] [--read-only]"
            );
            ExitCode::SUCCESS
        }
        Some("hosts") => run_hosts(&args[1..]),
        Some("import") => run_import(&args[1..]),
        Some("ssh") => run_ssh(&args[1..]),
        Some("rdp") => run_rdp(&args[1..]),
        Some("sftp") => run_sftp(&args[1..]),
        Some("tunnel") => run_tunnel(&args[1..]),
        Some("serial") => run_serial(&args[1..]),
        Some("sync") => run_sync(&args[1..]),
        Some("safemode") => run_safemode(&args[1..]),
        Some("keygen") => run_keygen(&args[1..]),
        Some("mcp") => run_mcp(&args[1..]),
        Some(other) => {
            eprintln!("unknown command: {other}");
            ExitCode::FAILURE
        }
    }
}

fn run_hosts(args: &[String]) -> ExitCode {
    if args.first().map(String::as_str) != Some("list") {
        eprintln!("usage: termbase hosts list");
        return ExitCode::FAILURE;
    }
    let path = default_vault_path();
    let doc = match load_vault(&path) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("failed to load vault {}: {e}", path.display());
            return ExitCode::FAILURE;
        }
    };
    if doc.hosts.is_empty() {
        println!(
            "No hosts saved in {}. Import with `termbase import ssh-config ~/.ssh/config --save`.",
            path.display()
        );
        return ExitCode::SUCCESS;
    }
    for h in &doc.hosts {
        println!(
            "{:<20} {:<10} {}@{}:{}  [{:?}]",
            h.label,
            format!("{:?}", h.protocol),
            h.username.as_deref().unwrap_or("root"),
            h.address,
            h.port.or_else(|| h.protocol.default_port()).unwrap_or(0),
            h.environment
        );
    }
    ExitCode::SUCCESS
}

fn run_safemode(args: &[String]) -> ExitCode {
    if args.first().map(String::as_str) != Some("check") || args.len() < 2 {
        eprintln!("usage: termbase safemode check <command>");
        return ExitCode::FAILURE;
    }
    let cmd = args[1..].join(" ");
    let Ok(guard) = SafeModeGuard::builtin() else {
        eprintln!("failed to initialize SafeModeGuard");
        return ExitCode::FAILURE;
    };
    match guard.evaluate(
        &cmd,
        EnvironmentTier::Production,
        SafeModeLevel::Guarded,
        true,
    ) {
        SafeModeVerdict::Allow { risk } => {
            println!("ALLOW ({risk:?})");
            ExitCode::SUCCESS
        }
        SafeModeVerdict::Challenge(ch) => {
            println!("BLOCKED [{}]: {}", ch.rule_name, ch.command);
            ExitCode::from(2)
        }
    }
}

#[allow(clippy::too_many_lines)]
fn run_import(args: &[String]) -> ExitCode {
    if args.first().map(String::as_str) == Some("list") {
        println!("Supported TermBase competitor import formats:");
        for d in supported_importers() {
            println!("  {:<14} {:<32} {}", d.id, d.name, d.export_hint);
        }
        let local = discover_local_sources();
        if !local.is_empty() {
            println!("\nDiscovered local configs:");
            for s in local {
                println!("  {:<14} {}", s.format_id, s.path);
            }
        }
        return ExitCode::SUCCESS;
    }

    let (Some(kind), Some(path)) = (args.first().map(String::as_str), args.get(1)) else {
        eprintln!(
            "usage: termbase import list | termbase import <auto|termius|termius-csv|ssh-config|putty|mobaxterm|tabby|securecrt|royaltsx|mremoteng|electerm|iterm2|rdp> <path> [--save]"
        );
        return ExitCode::FAILURE;
    };
    let Some(fmt) = ImportSourceFormat::from_slug(kind) else {
        eprintln!(
            "unsupported import format: {kind} (run `termbase import list` to see all supported formats)"
        );
        return ExitCode::FAILURE;
    };
    let should_save = args.iter().any(|a| a == "--save");
    let target_path = PathBuf::from(path);
    let raw = if target_path.is_dir() {
        // Combine Unix session directory (e.g. ~/.putty/sessions/*) cleanly into INI sections
        let mut combined = String::new();
        let Ok(entries) = fs::read_dir(&target_path) else {
            eprintln!("failed to read directory {path}");
            return ExitCode::FAILURE;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_file()
                && let Ok(body) = fs::read_to_string(&p)
            {
                let name = p.file_name().map_or_else(
                    || "session".to_owned(),
                    |n| n.to_string_lossy().into_owned(),
                );
                combined.push('[');
                combined.push_str(&name);
                combined.push_str("]\n");
                combined.push_str(&body);
                combined.push('\n');
            }
        }
        combined
    } else {
        let Ok(file_str) = fs::read_to_string(&target_path) else {
            eprintln!("failed to read {path}");
            return ExitCode::FAILURE;
        };
        file_str
    };

    let summary = match parse_import(fmt, &raw, Some(path), "personal") {
        Ok(res) => res,
        Err(e) => {
            eprintln!("import failed: {e}");
            return ExitCode::FAILURE;
        }
    };
    let detected_name = summary.detected_format.unwrap_or(fmt).display_name();
    println!(
        "[{detected_name}] Parsed {} host(s) and {} tunnel(s) from {path}",
        summary.hosts.len(),
        summary.tunnels.len()
    );
    for w in &summary.warnings {
        eprintln!("  warning: {w}");
    }
    if should_save {
        let vault_path = default_vault_path();
        let mut doc = load_vault(&vault_path).unwrap_or_default();
        let mut added_hosts: usize = 0;
        let mut added_tunnels: usize = 0;
        for h in summary.hosts {
            let duplicate = doc.hosts.iter().any(|existing| {
                existing.id == h.id
                    || (existing.protocol == h.protocol
                        && existing.address.eq_ignore_ascii_case(&h.address)
                        && existing.port == h.port
                        && existing.username == h.username)
            });
            if !duplicate {
                doc.hosts.push(h);
                added_hosts += 1;
            }
        }
        for t in summary.tunnels {
            if !doc.tunnels.iter().any(|existing| existing.id == t.id) {
                doc.tunnels.push(t);
                added_tunnels += 1;
            }
        }
        if let Err(e) = save_vault_atomic(&vault_path, &doc) {
            eprintln!("failed to save vault: {e}");
            return ExitCode::FAILURE;
        }
        println!(
            "Saved {added_hosts} new host(s) and {added_tunnels} new tunnel(s) to {} (0600 atomic write).",
            vault_path.display()
        );
    }
    ExitCode::SUCCESS
}

fn run_ssh(args: &[String]) -> ExitCode {
    let Some(target) = args.first() else {
        eprintln!("usage: termbase ssh <user@host> [--port N] [--cmd CMD]");
        return ExitCode::FAILURE;
    };
    let (user, host) = match target.split_once('@') {
        Some((u, h)) => (u.to_owned(), h.to_owned()),
        None => (
            env::var("USER").unwrap_or_else(|_| "root".to_owned()),
            target.clone(),
        ),
    };
    let port = flag_value(args, "--port")
        .and_then(|v| v.parse::<u16>().ok())
        .unwrap_or(22);
    let cmd = flag_value(args, "--cmd").unwrap_or_else(|| "uname -a".to_owned());
    let auth = match env::var("TERMBASE_SSH_KEY_FILE") {
        Ok(p) if !p.trim().is_empty() => match fs::read_to_string(&p) {
            Ok(pem) => SshAuth::PrivateKey {
                pem: Zeroizing::new(pem),
                passphrase: env::var("TERMBASE_SSH_KEY_PASSPHRASE")
                    .ok()
                    .map(Zeroizing::new),
            },
            Err(e) => {
                eprintln!("failed to read key file {p}: {e}");
                return ExitCode::FAILURE;
            }
        },
        _ => match env::var("TERMBASE_SSH_PASSWORD") {
            Ok(pw) if !pw.is_empty() => SshAuth::Password(Zeroizing::new(pw)),
            _ => SshAuth::None,
        },
    };
    let rt = match tokio::runtime::Runtime::new() {
        Ok(r) => r,
        Err(e) => {
            eprintln!("tokio runtime error: {e}");
            return ExitCode::FAILURE;
        }
    };
    let kh_path = default_known_hosts_path();
    let store = Arc::new(Mutex::new(
        KnownHostsStore::load(&kh_path).unwrap_or_default(),
    ));
    let res = rt.block_on(async {
        let client = SshClient::connect(
            SshConnectParams {
                host,
                port,
                username: user,
                auth,
                accept_new_host_key: true,
                timeout: Duration::from_secs(20),
            },
            Arc::clone(&store),
        )
        .await?;
        let out = client.exec(&cmd).await?;
        let _ = client.disconnect().await;
        Ok::<_, tb_core::TermBaseError>(out)
    });
    if let Ok(guard) = store.try_lock() {
        let _ = guard.save(&kh_path);
    }
    match res {
        Ok(out) => {
            print!("{}", out.stdout);
            eprint!("{}", out.stderr);
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("ssh error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run_rdp(args: &[String]) -> ExitCode {
    if args.first().map(String::as_str) != Some("probe") || args.len() < 2 {
        eprintln!("usage: termbase rdp probe <host> [--port 3389]");
        return ExitCode::FAILURE;
    }
    let host = &args[1];
    let port = flag_value(args, "--port")
        .and_then(|v| v.parse::<u16>().ok())
        .unwrap_or(DEFAULT_RDP_PORT);
    let Ok(rt) = tokio::runtime::Runtime::new() else {
        eprintln!("failed to start async runtime");
        return ExitCode::FAILURE;
    };
    match rt.block_on(rdp_probe_tcp(host, port, Duration::from_secs(10))) {
        Ok(addr) => {
            println!("RDP endpoint reachable: {addr}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("rdp error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run_sftp(args: &[String]) -> ExitCode {
    if args.first().map(String::as_str) != Some("ls") || args.len() < 3 {
        eprintln!("usage: termbase sftp ls <user@host> <remote_path> [--port N]");
        return ExitCode::FAILURE;
    }
    let target = &args[1];
    let remote_path = &args[2];
    let (user, host) = match target.split_once('@') {
        Some((u, h)) => (u.to_owned(), h.to_owned()),
        None => (
            env::var("USER").unwrap_or_else(|_| "root".to_owned()),
            target.clone(),
        ),
    };
    let port = flag_value(args, "--port")
        .and_then(|v| v.parse::<u16>().ok())
        .unwrap_or(22);
    let auth = env::var("TERMBASE_SSH_PASSWORD")
        .map_or(SshAuth::None, |pw| SshAuth::Password(Zeroizing::new(pw)));
    let Ok(rt) = tokio::runtime::Runtime::new() else {
        eprintln!("failed to start async runtime");
        return ExitCode::FAILURE;
    };
    let store = Arc::new(Mutex::new(
        KnownHostsStore::load(&default_known_hosts_path()).unwrap_or_default(),
    ));
    let res = rt.block_on(async {
        let ssh = SshClient::connect(
            SshConnectParams {
                host,
                port,
                username: user,
                auth,
                accept_new_host_key: true,
                timeout: Duration::from_secs(20),
            },
            store,
        )
        .await?;
        let sftp = SftpClient::open(&ssh).await?;
        let entries = sftp.list_dir(remote_path).await?;
        let _ = sftp.close().await;
        let _ = ssh.disconnect().await;
        Ok::<_, tb_core::TermBaseError>(entries)
    });
    match res {
        Ok(entries) => {
            for e in entries {
                println!("{} {:>10}  {}", e.mode_symbolic, e.size_bytes, e.name);
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("sftp error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run_tunnel(args: &[String]) -> ExitCode {
    if args.first().map(String::as_str) != Some("-L") || args.len() < 4 {
        eprintln!("usage: termbase tunnel -L <bind_addr> <target_host> <target_port>");
        return ExitCode::FAILURE;
    }
    let bind_addr = args[1].clone();
    let target_host = args[2].clone();
    let Ok(target_port) = args[3].parse::<u16>() else {
        eprintln!("invalid target_port");
        return ExitCode::FAILURE;
    };
    let Ok(rt) = tokio::runtime::Runtime::new() else {
        eprintln!("failed to start async runtime");
        return ExitCode::FAILURE;
    };
    let tel = Arc::new(TunnelTelemetry::default());
    let (_tx, rx) = watch::channel(false);
    println!("Forwarding {bind_addr} -> {target_host}:{target_port} (Ctrl+C to stop)");
    match rt.block_on(run_local_forward(
        &bind_addr,
        target_host,
        target_port,
        tel,
        rx,
        |h, p| async move {
            TcpStream::connect(format!("{h}:{p}")).await.map_err(|e| {
                tb_core::TermBaseError::new(tb_core::ErrorCode::TransportError, e.to_string())
            })
        },
    )) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("tunnel error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run_serial(args: &[String]) -> ExitCode {
    if args.first().map(String::as_str) != Some("list") {
        eprintln!("usage: termbase serial list");
        return ExitCode::FAILURE;
    }
    match list_ports() {
        Ok(ports) => {
            for p in ports {
                println!(
                    "{:<28} {:<10} {}",
                    p.port_name,
                    p.port_type,
                    p.product.unwrap_or_default()
                );
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("serial error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run_sync(args: &[String]) -> ExitCode {
    if args.first().map(String::as_str) != Some("status") {
        eprintln!("usage: termbase sync status [--origin URL]");
        return ExitCode::FAILURE;
    }
    let origin =
        flag_value(args, "--origin").unwrap_or_else(|| "https://api.termbase.app".to_owned());
    let Ok(rt) = tokio::runtime::Runtime::new() else {
        eprintln!("failed to start async runtime");
        return ExitCode::FAILURE;
    };
    let res = rt.block_on(async {
        let client = CloudApiClient::new(&origin)?;
        let hz = client.healthz().await?;
        let prov = client.auth_providers().await?;
        Ok::<_, tb_core::TermBaseError>((hz, prov))
    });
    match res {
        Ok((hz, prov)) => {
            println!("origin={origin} health={hz} providers={prov:?}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("sync status error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run_keygen(args: &[String]) -> ExitCode {
    if args.first().map(String::as_str) != Some("recovery") {
        eprintln!("usage: termbase keygen recovery");
        return ExitCode::FAILURE;
    }
    match generate_random_key_32() {
        Ok(key) => {
            println!("{}", encode_recovery_key(&key));
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("keygen failed: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run_mcp(args: &[String]) -> ExitCode {
    match args.first().map(String::as_str) {
        Some("serve") => run_mcp_serve(&args[1..]),
        Some("config") => run_mcp_config(&args[1..]),
        _ => {
            eprintln!("usage:");
            eprintln!("  termbase mcp serve [--vault PATH] [--allow-mutating] [--read-only]");
            eprintln!(
                "  termbase mcp config [--client claude-code|claude-desktop|cursor|antigravity|codex|vscode|generic] [--allow-mutating] [--read-only]"
            );
            ExitCode::FAILURE
        }
    }
}

fn run_mcp_serve(args: &[String]) -> ExitCode {
    let vault_path = flag_value(args, "--vault").map_or_else(default_vault_path, PathBuf::from);
    let allow_mutating = args.iter().any(|a| a == "--allow-mutating");
    let read_only_only = args.iter().any(|a| a == "--read-only");
    let cfg = McpServerConfig {
        vault_path,
        allow_mutating,
        read_only_only,
    };

    // Use 8 MiB worker thread stacks so russh handshakes never overflow 1 MiB default stacks on Windows.
    let Ok(rt) = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_stack_size(8 * 1024 * 1024)
        .build()
    else {
        eprintln!("failed to initialize async runtime for MCP server");
        return ExitCode::FAILURE;
    };

    let stdin = io::stdin();
    let mut stdout = io::stdout();
    for line in stdin.lock().lines().map_while(Result::ok) {
        if line.trim().is_empty() {
            continue;
        }
        if let Some(resp) = rt.block_on(handle_jsonrpc_message_async(&line, &cfg))
            && let Ok(encoded) = serde_json::to_string(&resp)
        {
            let _ = writeln!(stdout, "{encoded}");
            let _ = stdout.flush();
        }
    }
    ExitCode::SUCCESS
}

fn run_mcp_config(args: &[String]) -> ExitCode {
    let client = flag_value(args, "--client").unwrap_or_else(|| "generic".to_owned());
    let allow_mutating = args.iter().any(|a| a == "--allow-mutating");
    let read_only_only = args.iter().any(|a| a == "--read-only");
    let bin = env::current_exe()
        .ok()
        .and_then(|p| p.to_str().map(str::to_owned))
        .unwrap_or_else(|| "termbase".to_owned());
    let mut cmd_args = vec!["mcp".to_owned(), "serve".to_owned()];
    if read_only_only {
        cmd_args.push("--read-only".to_owned());
    } else if allow_mutating {
        cmd_args.push("--allow-mutating".to_owned());
    }

    match client.to_lowercase().as_str() {
        "claude-code" => {
            let joined = cmd_args.join(" ");
            println!("claude mcp add termbase -- \"{bin}\" {joined}");
        }
        "codex" => {
            let args_toml: Vec<String> = cmd_args.iter().map(|a| format!("\"{a}\"")).collect();
            println!("[mcp_servers.termbase]");
            println!("command = \"{bin}\"");
            println!("args = [{}]", args_toml.join(", "));
        }
        "vscode" => {
            let payload = serde_json::json!({
                "servers": {
                    "termbase": {
                        "type": "stdio",
                        "command": bin,
                        "args": cmd_args
                    }
                }
            });
            println!(
                "{}",
                serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".to_owned())
            );
        }
        _ => {
            // Claude Desktop, Cursor, Antigravity, Windsurf, Generic mcpServers JSON
            let payload = serde_json::json!({
                "mcpServers": {
                    "termbase": {
                        "command": bin,
                        "args": cmd_args
                    }
                }
            });
            println!(
                "{}",
                serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".to_owned())
            );
        }
    }
    ExitCode::SUCCESS
}

fn flag_value(args: &[String], name: &str) -> Option<String> {
    args.windows(2).find_map(|w| {
        if w[0] == name {
            Some(w[1].clone())
        } else {
            None
        }
    })
}
