// TermBase Website Interactive Engine — pure-neutral dark/light theme, mobile slide-out drawer,
// global Cmd+K palette, living SSH topology canvas, interactive SSH/SFTP/Tunnel/SafeMode workbench,
// honest multi-OS competitor benchmarks, and live manifest.json download hydration.
(function () {
  "use strict";

  const THEME_KEY = "tb_theme";

  function applyTheme(theme) {
    const next = theme === "light" ? "light" : "dark";
    document.documentElement.dataset.theme = next;
    try { localStorage.setItem(THEME_KEY, next); } catch {}
    const btn = document.getElementById("theme-toggle");
    if (btn) {
      const label = next === "light" ? "Switch to Dark Mode" : "Switch to Light Mode";
      btn.setAttribute("aria-label", label);
      btn.setAttribute("title", label);
      const span = btn.querySelector(".icon-label");
      if (span) span.textContent = next === "light" ? "Dark Mode" : "Light Mode";
    }
    const eyebrow = document.getElementById("wb-surface-eyebrow");
    if (eyebrow) {
      eyebrow.textContent = next === "light"
        ? "Pure-Neutral Light · Zero WebView"
        : "Pure-Neutral Charcoal · Zero WebView";
    }
  }

  try {
    const saved = localStorage.getItem(THEME_KEY);
    if (saved === "light" || saved === "dark") applyTheme(saved);
  } catch {}

  document.addEventListener("DOMContentLoaded", () => {
    applyTheme(document.documentElement.dataset.theme === "light" ? "light" : "dark");
    const themeBtn = document.getElementById("theme-toggle");
    if (themeBtn) {
      themeBtn.addEventListener("click", () => {
        applyTheme(document.documentElement.dataset.theme === "light" ? "dark" : "light");
      });
    }

    initMobileDrawer();
    initCommandPalette();
    initRevealObserver();
    initProtocolCycler();
    initNetworkCanvas();
    initWorkbench();
    initCompetitorComparison();
    initSafeModeSimulator();
    hydrateDownloadsManifest();
  });

  function initMobileDrawer() {
    const topbar = document.querySelector(".topbar");
    const navToggle = document.querySelector(".nav-toggle");
    const nav = document.getElementById("primary-nav");
    const sidebarToggle = document.querySelector(".sidebar-toggle");
    const sidebar = document.getElementById("portal-sidebar");
    if (!topbar || !nav) return;

    const backdrop = document.createElement("div");
    backdrop.className = "nav-backdrop";
    document.body.appendChild(backdrop);

    // Inject clean mobile drawer header once.
    if (!nav.querySelector(".drawer-header")) {
      const hdr = document.createElement("div");
      hdr.className = "drawer-header";
      hdr.innerHTML = '<span>TermBase Menu</span><button class="drawer-close" type="button" aria-label="Close menu">×</button>';
      nav.prepend(hdr);
      hdr.querySelector(".drawer-close").addEventListener("click", closeAll);
    }

    function closeAll() {
      topbar.classList.remove("nav-open");
      if (navToggle) navToggle.setAttribute("aria-expanded", "false");
      if (sidebar) sidebar.classList.remove("open");
      if (sidebarToggle) sidebarToggle.setAttribute("aria-expanded", "false");
      backdrop.classList.remove("open");
      document.body.classList.remove("drawer-lock");
    }

    if (navToggle) {
      navToggle.addEventListener("click", () => {
        const open = topbar.classList.toggle("nav-open");
        navToggle.setAttribute("aria-expanded", String(open));
        backdrop.classList.toggle("open", open);
        document.body.classList.toggle("drawer-lock", open);
      });
    }
    if (sidebarToggle && sidebar) {
      sidebarToggle.addEventListener("click", () => {
        const open = sidebar.classList.toggle("open");
        sidebarToggle.setAttribute("aria-expanded", String(open));
        backdrop.classList.toggle("open", open);
        document.body.classList.toggle("drawer-lock", open);
      });
    }
    backdrop.addEventListener("click", closeAll);
    nav.querySelectorAll("a").forEach((a) => a.addEventListener("click", closeAll));
    window.addEventListener("keydown", (e) => {
      if (e.key === "Escape") closeAll();
    });
    window.addEventListener("resize", () => {
      if (window.innerWidth > 900) closeAll();
    });
  }

  function initCommandPalette() {
    const items = [
      { label: "Download TermBase (macOS / Linux / Windows)", meta: "#downloads", action: () => location.href = "https://termbase.app/#downloads" },
      { label: "Sign In & Account Portal (Google / Email)", meta: "account.termbase.app", action: () => location.href = "https://account.termbase.app/" },
      { label: "Organizations, Teams & Vault Sync", meta: "account.termbase.app#teams", action: () => location.href = "https://account.termbase.app/#teams" },
      { label: "Pricing — Free Local, Pro & Team (USD/MVR)", meta: "pricing.html", action: () => location.href = "https://termbase.app/pricing" },
      { label: "Documentation & Self-Hosting Guide", meta: "docs.termbase.app", action: () => location.href = "https://docs.termbase.app/" },
      { label: "AI Agents & Local MCP Server", meta: "agents.html", action: () => location.href = "https://termbase.app/agents" },
      { label: "Support Open-Source TermBase (Swipe)", meta: "donate.html", action: () => location.href = "https://termbase.app/donate" },
      { label: "Privacy Policy", meta: "privacy.html", action: () => location.href = "https://termbase.app/privacy" },
      { label: "Terms of Service", meta: "terms.html", action: () => location.href = "https://termbase.app/terms" },
      { label: "Toggle Dark / Light Theme", meta: "Appearance", action: () => applyTheme(document.documentElement.dataset.theme === "light" ? "dark" : "light") },
      { label: "GitHub Repository — Pixel-Haven/TermBase", meta: "Apache-2.0", action: () => window.open("https://github.com/Pixel-Haven/TermBase", "_blank", "noopener,noreferrer") },
    ];

    const backdrop = document.createElement("div");
    backdrop.className = "cmdk-backdrop";
    backdrop.innerHTML = '<div class="cmdk-modal" role="dialog" aria-modal="true" aria-label="Quick Jump"><input class="cmdk-input" type="text" placeholder="Jump to page, download, or action…" aria-label="Search commands"><div class="cmdk-list"></div></div>';
    document.body.appendChild(backdrop);

    const input = backdrop.querySelector(".cmdk-input");
    const list = backdrop.querySelector(".cmdk-list");
    let filtered = items.slice();
    let activeIdx = 0;

    function render() {
      list.innerHTML = "";
      filtered.forEach((it, idx) => {
        const btn = document.createElement("button");
        btn.type = "button";
        btn.className = "cmdk-item" + (idx === activeIdx ? " active" : "");
        btn.innerHTML = `<span>${it.label}</span><span class="mono" style="font-size:11px;color:var(--tb-muted);">${it.meta}</span>`;
        btn.addEventListener("click", () => { close(); it.action(); });
        list.appendChild(btn);
      });
      if (!filtered.length) {
        list.innerHTML = '<div style="padding:14px;font-size:13px;color:var(--tb-muted);text-align:center;">No matching commands.</div>';
      }
    }
    function open() {
      backdrop.classList.add("open");
      input.value = "";
      filtered = items.slice();
      activeIdx = 0;
      render();
      setTimeout(() => input.focus(), 10);
    }
    function close() { backdrop.classList.remove("open"); }

    document.querySelectorAll("[data-open-cmdk]").forEach((el) => el.addEventListener("click", open));
    backdrop.addEventListener("click", (e) => { if (e.target === backdrop) close(); });
    input.addEventListener("input", () => {
      const q = input.value.trim().toLowerCase();
      filtered = items.filter((it) => it.label.toLowerCase().includes(q) || it.meta.toLowerCase().includes(q));
      activeIdx = 0;
      render();
    });
    input.addEventListener("keydown", (e) => {
      if (e.key === "ArrowDown") { e.preventDefault(); activeIdx = Math.min(activeIdx + 1, Math.max(filtered.length - 1, 0)); render(); }
      else if (e.key === "ArrowUp") { e.preventDefault(); activeIdx = Math.max(activeIdx - 1, 0); render(); }
      else if (e.key === "Enter" && filtered[activeIdx]) { e.preventDefault(); const fn = filtered[activeIdx].action; close(); fn(); }
      else if (e.key === "Escape") close();
    });
    window.addEventListener("keydown", (e) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        backdrop.classList.contains("open") ? close() : open();
      }
    });
  }

  function initRevealObserver() {
    const els = Array.from(document.querySelectorAll(".reveal"));
    if (!els.length) return;
    const revealVisibleAndAbove = () => {
      const limit = (window.innerHeight || 900) * 1.08;
      els.forEach((el) => {
        if (!el.classList.contains("in-view") && el.getBoundingClientRect().top <= limit) {
          el.classList.add("in-view");
        }
      });
    };
    const io = new IntersectionObserver((entries) => {
      entries.forEach((en) => {
        if (en.isIntersecting || en.boundingClientRect.top <= (window.innerHeight || 900) * 1.08) {
          en.target.classList.add("in-view");
          io.unobserve(en.target);
        }
      });
    }, { threshold: 0.01, rootMargin: "0px 0px 80px 0px" });
    els.forEach((el) => io.observe(el));
    revealVisibleAndAbove();
    window.addEventListener("scroll", revealVisibleAndAbove, { passive: true });
    setTimeout(revealVisibleAndAbove, 450);
    setTimeout(() => els.forEach((el) => el.classList.add("in-view")), 1100);
  }

  function initProtocolCycler() {
    const btn = document.getElementById("hero-proto-cycle");
    const badge = document.getElementById("hero-proto-badge");
    const name = document.getElementById("hero-proto-name");
    if (!btn || !badge || !name) return;
    const protos = [
      { code: ">_", label: "SSH & SFTP" },
      { code: "RDP", label: "Native RDP" },
      { code: "UDP", label: "Mosh" },
      { code: "SSM", label: "AWS SSM" },
      { code: "K8s", label: "kubectl exec" },
      { code: "COM", label: "Serial" },
    ];
    let idx = 0;
    const step = () => {
      idx = (idx + 1) % protos.length;
      badge.textContent = protos[idx].code;
      name.textContent = protos[idx].label;
    };
    btn.addEventListener("click", step);
    setInterval(step, 3400);
  }

  function initNetworkCanvas() {
    const canvas = document.getElementById("network-pulse-canvas");
    if (!canvas) return;
    const ctx = canvas.getContext("2d");
    let w = 0, h = 0, nodes = [], pulses = [];

    function resize() {
      const r = canvas.getBoundingClientRect();
      w = canvas.width = Math.max(r.width * devicePixelRatio, 1);
      h = canvas.height = Math.max(r.height * devicePixelRatio, 1);
      nodes = [];
      const count = Math.min(28, Math.max(14, Math.floor(r.width / 54)));
      for (let i = 0; i < count; i++) {
        nodes.push({
          x: Math.random() * w,
          y: Math.random() * h * 0.72,
          vx: (Math.random() - 0.5) * 0.25 * devicePixelRatio,
          vy: (Math.random() - 0.5) * 0.20 * devicePixelRatio,
        });
      }
    }
    canvas.addEventListener("click", (e) => {
      const rect = canvas.getBoundingClientRect();
      pulses.push({ x: (e.clientX - rect.left) * devicePixelRatio, y: (e.clientY - rect.top) * devicePixelRatio, r: 4, a: 0.75 });
    });
    window.addEventListener("resize", resize);
    resize();

    function frame() {
      ctx.clearRect(0, 0, w, h);
      const isLight = document.documentElement.dataset.theme === "light";
      const lineRGB = isLight ? "0,0,0" : "255,255,255";
      for (const n of nodes) {
        n.x += n.vx; n.y += n.vy;
        if (n.x < 0 || n.x > w) n.vx *= -1;
        if (n.y < 0 || n.y > h * 0.78) n.vy *= -1;
      }
      for (let i = 0; i < nodes.length; i++) {
        for (let j = i + 1; j < nodes.length; j++) {
          const dx = nodes[i].x - nodes[j].x, dy = nodes[i].y - nodes[j].y;
          const dist = Math.hypot(dx, dy);
          if (dist < 170 * devicePixelRatio) {
            ctx.strokeStyle = `rgba(${lineRGB},${(1 - dist / (170 * devicePixelRatio)) * 0.08})`;
            ctx.lineWidth = devicePixelRatio;
            ctx.beginPath(); ctx.moveTo(nodes[i].x, nodes[i].y); ctx.lineTo(nodes[j].x, nodes[j].y); ctx.stroke();
          }
        }
        ctx.fillStyle = i % 5 === 0 ? "rgba(34,197,94,0.42)" : `rgba(${lineRGB},0.16)`;
        ctx.beginPath(); ctx.arc(nodes[i].x, nodes[i].y, (i % 5 === 0 ? 2.6 : 1.7) * devicePixelRatio, 0, Math.PI * 2); ctx.fill();
      }
      pulses = pulses.filter((p) => p.a > 0.02);
      for (const p of pulses) {
        p.r += 3.2 * devicePixelRatio;
        p.a *= 0.96;
        ctx.strokeStyle = `rgba(34,197,94,${p.a})`;
        ctx.lineWidth = 1.6 * devicePixelRatio;
        ctx.beginPath(); ctx.arc(p.x, p.y, p.r, 0, Math.PI * 2); ctx.stroke();
      }
      requestAnimationFrame(frame);
    }
    requestAnimationFrame(frame);
  }

  function initWorkbench() {
    const wrap = document.getElementById("wb-stage-wrap");
    const banner = document.getElementById("wb-env-banner");
    const bannerText = document.getElementById("wb-banner-text");
    const termView = document.getElementById("wb-term-view");
    const sftpView = document.getElementById("wb-sftp-view");
    const tunnelView = document.getElementById("wb-tunnel-view");
    const rdpView = document.getElementById("wb-rdp-view");
    const safeOverlay = document.getElementById("wb-safe-overlay");
    const safeCmd = document.getElementById("wb-safe-overlay-cmd");
    if (!wrap || !banner) return;

    const hosts = {
      production: { name: "prod-api-01", user: "ops", host: "10.20.4.12", port: 22, proto: "SSHv2", env: "PRODUCTION", jump: "bastion.pixelhaven.mv", key: "ed25519 · tb1 E2EE", safe: "GUARDED (Biometric)" },
      staging: { name: "win-app-01", user: "CORP\\admin", host: "10.20.12.24", port: 3389, proto: "RDP (TLS+NLA)", env: "STAGING", jump: "direct · TOFU SHA256", key: "credssp · Keychain", safe: "ALERT" },
      local: { name: "homelab-nas", user: "nashath", host: "192.168.1.40", port: 22, proto: "SSHv2 / SFTP", env: "LOCAL", jump: "direct", key: "ed25519 · Keychain", safe: "OFF" },
    };

    let currentEnv = "production";
    function selectEnv(env) {
      currentEnv = env;
      const h = hosts[env];
      wrap.className = "wb-stage-wrap env-" + env;
      banner.className = "wb-banner mono env-" + env;
      bannerText.textContent = `${h.env}  |  ${h.proto} · ${h.user}@${h.host}:${h.port} · ${h.jump}`;
      document.querySelectorAll("[data-env]").forEach((b) => b.classList.toggle("active", b.dataset.env === env));
      document.querySelectorAll(".wb-host-row").forEach((r) => r.classList.toggle("active", r.dataset.hostEnv === env));
      document.getElementById("insp-host").textContent = `${h.name} (${h.host})`;
      document.getElementById("insp-jump").textContent = h.jump;
      document.getElementById("insp-key").textContent = h.key;
      document.getElementById("insp-safe").textContent = h.safe;
      const termPrompt = document.getElementById("wb-term-prompt");
      if (termPrompt) termPrompt.textContent = `${h.user}@${h.name}:~$ `;
    }

    document.querySelectorAll("[data-env]").forEach((b) => b.addEventListener("click", () => selectEnv(b.dataset.env)));
    document.querySelectorAll(".wb-host-row").forEach((r) => r.addEventListener("click", () => selectEnv(r.dataset.hostEnv)));

    document.querySelectorAll(".wb-tab").forEach((tab) => {
      tab.addEventListener("click", () => {
        const mode = tab.dataset.wbtab;
        document.querySelectorAll(".wb-tab").forEach((t) => t.classList.toggle("active", t === tab));
        termView.style.display = mode === "ssh" ? "block" : "none";
        sftpView.style.display = mode === "sftp" ? "grid" : "none";
        tunnelView.style.display = mode === "tunnels" ? "block" : "none";
        if (rdpView) rdpView.style.display = mode === "rdp" ? "flex" : "none";
        if (mode === "rdp") selectEnv("staging");
      });
    });

    const termLog = document.getElementById("wb-term-log");
    function appendLine(html) {
      const p = document.createElement("div");
      p.className = "wb-term-line";
      p.innerHTML = html;
      termLog.appendChild(p);
    }

    document.querySelectorAll("[data-run-cmd]").forEach((btn) => {
      btn.addEventListener("click", () => {
        const cmd = btn.dataset.runCmd;
        if (cmd.includes("rm -rf") && currentEnv === "production") {
          safeCmd.textContent = cmd;
          safeOverlay.classList.add("open");
          return;
        }
        appendLine(`<span class="ansi-em">${hosts[currentEnv].user}@${hosts[currentEnv].name}:~$</span> ${cmd}`);
        if (cmd.startsWith("systemctl")) {
          appendLine(`<span class="ansi-em">●</span> termbase-worker.service — active (running) since 12d ago · memory 41.2M`);
        } else if (cmd.startsWith("kubectl")) {
          appendLine(`api-gateway-7b9d4c   <span class="ansi-em">1/1   Running</span>   0   14h   10.244.2.18`);
          appendLine(`billing-worker-2c1f  <span class="ansi-em">1/1   Running</span>   0   14h   10.244.2.21`);
        } else {
          appendLine(`<span class="ansi-am">Executed command on ${hosts[currentEnv].name}</span>`);
        }
      });
    });
    const cancel = document.getElementById("wb-safe-cancel");
    const confirm = document.getElementById("wb-safe-confirm");
    if (cancel) cancel.addEventListener("click", () => safeOverlay.classList.remove("open"));
    if (confirm) confirm.addEventListener("click", () => {
      safeOverlay.classList.remove("open");
      appendLine(`<span class="ansi-rd">BLOCKED IN DEMO</span> — Real TermBase requires Touch ID / Windows Hello before sending.`);
    });
    selectEnv("production");
  }

  function initCompetitorComparison() {
    const titleEl = document.getElementById("cmp-title");
    if (!titleEl) return;
    const data = {
      termius: {
        name: "Termius",
        sub: "Native Rust core vs. Electron wrapper — full SSH, SFTP, Tunnels & E2EE Sync without $10+/mo lock-in.",
        launch: { tb: 140, other: 1950, tbLbl: "~140 ms", otherLbl: "~1,950 ms", diff: "~14× faster" },
        mem: { tb: 38, other: 390, tbLbl: "~38 MB", otherLbl: "~390 MB", diff: "~10× lighter" },
        size: {
          macos: { tb: 14, other: 162, tbLbl: "~14 MB", otherLbl: "162 MB", diff: "~11× smaller" },
          linux: { tb: 12, other: 145, tbLbl: "~12 MB", otherLbl: "145 MB", diff: "~12× smaller" },
          windows: { tb: 18, other: 178, tbLbl: "~18 MB", otherLbl: "178 MB", diff: "~10× smaller" },
        },
        licOther: "Proprietary ($10–$20/mo Pro/Team)",
        syncOther: "Paid subscription required",
      },
      tabby: {
        name: "Tabby",
        sub: "Same SSH/Serial/SFTP workflow — native OS rendering instead of Chromium + xterm.js.",
        launch: { tb: 140, other: 2300, tbLbl: "~140 ms", otherLbl: "~2,300 ms", diff: "~16× faster" },
        mem: { tb: 38, other: 440, tbLbl: "~38 MB", otherLbl: "~440 MB", diff: "~11× lighter" },
        size: {
          macos: { tb: 14, other: 128, tbLbl: "~14 MB", otherLbl: "128 MB", diff: "~9× smaller" },
          linux: { tb: 12, other: 112, tbLbl: "~12 MB", otherLbl: "112 MB", diff: "~9× smaller" },
          windows: { tb: 18, other: 136, tbLbl: "~18 MB", otherLbl: "136 MB", diff: "~7.5× smaller" },
        },
        licOther: "MIT (Electron / WebView terminal)",
        syncOther: "Third-party plugin / community server",
      },
      royaltsx: {
        name: "Royal TSX",
        sub: "True cross-platform native parity (macOS + Linux + Windows) with built-in E2EE team sync.",
        launch: { tb: 140, other: 980, tbLbl: "~140 ms", otherLbl: "~980 ms", diff: "~7× faster" },
        mem: { tb: 38, other: 210, tbLbl: "~38 MB", otherLbl: "~210 MB", diff: "~5.5× lighter" },
        size: {
          macos: { tb: 14, other: 94, tbLbl: "~14 MB", otherLbl: "94 MB", diff: "~6.7× smaller" },
          linux: { tb: 12, other: 0, tbLbl: "~12 MB", otherLbl: "No Linux app", diff: "Linux native" },
          windows: { tb: 18, other: 118, tbLbl: "~18 MB", otherLbl: "118 MB", diff: "~6.5× smaller" },
        },
        licOther: "Commercial license per platform",
        syncOther: "Manual shared document files",
      },
      securecrt: {
        name: "SecureCRT",
        sub: "Modern spatial UX, Touch ID Safe Mode, AI Composer, and open-source transparency.",
        launch: { tb: 140, other: 1150, tbLbl: "~140 ms", otherLbl: "~1,150 ms", diff: "~8× faster" },
        mem: { tb: 38, other: 165, tbLbl: "~38 MB", otherLbl: "~165 MB", diff: "~4.3× lighter" },
        size: {
          macos: { tb: 14, other: 86, tbLbl: "~14 MB", otherLbl: "86 MB", diff: "~6× smaller" },
          linux: { tb: 12, other: 78, tbLbl: "~12 MB", otherLbl: "78 MB", diff: "~6.5× smaller" },
          windows: { tb: 18, other: 92, tbLbl: "~18 MB", otherLbl: "92 MB", diff: "~5× smaller" },
        },
        licOther: "Commercial ($119+ per seat)",
        syncOther: "Manual config export / enterprise server",
      },
    };

    let activePeer = "termius";
    let activeOS = "macos";
    function render(resetBars) {
      const p = data[activePeer];
      const sz = p.size[activeOS];
      titleEl.textContent = `TermBase vs. ${p.name}`;
      document.getElementById("cmp-subtitle").textContent = p.sub;
      document.getElementById("cmp-m1-diff").textContent = p.launch.diff;
      document.getElementById("cmp-m2-diff").textContent = p.mem.diff;
      document.getElementById("cmp-m3-diff").textContent = sz.diff;
      document.getElementById("cmp-m1-other-who").textContent = p.name;
      document.getElementById("cmp-m2-other-who").textContent = p.name;
      document.getElementById("cmp-m3-other-who").textContent = p.name;
      document.getElementById("cmp-m1-tb-val").textContent = p.launch.tbLbl;
      document.getElementById("cmp-m1-other-val").textContent = p.launch.otherLbl;
      document.getElementById("cmp-m2-tb-val").textContent = p.mem.tbLbl;
      document.getElementById("cmp-m2-other-val").textContent = p.mem.otherLbl;
      document.getElementById("cmp-m3-tb-val").textContent = sz.tbLbl;
      document.getElementById("cmp-m3-other-val").textContent = sz.otherLbl;
      document.getElementById("cmp-why-other-1").textContent = p.name;
      document.getElementById("cmp-why-other-2").textContent = p.name;
      document.getElementById("cmp-why-license-other").textContent = p.licOther;
      document.getElementById("cmp-why-sync-other").textContent = p.syncOther;

      const setW = (id, pct) => {
        const el = document.getElementById(id);
        if (!el) return;
        if (resetBars) { el.style.width = "0%"; requestAnimationFrame(() => requestAnimationFrame(() => { el.style.width = pct + "%"; })); }
        else el.style.width = pct + "%";
      };
      setW("cmp-m1-tb-bar", Math.max(5, Math.round((p.launch.tb / p.launch.other) * 92)));
      setW("cmp-m1-other-bar", 92);
      setW("cmp-m2-tb-bar", Math.max(6, Math.round((p.mem.tb / p.mem.other) * 92)));
      setW("cmp-m2-other-bar", 92);
      setW("cmp-m3-tb-bar", sz.other ? Math.max(6, Math.round((sz.tb / sz.other) * 92)) : 8);
      setW("cmp-m3-other-bar", sz.other ? 92 : 0);
    }

    document.querySelectorAll("[data-cmp]").forEach((b) => {
      b.addEventListener("click", () => {
        activePeer = b.dataset.cmp;
        document.querySelectorAll("[data-cmp]").forEach((x) => x.classList.toggle("active", x === b));
        render(true);
      });
    });
    document.querySelectorAll("[data-cmp-os]").forEach((b) => {
      b.addEventListener("click", () => {
        activeOS = b.dataset.cmpOs;
        document.querySelectorAll("[data-cmp-os]").forEach((x) => x.classList.toggle("active", x === b));
        render(true);
      });
    });
    const replay = document.getElementById("replay-speed-race");
    if (replay) replay.addEventListener("click", () => render(true));
    render(true);
  }

  function initSafeModeSimulator() {
    const resEl = document.getElementById("safe-sim-result");
    const titleEl = document.getElementById("safe-sim-title");
    const descEl = document.getElementById("safe-sim-desc");
    if (!resEl || !titleEl || !descEl) return;
    const states = {
      guarded: { cls: "safe-sim-result", t: "BLOCKED · Destructive command on PRODUCTION host", d: "TermBase intercepts <code>rm -rf /var/lib/postgresql/data</code> before sending bytes over SSH and requires explicit Touch ID / Windows Hello approval." },
      alert: { cls: "safe-sim-result warn", t: "WARNING · Review required before transmission", d: "Highlights the matching rule (<code>rm -rf</code>) and shows a confirmation prompt with host environment banner." },
      off: { cls: "safe-sim-result off", t: "SENT IMMEDIATELY · Safe Mode disabled", d: "Transmits directly to the remote PTY. Recommended only for disposable local VMs and sandboxes." },
    };
    document.querySelectorAll("[data-sim-safe]").forEach((b) => {
      b.addEventListener("click", () => {
        const s = states[b.dataset.simSafe];
        document.querySelectorAll("[data-sim-safe]").forEach((x) => x.classList.toggle("active", x === b));
        resEl.className = s.cls;
        titleEl.textContent = s.t;
        descEl.innerHTML = s.d;
      });
    });
  }

  async function hydrateDownloadsManifest() {
    const versionEls = document.querySelectorAll("[data-live-version]");
    try {
      const res = await fetch("/downloads/manifest.json", { cache: "no-store" });
      if (!res.ok) return;
      const m = await res.json();
      if (!m || !m.version) return;
      versionEls.forEach((el) => { el.textContent = `v${m.version}`; });
      const artifacts = Array.isArray(m.artifacts) ? m.artifacts : [];
      artifacts.forEach((a) => {
        if (a.kind && a.kind !== "desktop") return;
        const ext = String(a.filename || "").split(".").pop().toLowerCase();
        const sel = `[data-dl-platform="${a.platform}"][data-dl-arch="${a.arch}"][data-dl-ext="${ext}"]`;
        const link = document.querySelector(sel);
        if (link && a.url) {
          link.href = a.url.startsWith("/") || a.url.startsWith("http") ? a.url : `/${a.url}`;
          if (a.size_human) link.setAttribute("data-size", a.size_human);
        }
      });
      const heroBtn = document.getElementById("hero-dl-btn");
      if (heroBtn) {
        const ua = (navigator.userAgent || "").toLowerCase();
        let targetArt = null;
        if (ua.includes("win")) {
          targetArt = artifacts.find((a) => a.kind === "desktop" && a.platform === "windows" && String(a.filename).toLowerCase().endsWith(".exe"))
            || artifacts.find((a) => a.kind === "desktop" && a.platform === "windows" && String(a.filename).toLowerCase().endsWith(".zip"));
        } else if (ua.includes("linux") && !ua.includes("android")) {
          const isArm = ua.includes("aarch64") || ua.includes("arm64");
          const arch = isArm ? "arm64" : "amd64";
          targetArt = artifacts.find((a) => a.kind === "desktop" && a.platform === "linux" && a.arch === arch && String(a.filename).toLowerCase().endsWith(".deb"))
            || artifacts.find((a) => a.kind === "desktop" && a.platform === "linux" && a.arch === arch && String(a.filename).toLowerCase().endsWith(".appimage"));
        } else {
          targetArt = artifacts.find((a) => a.kind === "desktop" && a.platform === "macos" && a.arch === "arm64" && String(a.filename).toLowerCase().endsWith(".dmg"));
        }
        if (targetArt && targetArt.url) {
          heroBtn.href = targetArt.url.startsWith("/") || targetArt.url.startsWith("http") ? targetArt.url : `/${targetArt.url}`;
        }
      }
    } catch {}
  }
})();
