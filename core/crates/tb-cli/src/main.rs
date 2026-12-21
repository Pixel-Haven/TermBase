//! `termbase` CLI entrypoint (Milestone 0 foundation stub).

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use std::env;
use std::process::ExitCode;

use tb_core::CORE_VERSION;

fn main() -> ExitCode {
    let mut args = env::args().skip(1);
    match args.next().as_deref() {
        Some("--version" | "-V" | "version") => {
            println!("termbase {CORE_VERSION}");
            ExitCode::SUCCESS
        }
        None | Some("--help" | "-h" | "help") => {
            println!("TermBase CLI {CORE_VERSION} — Connect at native speed. Own the vault.");
            println!("Usage: termbase <ssh|sftp|tunnel|import|sync|mcp|version>");
            ExitCode::SUCCESS
        }
        Some(other) => {
            eprintln!("unknown command: {other}");
            ExitCode::FAILURE
        }
    }
}
