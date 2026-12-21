//! `termbase` CLI entrypoint (`version`, `import`, `safemode`, `keygen`, `mcp serve`).

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use std::env;
use std::fs;
use std::io::{self, BufRead, Write};
use std::process::ExitCode;

use tb_core::{CORE_VERSION, EnvironmentTier, SafeModeLevel};
use tb_import::{parse_ssh_config, parse_termius_json};
use tb_keys::{encode_recovery_key, generate_random_key_32};
use tb_mcp::handle_jsonrpc_request;
use tb_safemode::{SafeModeGuard, SafeModeVerdict};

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
            println!("  termbase safemode check <command>");
            println!("  termbase import ssh-config <path>");
            println!("  termbase import termius-json <path>");
            println!("  termbase keygen recovery");
            println!("  termbase mcp serve");
            ExitCode::SUCCESS
        }
        Some("safemode") => run_safemode(&args[1..]),
        Some("import") => run_import(&args[1..]),
        Some("keygen") => run_keygen(&args[1..]),
        Some("mcp") => run_mcp(&args[1..]),
        Some(other) => {
            eprintln!("unknown command: {other}");
            ExitCode::FAILURE
        }
    }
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

fn run_import(args: &[String]) -> ExitCode {
    let (Some(kind), Some(path)) = (args.first().map(String::as_str), args.get(1)) else {
        eprintln!("usage: termbase import <ssh-config|termius-json> <path>");
        return ExitCode::FAILURE;
    };
    let Ok(raw) = fs::read_to_string(path) else {
        eprintln!("failed to read {path}");
        return ExitCode::FAILURE;
    };
    match kind {
        "ssh-config" => {
            let res = parse_ssh_config(&raw, "personal");
            println!(
                "Parsed {} host(s) and {} tunnel(s) from {}",
                res.hosts.len(),
                res.tunnels.len(),
                path
            );
            ExitCode::SUCCESS
        }
        "termius-json" => match parse_termius_json(&raw, "personal") {
            Ok(res) => {
                println!("Parsed {} host(s) from {}", res.hosts.len(), path);
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("import failed: {e}");
                ExitCode::FAILURE
            }
        },
        _ => {
            eprintln!("unsupported import format: {kind}");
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
    if args.first().map(String::as_str) != Some("serve") {
        eprintln!("usage: termbase mcp serve");
        return ExitCode::FAILURE;
    }
    let stdin = io::stdin();
    let mut stdout = io::stdout();
    for line in stdin.lock().lines().map_while(Result::ok) {
        if line.trim().is_empty() {
            continue;
        }
        let resp = handle_jsonrpc_request(&line, &[]);
        if let Ok(encoded) = serde_json::to_string(&resp) {
            let _ = writeln!(stdout, "{encoded}");
            let _ = stdout.flush();
        }
    }
    ExitCode::SUCCESS
}
