# Changelog

All notable changes to **TermBase** are documented in this file.
Format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and [Conventional Commits](https://www.conventionalcommits.org/en/v1.0.0/).

## [v0.1.0](https://github.com/Pixel-Haven/TermBase/releases/tag/v0.1.0) — 2026-12-21

### Added

- **rdp,brand,web,ci:** add pure-Rust RDP end-to-end, official Pixel Haven branding, mobile/QA fixes, and CI fixes ([`a26e0a7`](https://github.com/Pixel-Haven/TermBase/commit/a26e0a743e1638535947522506fee134e68b2159))
- **native,release:** upgrade macOS/Linux/Windows workbenches to ABI v2 and add multi-OS release automation ([`82f8113`](https://github.com/Pixel-Haven/TermBase/commit/82f81133fb5210d10d73da8f2519870a2f37d65c))
- **core:** implement real russh SSH/SFTP/ProxyJump, async tunnels, mosh, serial, AI, cloud API, PKCE, CLI storage & FFI ABI v2 ([`a41b755`](https://github.com/Pixel-Haven/TermBase/commit/a41b755af5cc50521db88a459aab552a5083ab74))
- **web:** rebuild termbase.app to QryBase quality with full portal, Google Sign-In UI, legal pages, and transparent logos ([`ba11f06`](https://github.com/Pixel-Haven/TermBase/commit/ba11f062dd7ec5e331de5737a6aace96e25c0aa4))
- **web:** complete M6 termbase.app Cloudflare Pages site, benchmarks harness, and prod readiness runbook ([`e990afa`](https://github.com/Pixel-Haven/TermBase/commit/e990afadc607bd83435951e05ce0e21dcbe6c2c1))
- **platforms:** complete M4 Linux GTK4 + Windows WinUI3 AOT shells and M5 E2E rotation/MCP tests ([`4752800`](https://github.com/Pixel-Haven/TermBase/commit/475280027d4371a4370462f1993ebe7360838a4a))
- **apple:** implement M3 native macOS Swift 6 app, TermBaseMobile, Rust C FFI bridge, and DMG signer ([`1f1782f`](https://github.com/Pixel-Haven/TermBase/commit/1f1782fa8fd9eb8b1ee714e300a70f28c4de6ea7))
- **core:** implement M2 termbase-core Rust engines, Suite tb1 E2EE, MCP, CLI, and C FFI ([`71f0c23`](https://github.com/Pixel-Haven/TermBase/commit/71f0c23b63abb14f4d9de9000d32b5a17c77d687))
- **cloud:** implement M1 termbase-cloud Go + PostgreSQL 18 backend and deploy templates ([`f3d4da3`](https://github.com/Pixel-Haven/TermBase/commit/f3d4da33e8e08807d52fffe30f40f5ad719fd102))
- **m0:** scaffold OpenAPI v2 contract, Rust workspace, Go cloud module, CI, and brand icons ([`f3a9e24`](https://github.com/Pixel-Haven/TermBase/commit/f3a9e2463a8b0e63f809e7dda83edd451d1886eb))

### Fixed

- **ci:** allow TIOCSCTTY conversion on Linux and build WinUI 3 via MSBuild ([`528d31d`](https://github.com/Pixel-Haven/TermBase/commit/528d31d15568cc8851c16c4ae2c9cc8b14cc61bd))
- **ci:** mark crates publish=false, add @MainActor, fix gtk4 clippy, add WinUI App.xaml ([`c2acdb0`](https://github.com/Pixel-Haven/TermBase/commit/c2acdb0b9ae9205e566470377daf6c5d78af5152))
- **cloud:** close OAuth login_hint bypass, add Google Sign-In, nested teams, invitations, real Swipe & OTA ([`4ffb043`](https://github.com/Pixel-Haven/TermBase/commit/4ffb043f5ad9bc7b3866a4db2ebbc5f2f073cb0e))
- **deploy:** auto-detect target arch and add wget healthcheck in cloud/Dockerfile; pretty URL rewrites in _worker.js ([`2dd68bc`](https://github.com/Pixel-Haven/TermBase/commit/2dd68bcc6bbff4353c5084808ba64f960a887737))

### Documentation & Web

- **init:** initialize TermBase workspace, AGENTS.md, and specification suite ([`8660489`](https://github.com/Pixel-Haven/TermBase/commit/8660489ea1abc3ab5d9e2e7a964ec8bf24e9c9d5))

### Maintenance & CI

- **ci:** build golangci-lint with Go 1.26 via goinstall and stamp v1.0.0 healthz version ([`2f2c592`](https://github.com/Pixel-Haven/TermBase/commit/2f2c592c1ba6593708b332dd127a945399565f2d))
