# TermBase — Production Launch Readiness Runbook

This runbook documents every verified artifact and the exact final operator steps to launch **TermBase** to production on PixelHaven infrastructure (`cooli.pixelhaven.mv` + Cloudflare Pages `termbase.app`).

---

## 1. Local Verification Matrix (Completed)

- [x] **M0 Foundation:** Canonical `core/openapi/v2.openapi.json` (36 paths, OpenAPI 3.1.0), 24 Rust crates (`cargo fmt`, `cargo clippy --all-targets -- -D warnings`, `cargo test`), Go 1.26 module, 6 GitHub Actions workflows, pure-neutral brand SVGs (`brand/icons/`).
- [x] **M1 `termbase-cloud` (Go 1.26 + PostgreSQL 18):** Verified with `golangci-lint` (`0 issues`), `go vet`, `go test -race ./...` against live `postgres:18-alpine` (native `uuidv7()`, OAuth2 PKCE S256 + refresh reuse revocation, Ed25519 JWKS entitlements, 4-tier RBAC, DPoP + OCC + Idempotency E2EE sync, CSV audit export, Swipe HMAC webhook, `bootstrap` CLI, strict `PROFILE=selfhosted` zero-egress test), distroless `cloud/Dockerfile`, Docker Compose, and Kubernetes Helm chart with air-gap `NetworkPolicy`.
- [x] **M2 `termbase-core` (Rust):** Clean-room `tb-term` (VT100/256color/Truecolor/OSC/DEC 2026), zero-I/O `tb-keys` Suite `tb1` (`aws-lc-rs`), `tb-safemode`, `tb-records`, `tb-import`, `tb-hooks` (`0600` ledger), `tb-sftp` (4 MiB zero-disk remote↔remote streaming), `tb-telnet`, `tb-ssh` (TOFU MITM block), `tb-jump` (AWS SSM & `kubectl exec`), `tb-pty` (Unix `openpty`), `tb-mcp` (Safe Mode gated), `tb-cli`, and `tb-ffi` (`libtb_ffi.a` 16-byte zero-copy C ABI).
- [x] **M3 Apple (`apple/`):** Swift 6 `TermBaseKit`, `TermBaseMac` (CoreText + live Rust PTY + Safe Mode sheet + pure-neutral themes), `TermBaseMobile` (iOS/iPadOS Extra Keys bar), 5/5 live Swift↔Rust FFI tests passing, and `apple/scripts/package_macos_dmg.sh` pinning Developer ID designated requirement + `<TEAM_ID>.app.termbase.shared` Keychain access group.
- [x] **M4 Linux & Windows (`linux/`, `windows/`):** Native Rust GTK 4 + libadwaita app + Flatpak/AppStream manifests (`cargo clippy`/`test` passing) and C# WinUI 3 Native AOT solution with `[LibraryImport("tb_ffi")]` + MSIX manifest.
- [x] **M5 Security E2E:** Verified member removal + Vault Key rotation blocks removed member while preserving historical decryption via Key Ring, AWS SSM/`kubectl exec` argv validation, and MCP Safe Mode gating.
- [x] **M6 Web (`web/`) & Benchmarks (`benchmarks/`):** Pure-neutral Cloudflare Pages site (`index.html`, `pricing.html`, `portal.html`, `donate.html`, `docs.html`, `agents.html`, `llms.txt`, `llms-full.txt`, `_worker.js`) + open benchmark harness (`benchmarks/run_benchmarks.sh`).

---

## 2. Final Production Deployment Steps (Awaiting Operator Confirmation)

1. **GitHub Repository & Release Tag:**
   - Push `main` to `github.com/Pixel-Haven/TermBase` so GitHub Actions runs across macOS, Ubuntu, and Windows runners.
2. **Coolify Backend (`cooli.pixelhaven.mv`):**
   - Create project `TermBase` (env `production`), provision `termbase-postgres` (`postgres:18-alpine`, internal Coolify network), and deploy `termbase-cloud` (`cloud/Dockerfile`, domain `https://api.termbase.app`, `PROFILE=saas`, `PUBLIC_ORIGIN=https://api.termbase.app`, `SIGNING_ED25519_SEED_B64`, `SWIPE_API_KEY`, `SWIPE_WEBHOOK_SECRET`, optional `CF_AI_ACCOUNT_ID` + `CF_AI_API_TOKEN`).
3. **Cloudflare Pages & DNS (`termbase.app`):**
   - Connect Cloudflare Pages project `termbase` to `Pixel-Haven/TermBase` (`destination_dir: web`) and attach custom domains `termbase.app`, `www.termbase.app`, `docs.termbase.app`, `account.termbase.app`, `share.termbase.app`.
4. **Release Signing & Security Audit:**
   - Run `apple/scripts/package_macos_dmg.sh` with PixelHaven's `APPLE_TEAM_ID` + `APPLE_DEVELOPER_ID` and submit for Apple notarization (`xcrun notarytool submit`).
   - Sign `/downloads/manifest.json` with the offline Ed25519 OTA release key (`termbase-update-v1`).
   - Commission external cryptographic review of `core/crates/tb-keys` and publish SBOM before v1.0.0 GA.
