# TermBase Code Signing Policy

Free code signing provided by [SignPath.io](https://signpath.io/), certificate by [SignPath Foundation](https://signpath.org/).

---

## Scope of Signed Releases

Every official release built from tagged commits and `main` on GitHub-hosted runners in `Pixel-Haven/TermBase` covers:

| Platform | Signed Artifacts | Signing Authority |
| :--- | :--- | :--- |
| **Windows (x64)** | `TermBase-<version>-windows-x86_64-setup.exe`, `TermBase.exe`, `tb_ffi.dll`, `cli/termbase.exe` | **SignPath Foundation** (EV Authenticode via GitHub Actions provenance) |
| **macOS (Apple Silicon)** | `TermBase.app`, `TermBase-<version>-macos-arm64.dmg`, `TermBase-<version>-macos-arm64.zip`, `termbase` CLI | **Apple Developer ID Application** (`PIXEL HAVEN PVT LTD`, Team `7F88H7T599`) + Apple Notarization |
| **Linux (amd64 & arm64)** | `.rpm` (embedded `rpmsign`), `.deb.asc`, `.rpm.asc`, `.AppImage.asc`, `.tar.gz.asc`, `SHA256SUMS.txt.asc`, `manifest.json.asc` | **Pixel Haven Pvt Ltd Release Signing Key** (RSA-4096 OpenPGP) |
| **OTA Update Manifests** | `GET /v2/updates/latest` responses | **Ed25519 (`termbase-update-v1`)** verified against `/v2/entitlement-keys` JWKS |

---

## Linux OpenPGP Release Key

- **UID:** `Pixel Haven Pvt Ltd (Release Signing Key) <releases@pixelhaven.mv>`
- **Fingerprint:** `1EC1 B293 C9F2 216F 8F2B A7B9 C750 5A6C 1D3F 7ED1`
- **Public Key URL:** `https://termbase.app/gpg.asc`

Verify any Linux release or `SHA256SUMS.txt`:

```bash
curl -fsSL https://termbase.app/gpg.asc | gpg --import
gpg --verify SHA256SUMS.txt.asc SHA256SUMS.txt
sha256sum -c SHA256SUMS.txt --ignore-missing
```

---

## Team Roles & Security Controls

All team members enforce hardware or TOTP multi-factor authentication (MFA) on GitHub and SignPath:

- **Committers & Reviewers:** `@agent306` (Pixel Haven Pvt Ltd engineering maintainers) — author code, review pull requests, and maintain reproducible CI build pipelines.
- **Signing Approvers:** `@agent306` (Pixel Haven Pvt Ltd release maintainers) — verify build provenance and approve release-signing requests in SignPath.
- **Build Provenance:** Official release artifacts are built exclusively on GitHub-hosted runners (`windows-2025`, `ubuntu-24.04`, `ubuntu-24.04-arm`, `macos-15`) or verified Developer ID release pipelines from public commits in `Pixel-Haven/TermBase`.

---

## Privacy Policy

This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it.

- **Local-First Offline Mode:** Every protocol (`SSH`, `SFTP`, `RDP`, `Mosh`, `Telnet`, `Serial`, `Local PTY`), importer, CLI, and local MCP server operates 100% locally without signing in or contacting external servers.
- **Optional Cloud Sync & OTA Updates:** Only when explicitly signed in or when automatic update checks are enabled does TermBase communicate with `https://api.termbase.app` (or the user's configured self-hosted `termbase-cloud` HTTPS server). Self-hosted deployments (`PROFILE=selfhosted`) run completely air-gapped with zero outbound calls to `*.termbase.app`.
- **Full Privacy Policy:** [https://termbase.app/privacy](https://termbase.app/privacy)
