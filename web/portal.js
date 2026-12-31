// TermBase Account, Organization, Nested Team & Vault Portal — Operate Mode
(function () {
  "use strict";

  const DEFAULT_API = "https://api.termbase.app";
  const STORAGE_ORIGIN = "tb_api_origin";
  const STORAGE_SESSION = "tb_portal_session";
  const STORAGE_PROFILE_CACHE = "tb_portal_profile_cache";
  const STORAGE_PROVIDERS_CACHE = "tb_providers_cache";
  const STORAGE_ACTIVE_PANE = "tb_portal_active_pane";
  const STORAGE_ACTIVE_WS = "tb_portal_active_ws";
  const STORAGE_THEME = "tb_theme";
  const STORAGE_PKCE = "tb_pkce_tx";
  const AUTH_HINT_COOKIE = "tb_authed";

  const PANE_TITLES = {
    overview: "Overview",
    members: "Members",
    teams: "Teams",
    devices: "Devices",
    sync: "Sync Vaults",
    audit: "Audit Logs",
    security: "Security",
    billing: "Billing",
    selfhost: "Self-Host",
    superadmin: "Superadmin",
  };

  const CAPABILITY_META = {
    ai_free_relay_enabled: { title: "Cloudflare AI Relay", desc: "Daily free AI shell synthesis quota" },
    billing_enabled: { title: "Swipe Billing", desc: "USD & MVR Pro/Team subscriptions" },
    donations_enabled: { title: "Open-Source Donations", desc: "Account-free Swipe supporter gifts" },
    google_oauth_enabled: { title: "Google Sign-In", desc: "One-click Google OIDC authentication" },
    oidc_sso_enabled: { title: "Enterprise OIDC SSO", desc: "Custom identity provider federation" },
    ota_updates_enabled: { title: "Signed OTA Updates", desc: "Ed25519-verified desktop updates" },
  };

  const state = {
    origin: loadOrigin(),
    session: loadSession(),
    me: null,
    devices: [],
    scopes: [],
    invitations: [],
    orgs: [],
    linkedServers: [],
    linkedServerHealth: {},
    orgDetailsById: {},
    activeWorkspace: loadSavedWorkspace(), // { kind: "personal" } | { kind: "org", id } | { kind: "team", orgId, id }
    activePane: "overview",
    activeMemberTab: "active",
    currency: "USD",
    plans: [],
    subscription: null,
    checkoutReady: false,
    userInvoices: [],
    isSuperadmin: false,
    activeSuperadminTab: "adjustments",
    adminAdjustments: [],
    adminInvoices: [],
    adminAccounts: [],
    adminOrgs: [],
    adminAccess: null,
  };

  function el(id) { return document.getElementById(id); }
  function esc(s) {
    return String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
  }
  function slugify(str) {
    return String(str || "")
      .toLowerCase()
      .trim()
      .replace(/[^a-z0-9]+/g, "-")
      .replace(/^-+|-+$/g, "")
      .slice(0, 48);
  }
  function computeInitials(label, fallback = "T") {
    const src = String(label || fallback).trim();
    const parts = src.split(/[\s@._-]+/).filter(Boolean);
    if (parts.length >= 2) return (parts[0][0] + parts[1][0]).toUpperCase();
    return src.slice(0, 2).toUpperCase() || fallback;
  }
  function formatCents(cents, currency) {
    const val = Number(cents || 0) / 100;
    const formatted = val.toLocaleString("en-US", { minimumFractionDigits: 2, maximumFractionDigits: 2 });
    return currency === "MVR" ? `MVR ${formatted}` : `$${formatted} USD`;
  }
  function parseListInput(raw) {
    return String(raw || "")
      .split(/[\s,;]+/)
      .map((s) => s.trim())
      .filter(Boolean);
  }
  function formatPlanNameTB(code) {
    switch (code) {
      case "team_annual": return "TermBase Team (Annual)";
      case "team_monthly": return "TermBase Team (Monthly)";
      case "pro_annual": return "TermBase Pro (Annual)";
      case "pro_monthly": return "TermBase Pro (Monthly)";
      case "free": return "Free Local / Personal";
      default: return code || "Plan";
    }
  }

  function setAuthHintCookie(signedIn) {
    try {
      const host = (location.hostname || "").toLowerCase();
      const secure = location.protocol === "https:" ? "; Secure" : "";
      const isTBHost = host === "termbase.app" || host.endsWith(".termbase.app");
      const domainAttr = isTBHost ? "; Domain=.termbase.app" : "";
      if (signedIn) {
        document.cookie = `${AUTH_HINT_COOKIE}=1${domainAttr}; Path=/; Max-Age=2592000${secure}; SameSite=Lax`;
      } else {
        document.cookie = `${AUTH_HINT_COOKIE}=${domainAttr}; Path=/; Max-Age=0${secure}; SameSite=Lax`;
        if (domainAttr) document.cookie = `${AUTH_HINT_COOKIE}=; Path=/; Max-Age=0${secure}; SameSite=Lax`;
      }
      document.documentElement.classList.toggle("is-signed-in", Boolean(signedIn));
    } catch {}
  }

  function loadOrigin() {
    try {
      const saved = localStorage.getItem(STORAGE_ORIGIN);
      if (saved && /^https?:\/\//i.test(saved)) return saved.replace(/\/+$/, "");
    } catch {}
    return DEFAULT_API;
  }
  function saveOrigin(val) {
    state.origin = val.replace(/\/+$/, "");
    try { localStorage.setItem(STORAGE_ORIGIN, state.origin); } catch {}
  }
  function loadSession() {
    try {
      const raw = localStorage.getItem(STORAGE_SESSION) || sessionStorage.getItem(STORAGE_SESSION);
      return raw ? JSON.parse(raw) : null;
    } catch { return null; }
  }
  function saveSession(tok) {
    state.session = tok;
    try {
      if (tok) {
        localStorage.setItem(STORAGE_SESSION, JSON.stringify(tok));
        sessionStorage.removeItem(STORAGE_SESSION);
        setAuthHintCookie(true);
      } else {
        localStorage.removeItem(STORAGE_SESSION);
        sessionStorage.removeItem(STORAGE_SESSION);
        localStorage.removeItem(STORAGE_PROFILE_CACHE);
        setAuthHintCookie(false);
      }
    } catch {}
  }
  function loadCachedProfile() {
    try {
      const raw = localStorage.getItem(STORAGE_PROFILE_CACHE);
      if (!raw) return null;
      const p = JSON.parse(raw);
      return p && p.origin === state.origin && p.email ? p : null;
    } catch { return null; }
  }
  function saveCachedProfile(me) {
    if (!me || !me.email) return;
    try {
      localStorage.setItem(STORAGE_PROFILE_CACHE, JSON.stringify({
        origin: state.origin,
        email: me.email,
        display_name: me.display_name || "",
        account_id: me.account_id || "",
        profile: me.capabilities?.profile || "",
        is_superadmin: Boolean(me.is_superadmin),
      }));
    } catch {}
  }
  function loadSavedWorkspace() {
    try {
      const raw = localStorage.getItem(STORAGE_ACTIVE_WS);
      if (!raw) return { kind: "personal" };
      const parsed = JSON.parse(raw);
      if (parsed && parsed.kind === "org" && parsed.id) return { kind: "org", id: String(parsed.id) };
      if (parsed && parsed.kind === "team" && parsed.orgId && parsed.id) {
        return { kind: "team", orgId: String(parsed.orgId), id: String(parsed.id) };
      }
    } catch {}
    return { kind: "personal" };
  }
  function saveWorkspace(ws) {
    state.activeWorkspace = ws;
    try { localStorage.setItem(STORAGE_ACTIVE_WS, JSON.stringify(ws)); } catch {}
  }

  function setSyncing(syncing) {
    document.documentElement.classList.toggle("portal-syncing", Boolean(syncing));
  }

  function banner(msg, kind) {
    const b = el("portal-banner");
    if (!b) return;
    b.textContent = msg;
    b.className = "alert-banner " + (kind === "error" ? "alert-error" : "alert-ok");
    b.style.display = "block";
  }
  function clearBanner() {
    const b = el("portal-banner");
    if (b) { b.style.display = "none"; b.textContent = ""; }
  }

  // Native <dialog> Modals
  function openModal(id) {
    const dlg = el(id);
    if (!dlg || typeof dlg.showModal !== "function") return;
    closeWorkspacePopover();
    dlg.showModal();
    const first = dlg.querySelector("input:not([type=hidden]), select");
    if (first) setTimeout(() => first.focus(), 20);
  }
  function closeModal(id) {
    const dlg = el(id);
    if (dlg && dlg.open) dlg.close();
  }

  // Mobile Drawer
  function setDrawerOpen(open) {
    el("portal-sidebar")?.classList.toggle("drawer-open", Boolean(open));
    el("nav-backdrop")?.classList.toggle("open", Boolean(open));
    el("sidebar-toggle")?.setAttribute("aria-expanded", String(Boolean(open)));
  }

  // ================= Workspace / Org / Nested Team Switcher =================
  function activeOrgId() {
    if (state.activeWorkspace.kind === "org") return state.activeWorkspace.id;
    if (state.activeWorkspace.kind === "team") return state.activeWorkspace.orgId;
    return null;
  }

  function resolveWorkspaceMeta() {
    if (state.activeWorkspace.kind === "org") {
      const org = state.orgs.find((o) => o.id === state.activeWorkspace.id);
      if (org) {
        return {
          kind: "org",
          id: org.id,
          orgId: org.id,
          name: org.name,
          slug: org.slug,
          role: org.caller_role || "member",
          sub: `Organization · ${org.caller_role || "member"}`,
          avatar: computeInitials(org.name, "O"),
          org,
        };
      }
    } else if (state.activeWorkspace.kind === "team") {
      const org = state.orgs.find((o) => o.id === state.activeWorkspace.orgId);
      const det = state.orgDetailsById[state.activeWorkspace.orgId];
      const team = det && (det.teams || []).find((t) => t.id === state.activeWorkspace.id);
      if (org && team) {
        return {
          kind: "team",
          id: team.id,
          orgId: org.id,
          name: team.name,
          slug: team.slug,
          role: org.caller_role || "member",
          sub: `${org.name} · Team`,
          avatar: computeInitials(team.name, "T"),
          org,
          team,
        };
      }
    }
    const label = state.me?.display_name || state.me?.email || "Personal";
    const prof = state.me?.capabilities?.profile || "saas";
    return {
      kind: "personal",
      id: "personal",
      orgId: null,
      name: "Personal",
      slug: "personal",
      role: "owner",
      sub: prof === "selfhosted" ? "Self-Hosted account" : "Personal account",
      avatar: computeInitials(label, "P"),
    };
  }

  function validateWorkspaceSelection() {
    if (state.activeWorkspace.kind === "org" && !state.orgs.some((o) => o.id === state.activeWorkspace.id)) {
      saveWorkspace({ kind: "personal" });
    } else if (state.activeWorkspace.kind === "team") {
      const org = state.orgs.find((o) => o.id === state.activeWorkspace.orgId);
      const det = state.orgDetailsById[state.activeWorkspace.orgId];
      const hasTeam = det && (det.teams || []).some((t) => t.id === state.activeWorkspace.id);
      if (!org) saveWorkspace({ kind: "personal" });
      else if (det && !hasTeam) saveWorkspace({ kind: "org", id: org.id });
    }
  }

  function updateWorkspaceChrome() {
    const meta = resolveWorkspaceMeta();
    if (el("ws-switcher-name")) el("ws-switcher-name").textContent = meta.name;
    if (el("ws-switcher-role")) el("ws-switcher-role").textContent = meta.sub;
    if (el("ws-switcher-avatar")) el("ws-switcher-avatar").textContent = meta.avatar;
    if (el("topbar-ws-label")) el("topbar-ws-label").textContent = meta.name;

    const isPersonal = meta.kind === "personal";
    const isOrgOrTeam = meta.kind === "org" || meta.kind === "team";

    if (el("nav-scope-heading")) {
      el("nav-scope-heading").textContent = isPersonal ? "Personal" : (meta.kind === "org" ? "Organization" : "Team");
    }
    if (el("nav-teams-label")) {
      el("nav-teams-label").textContent = isPersonal ? "Organizations" : "Teams";
    }

    document.querySelectorAll(".portal-nav-btn[data-scope-only]").forEach((btn) => {
      const only = btn.dataset.scopeOnly;
      const show = (only === "personal" && isPersonal) || (only === "org-team" && isOrgOrTeam);
      btn.classList.toggle("is-hidden", !show);
    });

    const teamCountEl = el("nav-team-count");
    if (teamCountEl) {
      if (isPersonal) {
        teamCountEl.textContent = String(state.orgs.length);
      } else {
        const det = state.orgDetailsById[meta.orgId];
        teamCountEl.textContent = String(det ? (det.teams || []).length : 0);
      }
    }

    const curBtn = document.querySelector(`.portal-nav-btn[data-pane="${state.activePane}"]`);
    if (curBtn && curBtn.classList.contains("is-hidden")) {
      activatePane(isPersonal ? "overview" : "members", false);
    }

    renderOverviewWorkspaceContext();
  }

  function renderWorkspacePopover() {
    const pop = el("ws-popover");
    if (!pop) return;
    pop.innerHTML = "";
    const meta = resolveWorkspaceMeta();

    function addGroup(text) {
      const g = document.createElement("div");
      g.className = "ws-pop-group";
      g.textContent = text;
      pop.appendChild(g);
    }
    function addDivider() {
      const d = document.createElement("div");
      d.className = "ws-pop-divider";
      pop.appendChild(d);
    }
    function addItem({ label, rightText, active, nested, isCreate, onClick }) {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "ws-pop-item" + (active ? " active" : "") + (nested ? " nested" : "") + (isCreate ? " ws-pop-create" : "");
      btn.setAttribute("role", "menuitem");
      const left = document.createElement("span");
      left.style.cssText = "overflow:hidden;text-overflow:ellipsis;white-space:nowrap;";
      left.textContent = label;
      btn.appendChild(left);
      if (rightText) {
        const r = document.createElement("span");
        r.className = "mono";
        r.style.cssText = "font-size:12px;color:var(--p-muted);flex-shrink:0;";
        r.textContent = rightText;
        btn.appendChild(r);
      } else if (active) {
        const chk = document.createElement("span");
        chk.textContent = "✓";
        chk.style.cssText = "font-weight:800;flex-shrink:0;";
        btn.appendChild(chk);
      }
      btn.addEventListener("click", () => {
        closeWorkspacePopover();
        onClick();
      });
      pop.appendChild(btn);
    }

    addGroup("Personal");
    addItem({
      label: "Personal account",
      active: meta.kind === "personal",
      onClick: () => selectWorkspace({ kind: "personal" }),
    });

    if (state.orgs.length > 0) {
      addDivider();
      addGroup("Organizations & Nested Teams");
      for (const org of state.orgs) {
        const isActiveOrg = meta.kind === "org" && meta.id === org.id;
        addItem({
          label: org.name,
          rightText: isActiveOrg ? "✓" : org.caller_role,
          active: isActiveOrg,
          onClick: () => selectWorkspace({ kind: "org", id: org.id }),
        });
        const det = state.orgDetailsById[org.id];
        const teams = (det && det.teams) || [];
        for (const tm of teams) {
          const isActiveTm = meta.kind === "team" && meta.id === tm.id;
          addItem({
            label: `↳ ${tm.name}`,
            rightText: isActiveTm ? "✓" : "team",
            active: isActiveTm,
            nested: true,
            onClick: () => selectWorkspace({ kind: "team", orgId: org.id, id: tm.id }),
          });
        }
      }
    }

    addDivider();
    addItem({
      label: "+ Create organization",
      isCreate: true,
      onClick: () => openModal("modal-create-org"),
    });
    if (activeOrgId()) {
      addItem({
        label: "+ Create nested team",
        isCreate: true,
        onClick: () => openCreateTeamModal(),
      });
    }
  }

  function openWorkspacePopover(anchorEl) {
    const pop = el("ws-popover");
    if (!pop || !state.session?.access_token) return;
    renderWorkspacePopover();
    const rect = anchorEl.getBoundingClientRect();
    pop.style.top = `${Math.min(window.innerHeight - 120, rect.bottom + 6)}px`;
    pop.style.left = `${Math.max(12, Math.min(window.innerWidth - 280, rect.left))}px`;
    pop.classList.add("open");
    el("ws-switcher-btn")?.setAttribute("aria-expanded", "true");
    el("topbar-ws-btn")?.setAttribute("aria-expanded", "true");
  }

  function closeWorkspacePopover() {
    el("ws-popover")?.classList.remove("open");
    el("ws-switcher-btn")?.setAttribute("aria-expanded", "false");
    el("topbar-ws-btn")?.setAttribute("aria-expanded", "false");
  }

  async function selectWorkspace(ws, targetPane) {
    saveWorkspace(ws);
    const oId = activeOrgId();
    if (oId && !state.orgDetailsById[oId]) {
      await fetchOrgDetail(oId);
    }
    updateWorkspaceChrome();
    renderMembersPane();
    renderTeamsPane();
    renderSyncScopes();
    if (targetPane) {
      activatePane(targetPane);
    } else if (ws.kind !== "personal" && state.activePane === "devices") {
      activatePane("members");
    } else if (state.activePane === "audit") {
      loadAudit(false);
    }
  }

  function activatePane(name, persist = true) {
    const target = el(`pane-${name}`) ? name : "overview";
    state.activePane = target;
    document.querySelectorAll(".portal-nav-btn").forEach((b) => b.classList.toggle("active", b.dataset.pane === target));
    document.querySelectorAll(".portal-pane").forEach((p) => p.classList.toggle("active", p.id === `pane-${target}`));
    const crumb = el("portal-breadcrumb-label");
    if (crumb) {
      crumb.textContent = (target === "teams" && state.activeWorkspace.kind === "personal")
        ? "Organizations"
        : (PANE_TITLES[target] || "Overview");
    }
    if (target === "audit") loadAudit(false);
    if (target === "security" && state.session?.access_token) loadSecurityData();
    if (target === "superadmin" && state.isSuperadmin) loadSuperadminData();
    if (persist) {
      try { sessionStorage.setItem(STORAGE_ACTIVE_PANE, target); } catch {}
    }
    setDrawerOpen(false);
  }

  // ================= OAuth2 PKCE & API =================
  function randomB64URL(bytesLen) {
    const arr = new Uint8Array(bytesLen);
    crypto.getRandomValues(arr);
    return btoa(String.fromCharCode(...arr)).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
  }
  async function pkceChallenge(verifier) {
    const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(verifier));
    return btoa(String.fromCharCode(...new Uint8Array(digest))).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
  }
  function redirectURI() { return location.origin + location.pathname; }

  async function apiFetch(path, opts = {}) {
    const headers = Object.assign({ Accept: "application/json" }, opts.headers || {});
    if (state.session?.access_token && !headers.Authorization) {
      headers.Authorization = `Bearer ${state.session.access_token}`;
    }
    if (opts.body && !headers["Content-Type"]) headers["Content-Type"] = "application/json";
    const resp = await fetch(`${state.origin}${path}`, { ...opts, headers });
    if (resp.status === 401 && state.session?.refresh_token && !opts._retried) {
      const refreshed = await refreshSession();
      if (refreshed) return apiFetch(path, { ...opts, _retried: true });
    }
    return resp;
  }

  async function refreshSession() {
    if (!state.session?.refresh_token) return false;
    try {
      const form = new URLSearchParams({
        grant_type: "refresh_token",
        client_id: "termbase-web",
        refresh_token: state.session.refresh_token,
      });
      const resp = await fetch(`${state.origin}/oauth/token`, {
        method: "POST",
        headers: { "Content-Type": "application/x-www-form-urlencoded", Accept: "application/json" },
        body: form.toString(),
      });
      if (!resp.ok) { saveSession(null); return false; }
      saveSession(await resp.json());
      return true;
    } catch { return false; }
  }

  async function startOAuth(provider, loginHint) {
    clearBanner();
    const verifier = randomB64URL(48);
    const st = randomB64URL(24);
    const challenge = await pkceChallenge(verifier);
    sessionStorage.setItem(STORAGE_PKCE, JSON.stringify({ verifier, state: st, origin: state.origin, redirect: redirectURI() }));
    const q = new URLSearchParams({
      response_type: "code",
      client_id: "termbase-web",
      redirect_uri: redirectURI(),
      scope: "openid email offline_access app",
      state: st,
      code_challenge: challenge,
      code_challenge_method: "S256",
    });
    if (loginHint) q.set("login_hint", loginHint);
    if (provider === "google") q.set("provider", "google");
    location.href = `${state.origin}/oauth/authorize?${q.toString()}`;
  }

  async function maybeHandleCallback() {
    const q = new URLSearchParams(location.search);
    const code = q.get("code");
    const err = q.get("error");
    const returnedState = q.get("state");
    if (!code && !err) return false;

    history.replaceState({}, document.title, location.pathname);
    if (err) { banner(q.get("error_description") || `Sign-in error: ${err}`, "error"); return true; }
    const rawTx = sessionStorage.getItem(STORAGE_PKCE);
    sessionStorage.removeItem(STORAGE_PKCE);
    if (!rawTx) { banner("Sign-in session expired. Please try again.", "error"); return true; }
    const tx = JSON.parse(rawTx);
    if (tx.state !== returnedState) { banner("OAuth state mismatch. Sign-in aborted.", "error"); return true; }
    state.origin = tx.origin;
    const form = new URLSearchParams({
      grant_type: "authorization_code",
      client_id: "termbase-web",
      code,
      redirect_uri: tx.redirect,
      code_verifier: tx.verifier,
    });
    const resp = await fetch(`${state.origin}/oauth/token`, {
      method: "POST",
      headers: { "Content-Type": "application/x-www-form-urlencoded", Accept: "application/json" },
      body: form.toString(),
    });
    if (!resp.ok) {
      const problem = await resp.json().catch(() => ({}));
      banner(problem.detail || `Token exchange failed (HTTP ${resp.status})`, "error");
      return true;
    }
    saveSession(await resp.json());
    banner("Signed in to TermBase Cloud.", "ok");
    return true;
  }

  async function checkServerAndProviders() {
    const pill = el("server-health-pill");
    if (pill) { pill.textContent = "Checking…"; pill.className = "pill mono"; }
    try {
      const [hz, prov] = await Promise.all([
        fetch(`${state.origin}/healthz`),
        fetch(`${state.origin}/v2/auth/providers`).catch(() => null),
      ]);
      if (!hz.ok) throw new Error(`HTTP ${hz.status}`);
      const h = await hz.json();
      if (pill) { pill.textContent = `Ready · ${h.profile}`; pill.className = "pill pill-accent mono"; }
      const googleOn = Boolean(prov && prov.ok && (await prov.json()).google);
      document.documentElement.classList.toggle("portal-google-ready", googleOn);
      try { localStorage.setItem(STORAGE_PROVIDERS_CACHE, JSON.stringify({ origin: state.origin, google: googleOn })); } catch {}
    } catch {
      if (pill) { pill.textContent = "Unreachable"; pill.className = "pill pill-danger mono"; }
      document.documentElement.classList.remove("portal-google-ready");
    }
  }

  function setAuthedUI(authed) {
    document.documentElement.classList.remove("portal-booting");
    document.documentElement.classList.toggle("portal-authed", authed);
    document.body.classList.toggle("portal-authed", authed);
    document.title = authed ? "Account Portal — TermBase" : "Sign In — TermBase";
    if (!authed) closeWorkspacePopover();
  }

  function preHydrateFromCache() {
    if (!state.session?.access_token) return false;
    setAuthedUI(true);
    setAuthHintCookie(true);
    const cached = loadCachedProfile();
    if (cached) {
      if (el("portal-user-pill")) el("portal-user-pill").textContent = cached.email;
      if (el("portal-topbar-avatar")) el("portal-topbar-avatar").textContent = computeInitials(cached.display_name || cached.email, "T");
      if (el("ov-email")) el("ov-email").textContent = cached.display_name ? `${cached.display_name} (${cached.email})` : cached.email;
      const accEl = el("ov-account-id");
      if (accEl && cached.account_id) { accEl.textContent = cached.account_id; accEl.dataset.rawId = cached.account_id; }
      if (el("ov-profile")) el("ov-profile").textContent = cached.profile === "selfhosted" ? "Self-Hosted" : "TermBase Cloud";
      if (el("ov-server-url")) el("ov-server-url").textContent = state.origin;
      updateSuperadminChrome(Boolean(cached.is_superadmin));
    }
    updateWorkspaceChrome();
    const hashPane = (location.hash || "").replace(/^#/, "").toLowerCase();
    const savedPane = (() => { try { return sessionStorage.getItem(STORAGE_ACTIVE_PANE); } catch { return null; } })();
    const initial = (hashPane === "teams" || hashPane === "orgs")
      ? "teams"
      : (hashPane && el(`pane-${hashPane}`) ? hashPane : (savedPane || "overview"));
    activatePane(initial, false);
    return true;
  }

  // ================= Load Live Data =================
  async function loadAll() {
    if (!state.session?.access_token) { setSyncing(false); setAuthedUI(false); return; }
    setSyncing(true);
    try {
      const meRes = await apiFetch("/v2/me");
      if (!meRes.ok) {
        if (meRes.status === 401) {
          saveSession(null);
          setAuthedUI(false);
          banner("Session expired. Please sign in again.", "error");
        } else {
          banner(`Server returned HTTP ${meRes.status} while loading account.`, "error");
        }
        return;
      }
      state.me = await meRes.json();
      saveCachedProfile(state.me);
      setAuthedUI(true);

      const prof = state.me.capabilities?.profile || "saas";
      if (el("portal-user-pill")) el("portal-user-pill").textContent = state.me.email;
      if (el("portal-topbar-avatar")) el("portal-topbar-avatar").textContent = computeInitials(state.me.display_name || state.me.email, "T");
      if (el("ov-email")) el("ov-email").textContent = state.me.display_name ? `${state.me.display_name} (${state.me.email})` : state.me.email;
      const accEl = el("ov-account-id");
      if (accEl) { accEl.textContent = state.me.account_id; accEl.dataset.rawId = state.me.account_id; }
      if (el("ov-profile")) el("ov-profile").textContent = prof === "selfhosted" ? "Self-Hosted" : "TermBase Cloud";
      if (el("ov-server-url")) el("ov-server-url").textContent = state.origin;

      renderCapabilities();
      updateSuperadminChrome(Boolean(state.me.is_superadmin));
      if (Array.isArray(state.me.linked_servers)) {
        state.linkedServers = state.me.linked_servers;
      }
      const tasks = [loadJWKS(), loadDevices(), loadSync(), loadOrgs(), loadLinkedServers(), loadIncomingInvitations(), loadDiscovery(), loadBilling()];
      if (state.isSuperadmin && state.activePane === "superadmin") tasks.push(loadSuperadminData());
      await Promise.all(tasks);
      validateWorkspaceSelection();
      updateWorkspaceChrome();
      renderMembersPane();
      renderTeamsPane();
      renderSyncScopes();
      renderLinkedServers();
      if (state.activePane === "audit") await loadAudit(false);
    } finally {
      setSyncing(false);
    }
  }

  function renderCapabilities() {
    const featEl = el("ov-features");
    if (!featEl || !state.me) return;
    const entries = Object.entries(state.me.capabilities || {}).filter(([k]) => k !== "profile");
    featEl.innerHTML = entries.map(([k, v]) => {
      const meta = CAPABILITY_META[k] || { title: k.replace(/_/g, " "), desc: k };
      return `<div class="list-row">
        <div>
          <div class="list-row-title">${esc(meta.title)}</div>
          <div class="list-row-sub">${esc(meta.desc)}</div>
        </div>
        <span class="pill ${v ? "pill-accent" : ""}">${v ? "Enabled" : "Off"}</span>
      </div>`;
    }).join("");
  }

  function renderOverviewWorkspaceContext() {
    const meta = resolveWorkspaceMeta();
    const title = el("ov-title");
    const sub = el("ov-subtitle");
    const primBtn = el("ov-primary-cta");
    const secBtn = el("ov-secondary-cta");
    const cells = document.querySelectorAll("#ov-summary-strip .summary-cell");

    if (meta.kind === "org" || meta.kind === "team") {
      const det = state.orgDetailsById[meta.orgId];
      const memberCount = det ? (det.members || []).length : 1;
      const teamCount = det ? (det.teams || []).length : 0;
      const scopedCount = getScopedSyncVaults().length;

      if (title) title.textContent = meta.name;
      if (sub) sub.textContent = meta.kind === "org"
        ? `Organization workspace · ${meta.slug} · Your role: ${meta.role}`
        : `Nested team inside ${meta.org.name} · ${meta.slug}`;
      if (primBtn) {
        primBtn.textContent = "Invite member";
        primBtn.onclick = () => openInviteModal();
      }
      if (secBtn) {
        secBtn.textContent = "New nested team";
        secBtn.onclick = () => openCreateTeamModal();
      }
      if (cells[0]) cells[0].dataset.jumpPane = "members";
      if (el("sum-1-label")) el("sum-1-label").textContent = "Members";
      if (el("sum-1-val")) el("sum-1-val").textContent = String(memberCount);
      if (el("sum-1-note")) el("sum-1-note").textContent = "Manage access";

      if (cells[1]) cells[1].dataset.jumpPane = "sync";
      if (el("sum-2-label")) el("sum-2-label").textContent = "Sync Vaults";
      if (el("sum-2-val")) el("sum-2-val").textContent = String(scopedCount);
      if (el("sum-2-note")) el("sum-2-note").textContent = "Suite tb1 encrypted";

      if (cells[2]) cells[2].dataset.jumpPane = "teams";
      if (el("sum-3-label")) el("sum-3-label").textContent = "Nested Teams";
      if (el("sum-3-val")) el("sum-3-val").textContent = String(teamCount);
      if (el("sum-3-note")) el("sum-3-note").textContent = "Team sub-vaults";
    } else {
      if (title) title.textContent = "Overview";
      if (sub) sub.textContent = state.me?.email ? `Signed in as ${state.me.email}` : "Your personal TermBase workspace.";
      if (primBtn) {
        primBtn.textContent = "Copy desktop token";
        primBtn.onclick = () => copyDesktopToken();
      }
      if (secBtn) {
        secBtn.textContent = "New organization";
        secBtn.onclick = () => openModal("modal-create-org");
      }
      if (cells[0]) cells[0].dataset.jumpPane = "devices";
      if (el("sum-1-label")) el("sum-1-label").textContent = "Devices";
      if (el("sum-1-val")) el("sum-1-val").textContent = String(state.devices.length);
      if (el("sum-1-note")) el("sum-1-note").textContent = "Linked SSH & RDP clients";

      if (cells[1]) cells[1].dataset.jumpPane = "sync";
      if (el("sum-2-label")) el("sum-2-label").textContent = "Sync Vaults";
      if (el("sum-2-val")) el("sum-2-val").textContent = String(state.scopes.length);
      if (el("sum-2-note")) el("sum-2-note").textContent = "Suite tb1 encrypted";

      if (cells[2]) cells[2].dataset.jumpPane = "teams";
      if (el("sum-3-label")) el("sum-3-label").textContent = "Organizations";
      if (el("sum-3-val")) el("sum-3-val").textContent = String(state.orgs.length);
      if (el("sum-3-note")) el("sum-3-note").textContent = state.invitations.length ? `${state.invitations.length} pending invite(s)` : "Nested team vaults";
    }

    const planCode = state.subscription?.plan_code || (state.me?.capabilities?.profile === "selfhosted" ? "Self-Hosted" : "Free");
    if (el("sum-4-val")) el("sum-4-val").textContent = planCode === "free" ? "Free" : planCode.replace(/^./, (c) => c.toUpperCase());
  }

  async function loadJWKS() {
    const r = await apiFetch("/v2/entitlement-keys");
    if (!r.ok) return;
    const j = await r.json();
    const count = (j.keys || []).length;
    if (el("ov-jwks-count")) el("ov-jwks-count").textContent = `${count} key${count === 1 ? "" : "s"}`;
    if (el("ov-jwks-kid")) el("ov-jwks-kid").textContent = j.keys?.[0]?.kid ? `kid: ${j.keys[0].kid}` : "—";
  }

  async function loadDevices() {
    const r = await apiFetch("/v2/devices");
    if (!r.ok) return;
    state.devices = (await r.json()).devices || [];
    if (el("nav-device-count")) el("nav-device-count").textContent = String(state.devices.length);
    const tb = el("devices-tbody");
    if (!tb) return;
    if (!state.devices.length) {
      tb.innerHTML = '<tr><td colspan="6"><div class="empty-state"><h3>No devices linked yet</h3><p>Sign in from TermBase on macOS, Linux, or Windows to link this account and sync SSH &amp; RDP vaults.</p></div></td></tr>';
      return;
    }
    tb.innerHTML = state.devices.map((dev) => `<tr>
      <td><strong>${esc(dev.name)}</strong></td>
      <td class="mono">${esc(dev.platform)}</td>
      <td class="mono cell-muted">${esc(dev.os_version)} · v${esc(dev.app_version)}</td>
      <td><span class="pill ${dev.revoked_at ? "pill-danger" : "pill-accent"} mono">${dev.revoked_at ? "Revoked" : "Active"}</span></td>
      <td class="mono cell-muted">${esc((dev.last_seen_at || "").slice(0, 16).replace("T", " "))}</td>
      <td class="cell-actions">${dev.revoked_at ? '<span class="cell-muted">—</span>' : `<button class="btn btn-sm btn-danger" data-revoke-dev="${esc(dev.id)}" type="button">Revoke</button>`}</td>
    </tr>`).join("");
    tb.querySelectorAll("[data-revoke-dev]").forEach((btn) => {
      btn.addEventListener("click", async () => {
        const res = await apiFetch(`/v2/devices/${encodeURIComponent(btn.dataset.revokeDev)}`, { method: "DELETE" });
        if (res.ok) { banner("Device revoked.", "ok"); await loadDevices(); renderOverviewWorkspaceContext(); }
      });
    });
  }

  function getScopedSyncVaults() {
    if (state.activeWorkspace.kind === "org") {
      const oId = state.activeWorkspace.id;
      const det = state.orgDetailsById[oId];
      const allowed = new Set([`org:${oId}`]);
      for (const tm of (det && det.teams) || []) {
        if (tm.sync_scope) allowed.add(tm.sync_scope);
        allowed.add(`team:${tm.id}`);
      }
      const matched = state.scopes.filter((s) => allowed.has(s.scope));
      return matched.length ? matched : state.scopes;
    }
    if (state.activeWorkspace.kind === "team") {
      const det = state.orgDetailsById[state.activeWorkspace.orgId];
      const tm = det && (det.teams || []).find((t) => t.id === state.activeWorkspace.id);
      const scope = (tm && tm.sync_scope) || `team:${state.activeWorkspace.id}`;
      const matched = state.scopes.filter((s) => s.scope === scope);
      return matched.length ? matched : state.scopes;
    }
    return state.scopes;
  }

  async function loadSync() {
    const r = await apiFetch("/v2/sync/scopes");
    if (!r.ok) return;
    state.scopes = (await r.json()).scopes || [];
    renderSyncScopes();
  }

  function resolveSyncScopeDisplay(s) {
    const rawScope = String(s?.scope || "");
    if (rawScope === "personal") {
      return {
        title: s.display_name || "Personal Vault",
        kind: "Personal",
        sub: state.me?.email || "Private personal vault",
        avatar: computeInitials(state.me?.display_name || state.me?.email || "P", "P"),
      };
    }
    if (rawScope.startsWith("org:")) {
      const orgId = s.organization_id || rawScope.slice(4);
      const org = state.orgs.find((o) => o.id === orgId) || state.orgDetailsById[orgId];
      const name = s.organization_name || s.display_name || org?.name || "Organization Vault";
      const slug = s.slug || org?.slug || "";
      return {
        title: name,
        kind: "Organization",
        sub: slug ? `Organization · ${slug}` : `Organization · ${orgId.slice(0, 8)}`,
        avatar: computeInitials(name, "O"),
      };
    }
    if (rawScope.startsWith("team:")) {
      const teamId = s.team_id || rawScope.slice(5);
      let teamName = s.team_name || "";
      let orgName = s.organization_name || "";
      let slug = s.slug || "";
      if (!teamName || !orgName) {
        for (const org of state.orgs) {
          const det = state.orgDetailsById[org.id];
          const tm = (det?.teams || []).find((t) => t.id === teamId || t.sync_scope === rawScope);
          if (tm) {
            if (!teamName) teamName = tm.name || "";
            if (!orgName) orgName = det?.name || org.name || "";
            if (!slug) slug = tm.slug || "";
            break;
          }
        }
      }
      const title = teamName || s.display_name || "Team Vault";
      return {
        title,
        kind: "Team",
        sub: orgName ? `${orgName} · Team${slug ? ` (${slug})` : ""}` : `Team · ${teamId.slice(0, 8)}`,
        avatar: computeInitials(title, "T"),
      };
    }
    return {
      title: s.display_name || rawScope || "Vault",
      kind: "Vault",
      sub: rawScope,
      avatar: computeInitials(s.display_name || rawScope || "V", "V"),
    };
  }

  function renderSyncScopes() {
    const scopes = getScopedSyncVaults();
    if (el("nav-scope-count")) el("nav-scope-count").textContent = String(scopes.length);
    const tb = el("sync-tbody");
    if (!tb) return;
    tb.innerHTML = scopes.length ? scopes.map((s) => {
      const meta = resolveSyncScopeDisplay(s);
      const rev = s.horizon ?? s.head_revision ?? 0;
      return `<tr>
      <td>
        <div class="cell-user">
          <span class="avatar avatar-sq">${esc(meta.avatar)}</span>
          <div>
            <div><strong>${esc(meta.title)}</strong></div>
            <div class="cell-muted" style="font-size:12px;" title="${esc(s.scope)}">${esc(meta.sub)}</div>
          </div>
        </div>
      </td>
      <td class="mono">${esc(s.role)}</td>
      <td class="mono">${esc(s.epoch)}</td>
      <td class="mono">${esc(rev)}</td>
      <td class="cell-actions"><span class="pill ${s.vault_key_rotation_required ? "pill-warn" : "pill-accent"} mono">${s.vault_key_rotation_required ? "Rotate key" : "Current"}</span></td>
    </tr>`;
    }).join("") : '<tr><td colspan="5" class="cell-muted" style="text-align:center;padding:28px;">No sync vaults active yet.</td></tr>';
  }

  async function loadIncomingInvitations() {
    const r = await apiFetch("/v2/invitations");
    if (!r.ok) return;
    state.invitations = (await r.json()).invitations || [];
    const strip = el("incoming-invites-strip");
    const countEl = el("incoming-invites-count");
    const tb = el("incoming-invites-tbody");
    if (!strip || !tb) return;
    if (!state.invitations.length) {
      strip.classList.remove("visible");
      tb.innerHTML = "";
      return;
    }
    strip.classList.add("visible");
    if (countEl) countEl.textContent = String(state.invitations.length);
    tb.innerHTML = state.invitations.map((i) => `<tr>
      <td><strong>${esc(i.organization_name)}${i.team_name ? ` / ${esc(i.team_name)}` : ""}</strong></td>
      <td><span class="pill pill-accent mono">${esc(i.kind === "org" ? "Organization" : "Team")}</span></td>
      <td class="mono">${esc(i.role)}</td>
      <td class="cell-muted">${esc(i.inviter_email || i.inviter_name || "Admin")}</td>
      <td class="cell-actions">
        <div style="display:inline-flex;gap:6px;">
          <button class="btn btn-sm btn-primary" data-acc-kind="${esc(i.kind)}" data-acc-id="${esc(i.id)}" type="button">Accept</button>
          <button class="btn btn-sm" data-dec-kind="${esc(i.kind)}" data-dec-id="${esc(i.id)}" type="button">Decline</button>
        </div>
      </td>
    </tr>`).join("");
    tb.querySelectorAll("[data-acc-id]").forEach((b) => b.addEventListener("click", async () => {
      const res = await apiFetch(`/v2/invitations/${encodeURIComponent(b.dataset.accKind)}/${encodeURIComponent(b.dataset.accId)}/accept`, { method: "POST" });
      if (res.ok) { banner("Invitation accepted! Vault scope provisioned.", "ok"); await loadAll(); }
      else banner("Could not accept invitation.", "error");
    }));
    tb.querySelectorAll("[data-dec-id]").forEach((b) => b.addEventListener("click", async () => {
      const res = await apiFetch(`/v2/invitations/${encodeURIComponent(b.dataset.decKind)}/${encodeURIComponent(b.dataset.decId)}/decline`, { method: "POST" });
      if (res.ok) { banner("Invitation declined.", "ok"); await loadIncomingInvitations(); renderOverviewWorkspaceContext(); }
    }));
  }

  async function loadOrgs() {
    const r = await apiFetch("/v2/orgs");
    if (!r.ok) return;
    state.orgs = (await r.json()).organizations || [];
    // Pre-fetch org details across all organizations so the Workspace Switcher and Sync Vaults show real names!
    await Promise.all(state.orgs.map((o) => fetchOrgDetail(o.id)));
  }

  async function loadLinkedServers() {
    const r = await apiFetch("/v2/account/linked-servers");
    if (!r.ok) return;
    const data = await r.json().catch(() => ({}));
    state.linkedServers = Array.isArray(data.linked_servers) ? data.linked_servers : [];
    renderLinkedServers();
    probeLinkedServersInBrowser();
  }

  async function probeLinkedServersInBrowser() {
    for (const srv of state.linkedServers) {
      const origin = srv.origin;
      state.linkedServerHealth[srv.id] = { status: "checking", label: "Checking…" };
      renderLinkedServers();
      const ctrl = new AbortController();
      const timer = setTimeout(() => ctrl.abort(), 3500);
      try {
        const resp = await fetch(`${origin}/healthz`, { mode: "cors", signal: ctrl.signal });
        clearTimeout(timer);
        if (resp.ok) {
          state.linkedServerHealth[srv.id] = { status: "online", label: "Online" };
        } else {
          state.linkedServerHealth[srv.id] = { status: "warn", label: `HTTP ${resp.status}` };
        }
      } catch {
        clearTimeout(timer);
        state.linkedServerHealth[srv.id] = { status: "private", label: "Private / Unreachable" };
      }
      renderLinkedServers();
    }
  }

  function renderLinkedServers() {
    const tb = el("linked-servers-tbody");
    if (!tb) return;
    if (!state.linkedServers.length) {
      tb.innerHTML = '<tr><td colspan="5"><div class="empty-state"><h3>No self-hosted servers linked</h3><p>Connect a self-hosted TermBase server here or in any desktop app — it automatically syncs to all your devices.</p><button class="btn btn-primary btn-sm" type="button" id="empty-link-server-btn">+ Connect server</button></div></td></tr>';
      el("empty-link-server-btn")?.addEventListener("click", () => openModal("modal-link-server"));
      return;
    }
    tb.innerHTML = state.linkedServers.map((s) => {
      const h = state.linkedServerHealth[s.id] || { status: "checking", label: "Checking…" };
      const pillCls = h.status === "online" ? "pill-accent" : (h.status === "checking" ? "" : "pill-warn");
      const titleTip = h.status === "private"
        ? "Not publicly reachable from this browser (may require corporate VPN/LAN or CORS — desktop apps probe directly)."
        : s.origin;
      return `<tr>
        <td>
          <div class="cell-user">
            <span class="avatar avatar-sq">${esc(computeInitials(s.label, "S"))}</span>
            <strong>${esc(s.label)}</strong>
          </div>
        </td>
        <td class="mono cell-muted">${esc(s.origin)}</td>
        <td><span class="pill ${pillCls} mono" title="${esc(titleTip)}">${esc(h.label)}</span></td>
        <td>
          <button class="btn btn-sm" data-toggle-ls-pv="${esc(s.id)}" data-cur-pv="${s.include_personal_vault ? "1" : "0"}" type="button">
            ${s.include_personal_vault ? "Included" : "Orgs & Teams only"}
          </button>
        </td>
        <td class="cell-actions">
          <button class="btn btn-sm btn-danger" data-del-ls="${esc(s.id)}" type="button">Remove</button>
        </td>
      </tr>`;
    }).join("");
    tb.querySelectorAll("[data-toggle-ls-pv]").forEach((btn) => btn.addEventListener("click", async () => {
      const next = btn.dataset.curPv !== "1";
      const res = await apiFetch(`/v2/account/linked-servers/${encodeURIComponent(btn.dataset.toggleLsPv)}`, {
        method: "PATCH",
        body: JSON.stringify({ include_personal_vault: next }),
      });
      if (res.ok) {
        banner(next ? "Personal Vault sync enabled for this self-hosted server." : "Server scoped to Organizations & Teams only.", "ok");
        await loadLinkedServers();
      } else {
        banner("Could not update linked server.", "error");
      }
    }));
    tb.querySelectorAll("[data-del-ls]").forEach((btn) => btn.addEventListener("click", async () => {
      const res = await apiFetch(`/v2/account/linked-servers/${encodeURIComponent(btn.dataset.delLs)}`, { method: "DELETE" });
      if (res.ok) {
        banner("Self-hosted server removed from your account.", "ok");
        await loadLinkedServers();
      } else {
        banner("Could not remove linked server.", "error");
      }
    }));
  }

  async function fetchOrgDetail(orgId) {
    const r = await apiFetch(`/v2/orgs/${encodeURIComponent(orgId)}`);
    if (!r.ok) return null;
    const detail = await r.json();
    state.orgDetailsById[orgId] = detail;
    return detail;
  }

  function openCreateTeamModal() {
    const oId = activeOrgId();
    if (!oId) return;
    const det = state.orgDetailsById[oId];
    const teams = (det && det.teams) || [];
    const parentSel = el("team-parent");
    if (parentSel) {
      parentSel.innerHTML = '<option value="">Top-level team</option>' + teams.map((t) => `<option value="${esc(t.id)}">${esc(t.name)}</option>`).join("");
      if (state.activeWorkspace.kind === "team") {
        parentSel.value = state.activeWorkspace.id;
      }
    }
    openModal("modal-create-team");
  }

  function openInviteModal() {
    const oId = activeOrgId();
    if (!oId) return;
    const meta = resolveWorkspaceMeta();
    const det = state.orgDetailsById[oId];
    const teams = (det && det.teams) || [];
    if (el("modal-invite-title")) el("modal-invite-title").textContent = `Invite member to ${meta.name}`;
    const invTeamSel = el("invite-team");
    if (invTeamSel) {
      invTeamSel.innerHTML = '<option value="">Whole organization</option>' + teams.map((t) => `<option value="${esc(t.id)}">Team: ${esc(t.name)}</option>`).join("");
      if (state.activeWorkspace.kind === "team") {
        invTeamSel.value = state.activeWorkspace.id;
      }
    }
    openModal("modal-invite-member");
  }

  function renderMembersPane() {
    const oId = activeOrgId();
    const mBody = el("workspace-members-tbody");
    const iBody = el("workspace-invites-tbody");
    if (!oId || !mBody || !iBody) return;
    const det = state.orgDetailsById[oId];
    if (!det) {
      mBody.innerHTML = '<tr><td colspan="3" class="cell-muted" style="text-align:center;padding:28px;">Loading members…</td></tr>';
      return;
    }
    const meta = resolveWorkspaceMeta();
    const isAdmin = det.caller_role === "owner" || det.caller_role === "admin";
    const members = det.members || [];
    const invites = det.invitations || [];
    const teams = det.teams || [];
    const teamById = Object.fromEntries(teams.map((t) => [t.id, t.name]));
    const myEmail = (state.me?.email || "").toLowerCase();

    if (el("members-title")) el("members-title").textContent = `${meta.name} · Members`;
    if (el("members-sub")) el("members-sub").textContent = meta.kind === "team"
      ? `Organization members of ${det.name}. Invite directly into ${meta.name} using the button on the right.`
      : `Manage who has access to ${det.name}'s encrypted SSH & RDP vaults.`;
    if (el("btn-open-invite-modal")) el("btn-open-invite-modal").style.display = isAdmin ? "inline-flex" : "none";
    if (el("nav-member-count")) el("nav-member-count").textContent = String(members.length);
    if (el("tab-active-member-count")) el("tab-active-member-count").textContent = String(members.length);
    if (el("tab-pending-invite-count")) el("tab-pending-invite-count").textContent = String(invites.length);

    mBody.innerHTML = members.map((m) => {
      const isSelf = (m.email || "").toLowerCase() === myEmail;
      const initials = computeInitials(m.email, "U");
      const roleBadge = `<span class="pill ${m.role === "owner" ? "pill-accent" : ""} mono">${esc(m.role)}</span>`;
      const actionCell = isSelf
        ? '<span class="pill">You</span>'
        : (isAdmin ? `<button class="btn btn-sm btn-danger" data-rem-mem="${esc(m.id)}" type="button">Remove</button>` : '<span class="cell-muted">—</span>');
      return `<tr>
        <td><div class="cell-user"><span class="avatar">${esc(initials)}</span><span>${esc(m.email)}</span></div></td>
        <td>${roleBadge}</td>
        <td class="cell-actions">${actionCell}</td>
      </tr>`;
    }).join("");

    mBody.querySelectorAll("[data-rem-mem]").forEach((b) => b.addEventListener("click", async () => {
      const res = await apiFetch(`/v2/orgs/${encodeURIComponent(oId)}/members/${encodeURIComponent(b.dataset.remMem)}`, { method: "DELETE" });
      if (res.ok) {
        banner("Member removed & Vault Key rotation flagged.", "ok");
        await fetchOrgDetail(oId);
        renderMembersPane();
        renderOverviewWorkspaceContext();
      } else {
        const p = await res.json().catch(() => ({}));
        banner(p.detail || "Could not remove member.", "error");
      }
    }));

    if (!invites.length) {
      iBody.innerHTML = `<tr><td colspan="4"><div class="empty-state"><h3>No pending invitations</h3><p>Invite teammates by email to share encrypted SSH &amp; RDP vaults.</p>${isAdmin ? '<button class="btn btn-primary btn-sm" type="button" id="empty-invite-btn">Invite member</button>' : ""}</div></td></tr>`;
      el("empty-invite-btn")?.addEventListener("click", () => openInviteModal());
    } else {
      iBody.innerHTML = invites.map((i) => `<tr>
        <td>${esc(i.email)}</td>
        <td class="mono">${esc(i.role)}</td>
        <td><span class="pill mono">${i.team_id ? esc("Team: " + (teamById[i.team_id] || "team")) : "Organization"}</span></td>
        <td class="cell-actions">${isAdmin ? `<button class="btn btn-sm btn-danger" data-rev-inv="${esc(i.id)}" type="button">Revoke</button>` : '<span class="cell-muted">—</span>'}</td>
      </tr>`).join("");
      iBody.querySelectorAll("[data-rev-inv]").forEach((b) => b.addEventListener("click", async () => {
        const res = await apiFetch(`/v2/orgs/${encodeURIComponent(oId)}/invitations/${encodeURIComponent(b.dataset.revInv)}`, { method: "DELETE" });
        if (res.ok) {
          banner("Invitation revoked.", "ok");
          await fetchOrgDetail(oId);
          renderMembersPane();
        }
      }));
    }
  }

  function renderTeamsPane() {
    const meta = resolveWorkspaceMeta();
    const head = el("teams-table-head");
    const tb = el("workspace-teams-tbody");
    const newOrgBtn = el("btn-open-create-org-modal");
    const newTeamBtn = el("btn-open-create-team-modal");
    if (!tb || !head) return;

    if (meta.kind === "personal") {
      if (el("teams-page-title")) el("teams-page-title").textContent = "Organizations";
      if (el("teams-page-sub")) el("teams-page-sub").textContent = "Open an organization to manage members, nested teams, and compliance audit logs, or switch anytime from the top-left menu.";
      newOrgBtn?.classList.remove("is-hidden");
      newTeamBtn?.classList.add("is-hidden");
      head.innerHTML = '<th>Organization</th><th>Slug</th><th>Your role</th><th>Seat limit</th><th class="cell-actions">Action</th>';

      if (!state.orgs.length) {
        tb.innerHTML = '<tr><td colspan="5"><div class="empty-state"><h3>No organizations yet</h3><p>Create an organization to organize SSH &amp; RDP hosts into zero-knowledge nested team vaults.</p><button class="btn btn-primary btn-sm" type="button" id="empty-create-org-btn">New organization</button></div></td></tr>';
        el("empty-create-org-btn")?.addEventListener("click", () => openModal("modal-create-org"));
        return;
      }
      tb.innerHTML = state.orgs.map((o) => {
        const det = state.orgDetailsById[o.id];
        const teamCount = det ? (det.teams || []).length : 0;
        return `<tr>
          <td>
            <div class="cell-user">
              <span class="avatar avatar-sq">${esc(computeInitials(o.name, "O"))}</span>
              <div>
                <div><strong>${esc(o.name)}</strong></div>
                <div class="cell-muted" style="font-size:12px;">${teamCount} nested team${teamCount === 1 ? "" : "s"}</div>
              </div>
            </div>
          </td>
          <td class="mono cell-muted">${esc(o.slug)}</td>
          <td><span class="pill pill-accent mono">${esc(o.caller_role)}</span></td>
          <td class="mono">${esc(o.seat_limit)}</td>
          <td class="cell-actions"><button class="btn btn-sm" data-open-org="${esc(o.id)}" type="button">Open workspace</button></td>
        </tr>`;
      }).join("");
      tb.querySelectorAll("[data-open-org]").forEach((b) => {
        b.addEventListener("click", () => selectWorkspace({ kind: "org", id: b.dataset.openOrg }, "members"));
      });
      return;
    }

    // Org or Team workspace: show Nested Teams inside this org
    const oId = meta.orgId;
    const det = state.orgDetailsById[oId];
    const isAdmin = det && (det.caller_role === "owner" || det.caller_role === "admin");
    if (el("teams-page-title")) el("teams-page-title").textContent = `${det ? det.name : meta.name} · Teams`;
    if (el("teams-page-sub")) el("teams-page-sub").textContent = "Nested teams inherit organization security while isolating Suite tb1 SSH & RDP vaults by squad.";
    newOrgBtn?.classList.add("is-hidden");
    newTeamBtn?.classList.toggle("is-hidden", !isAdmin);
    head.innerHTML = '<th>Team</th><th>Parent</th><th>Members</th><th>Vault</th><th class="cell-actions">Action</th>';

    const teams = (det && det.teams) || [];
    const teamById = Object.fromEntries(teams.map((t) => [t.id, t.name]));
    if (!teams.length) {
      tb.innerHTML = `<tr><td colspan="5"><div class="empty-state"><h3>No nested teams yet</h3><p>Create teams like SRE, Platform, or DevOps with dedicated encrypted host vaults.</p>${isAdmin ? '<button class="btn btn-primary btn-sm" type="button" id="empty-create-team-btn">New team</button>' : ""}</div></td></tr>`;
      el("empty-create-team-btn")?.addEventListener("click", () => openCreateTeamModal());
      return;
    }
    tb.innerHTML = teams.map((t) => `<tr>
      <td><strong>${esc(t.name)}</strong></td>
      <td class="cell-muted">${t.parent_team_id ? esc(teamById[t.parent_team_id] || "—") : "Top-level"}</td>
      <td class="mono">${esc(t.member_count || 1)}</td>
      <td class="cell-muted" title="${esc(t.sync_scope)}">${esc(det ? `${det.name} / ${t.name}` : t.name)} <span class="mono" style="opacity:.7;">(${esc(t.slug)})</span></td>
      <td class="cell-actions"><button class="btn btn-sm" data-open-team="${esc(t.id)}" type="button">Switch to team</button></td>
    </tr>`).join("");
    tb.querySelectorAll("[data-open-team]").forEach((b) => {
      b.addEventListener("click", () => selectWorkspace({ kind: "team", orgId: oId, id: b.dataset.openTeam }, "members"));
    });
  }

  async function loadAudit(asCSV) {
    const oId = activeOrgId();
    const meta = resolveWorkspaceMeta();
    if (el("audit-title")) el("audit-title").textContent = meta.org ? `${meta.org.name} · Audit Logs` : "Audit Logs";
    if (!oId) {
      if (el("audit-tbody")) el("audit-tbody").innerHTML = '<tr><td colspan="5" class="cell-muted" style="text-align:center;padding:28px;">Switch to an organization to inspect its audit logs.</td></tr>';
      return;
    }
    if (asCSV) {
      const res = await apiFetch(`/v2/orgs/${encodeURIComponent(oId)}/audit-events?format=csv`);
      if (!res.ok) { banner("CSV export failed (owner or admin required).", "error"); return; }
      const blob = await res.blob();
      const a = document.createElement("a");
      a.href = URL.createObjectURL(blob);
      a.download = `termbase-audit-${oId}.csv`;
      a.click();
      return;
    }
    const res = await apiFetch(`/v2/orgs/${encodeURIComponent(oId)}/audit-events?limit=50`);
    const tb = el("audit-tbody");
    if (!tb) return;
    if (!res.ok) {
      tb.innerHTML = '<tr><td colspan="5" class="cell-muted" style="text-align:center;padding:28px;">Owner or admin role required to view audit logs.</td></tr>';
      return;
    }
    const evs = (await res.json()).events || [];
    tb.innerHTML = evs.length ? evs.map((e) => `<tr>
      <td class="mono cell-muted">${esc((e.created_at || "").slice(0, 19).replace("T", " "))}</td>
      <td class="mono"><strong>${esc(e.action)}</strong></td>
      <td class="mono">${esc(e.target_type)}</td>
      <td class="mono cell-muted">${esc((e.actor_account_id || "system").slice(0, 8))}</td>
      <td class="mono cell-muted">${esc(e.ip_addr || "—")}</td>
    </tr>`).join("") : '<tr><td colspan="5" class="cell-muted" style="text-align:center;padding:28px;">No audit events recorded yet.</td></tr>';
  }

  async function loadDiscovery() {
    const r = await apiFetch("/.well-known/openid-configuration");
    if (r.ok && el("discovery-json")) el("discovery-json").textContent = JSON.stringify(await r.json(), null, 2);
  }

  async function loadBilling() {
    if (!state.me?.capabilities?.billing_enabled) {
      if (el("sub-plan-label")) el("sub-plan-label").textContent = "Self-Hosted (Unlimited / Free)";
      if (el("sub-meta-line")) el("sub-meta-line").textContent = "Billing routes are strictly disabled on PROFILE=selfhosted.";
      if (el("sub-gw-pill")) el("sub-gw-pill").textContent = "Self-Hosted";
      if (el("billing-plans-grid")) el("billing-plans-grid").innerHTML = "";
      renderActiveAdjustmentSummary(null);
      const ir = await apiFetch("/v2/billing/invoices");
      state.userInvoices = ir.ok ? ((await ir.json()).invoices || []) : [];
      renderUserInvoices();
      return;
    }
    const [pr, sr] = await Promise.all([apiFetch("/v2/pricing"), apiFetch("/v2/billing/subscription")]);
    if (pr.ok) {
      const p = await pr.json();
      state.plans = p.plans || [];
      state.checkoutReady = !!p.checkout_ready;
    }
    if (sr.ok) {
      const s = await sr.json();
      state.subscription = s;
      state.userInvoices = Array.isArray(s.invoices) ? s.invoices : [];
      if (el("sub-plan-label")) {
        el("sub-plan-label").textContent = s.plan_code === "free"
          ? "Free Local / Personal"
          : `${formatPlanNameTB(s.plan_code)}${s.seats > 1 ? ` · ${s.seats} seats` : ""} (${s.status})`;
      }
      if (el("sub-meta-line")) el("sub-meta-line").textContent = `Swipe gateway: ${s.checkout_ready ? "Ready" : "Pending"} · Environment: ${s.environment}`;
      if (el("sub-gw-pill")) el("sub-gw-pill").textContent = s.checkout_ready ? "Swipe Live" : "Swipe Pending";
      renderActiveAdjustmentSummary(s.active_adjustment || null);
      renderUserInvoices();
    }
    renderBillingPlans();
  }

  function renderActiveAdjustmentSummary(adj) {
    const row = el("sub-adjustment-row");
    if (!row) return;
    if (!adj) {
      row.classList.add("is-hidden");
      return;
    }
    row.classList.remove("is-hidden");
    const scopeLabel = adj.target_type === "org" ? `Organization (${adj.target_name || "Org"})` : `Account (${adj.target_email || state.me?.email || ""})`;
    if (el("sub-adjustment-title")) {
      el("sub-adjustment-title").textContent = `Adjusted Plan Active · ${formatPlanNameTB(adj.plan_code)}${adj.seats > 1 ? ` × ${adj.seats} seats` : ""}`;
    }
    if (el("sub-adjustment-desc")) {
      const reasonPart = adj.reason ? `${adj.reason} · ` : "";
      el("sub-adjustment-desc").textContent = `${reasonPart}${scopeLabel} · List ${formatCents(adj.subtotal_cents, adj.currency)} → Net ${formatCents(adj.final_total_cents, adj.currency)}`;
    }
    if (el("sub-adjustment-pill")) {
      el("sub-adjustment-pill").textContent = adj.discount_type === "comp"
        ? "100% Comp ($0.00)"
        : (adj.discount_type === "percent" ? `${Math.round(adj.discount_percent || 0)}% Off` : formatCents(adj.final_total_cents, adj.currency));
    }
  }

  function openInvoiceModal(inv) {
    if (!inv) return;
    const stUp = String(inv.status || "paid").toUpperCase();
    const stPill = el("inv-modal-status");
    if (stPill) {
      stPill.textContent = stUp;
      stPill.className = stUp === "PAID" ? "pill pill-accent mono" : (stUp === "VOID" ? "pill pill-danger mono" : "pill pill-warn mono");
    }
    if (el("modal-inv-title")) el("modal-inv-title").textContent = `Bill ${inv.invoice_number || ""}`;
    if (el("inv-modal-number")) el("inv-modal-number").textContent = inv.invoice_number || inv.id || "—";
    if (el("inv-modal-issued")) el("inv-modal-issued").textContent = String(inv.issued_at || "").slice(0, 10) || "—";
    if (el("inv-modal-billed-to")) {
      const label = inv.billed_to_name && inv.billed_to_name !== inv.billed_to_email ? `${inv.billed_to_name} (${inv.billed_to_email || "—"})` : (inv.billed_to_email || inv.billed_to_name || "—");
      el("inv-modal-billed-to").textContent = label;
    }
    if (el("inv-modal-period")) {
      el("inv-modal-period").textContent = `${String(inv.period_start || "").slice(0, 10)} → ${String(inv.period_end || "").slice(0, 10)}`;
    }
    if (el("inv-modal-method")) el("inv-modal-method").textContent = inv.payment_method || "—";
    if (el("inv-modal-scope")) el("inv-modal-scope").textContent = inv.target_type === "org" ? "Organization Plan" : "Account Plan";
    const seatsStr = inv.seats > 1 ? ` × ${inv.seats} seats` : "";
    if (el("inv-modal-plan-line")) el("inv-modal-plan-line").textContent = `${inv.plan_name || formatPlanNameTB(inv.plan_code)}${seatsStr}`;
    if (el("inv-modal-subtotal")) el("inv-modal-subtotal").textContent = formatCents(inv.subtotal_cents, inv.currency);
    const hasDisc = Number(inv.discount_cents || 0) > 0 || Boolean(inv.discount_label);
    el("inv-modal-discount-row")?.classList.toggle("is-hidden", !hasDisc);
    if (el("inv-modal-discount-label")) el("inv-modal-discount-label").textContent = inv.discount_label || `Plan Discount (${Math.round(inv.discount_percent || 0)}% off)`;
    if (el("inv-modal-discount-amt")) el("inv-modal-discount-amt").textContent = `-${formatCents(inv.discount_cents, inv.currency)}`;
    if (el("inv-modal-total")) el("inv-modal-total").textContent = formatCents(inv.total_cents, inv.currency);
    if (el("inv-modal-notes")) el("inv-modal-notes").textContent = inv.notes || "Generated automatically by TermBase Cloud billing ledger.";
    openModal("modal-view-invoice");
  }

  function renderUserInvoices() {
    const tbody = el("billing-invoices-tbody");
    if (!tbody) return;
    tbody.innerHTML = "";
    if (!state.userInvoices.length) {
      tbody.innerHTML = '<tr><td colspan="8" class="cell-muted" style="text-align:center;padding:28px;">No bills generated yet.</td></tr>';
      return;
    }
    for (const inv of state.userInvoices) {
      const tr = document.createElement("tr");
      const stUp = String(inv.status || "paid").toUpperCase();
      const stCls = stUp === "PAID" ? "pill pill-accent mono" : (stUp === "VOID" ? "pill pill-danger mono" : "pill pill-warn mono");
      const hasDisc = Number(inv.discount_cents || 0) > 0 || Boolean(inv.discount_label);
      tr.innerHTML = `
        <td class="mono"><strong>${esc(inv.invoice_number)}</strong></td>
        <td class="mono cell-muted">${esc(String(inv.period_start || "").slice(0, 10))} → ${esc(String(inv.period_end || "").slice(0, 10))}</td>
        <td>${esc(inv.plan_name || formatPlanNameTB(inv.plan_code))}${inv.seats > 1 ? ` ×${esc(inv.seats)}` : ""}</td>
        <td class="mono cell-muted">${esc(formatCents(inv.subtotal_cents, inv.currency))}</td>
        <td>${hasDisc ? `<div class="mono" style="color:var(--p-accent);">-${esc(formatCents(inv.discount_cents, inv.currency))}</div><div class="cell-muted" style="font-size:12px;">${esc(inv.discount_label || `${Math.round(inv.discount_percent || 0)}% off`)}</div>` : '<span class="cell-muted">—</span>'}</td>
        <td class="mono"><strong>${esc(formatCents(inv.total_cents, inv.currency))}</strong></td>
        <td><span class="${stCls}">${esc(stUp)}</span></td>
        <td class="cell-actions"><button class="btn btn-sm" type="button">View bill</button></td>`;
      tr.querySelector("button")?.addEventListener("click", () => openInvoiceModal(inv));
      tbody.appendChild(tr);
    }
  }

  // ================= Superadmin Governance =================
  function updateSuperadminChrome(enabled) {
    state.isSuperadmin = Boolean(enabled);
    el("nav-admin-label")?.classList.toggle("is-hidden", !state.isSuperadmin);
    el("nav-superadmin-btn")?.classList.toggle("is-hidden", !state.isSuperadmin);
    if (!state.isSuperadmin && state.activePane === "superadmin") {
      activatePane("overview", false);
    }
  }

  async function loadSuperadminData() {
    if (!state.session?.access_token || !state.isSuperadmin) return;
    try {
      const [adjRes, invRes, accRes, acctRes, orgRes] = await Promise.all([
        apiFetch("/v2/admin/plan-adjustments"),
        apiFetch("/v2/admin/invoices"),
        apiFetch("/v2/admin/access"),
        apiFetch("/v2/admin/accounts"),
        apiFetch("/v2/admin/orgs"),
      ]);
      if (adjRes.ok) state.adminAdjustments = (await adjRes.json()).adjustments || [];
      if (invRes.ok) state.adminInvoices = (await invRes.json()).invoices || [];
      if (accRes.ok) state.adminAccess = await accRes.json();
      if (acctRes.ok) state.adminAccounts = (await acctRes.json()).accounts || [];
      if (orgRes.ok) state.adminOrgs = (await orgRes.json()).organizations || [];
      renderSuperadminAdjustments();
      renderSuperadminInvoices();
      renderSuperadminAccess();
      populateAdjustmentTargetPickers();
    } catch (err) {
      banner(`Failed to load superadmin data: ${err.message}`, "error");
    }
  }

  function populateAdjustmentTargetPickers() {
    const dl = el("sa-accounts-datalist");
    if (dl) {
      dl.innerHTML = state.adminAccounts.map((a) => `<option value="${esc(a.email)}">${esc(a.display_name ? `${a.display_name} (${a.email})` : a.email)}</option>`).join("");
    }
    const orgSel = el("adj-target-org");
    if (orgSel) {
      orgSel.innerHTML = state.adminOrgs.length
        ? state.adminOrgs.map((o) => `<option value="${esc(o.organization_id)}">${esc(o.name)} (${esc(o.slug)}) · ${esc(o.member_count)} member${o.member_count === 1 ? "" : "s"}</option>`).join("")
        : '<option value="">No organizations created yet</option>';
    }
  }

  function computeTermBaseListCents(planCode, seats, currency) {
    const cur = currency === "MVR" ? "MVR" : "USD";
    const defaults = {
      pro_monthly: { USD: 500, MVR: 7700, per_seat: false },
      pro_annual: { USD: 4800, MVR: 74000, per_seat: false },
      team_monthly: { USD: 800, MVR: 12300, per_seat: true },
      team_annual: { USD: 7800, MVR: 120000, per_seat: true },
    };
    const fromApi = state.plans.find((p) => p.plan_code === planCode);
    const meta = fromApi
      ? { price: fromApi.prices?.[cur] || 0, per_seat: Boolean(fromApi.per_seat) }
      : (defaults[planCode] ? { price: defaults[planCode][cur], per_seat: defaults[planCode].per_seat } : { price: 0, per_seat: false });
    const effSeats = meta.per_seat ? Math.max(1, seats) : 1;
    return meta.price * effSeats;
  }

  function updateAdjustmentPreview() {
    const targetType = el("adj-target-type")?.value || "account";
    el("adj-email-wrap")?.classList.toggle("is-hidden", targetType !== "account");
    el("adj-org-wrap")?.classList.toggle("is-hidden", targetType !== "org");

    const discType = el("adj-discount-type")?.value || "comp";
    el("adj-percent-wrap")?.classList.toggle("is-hidden", discType !== "percent");
    el("adj-fixed-wrap")?.classList.toggle("is-hidden", discType !== "fixed");

    const planCode = el("adj-plan")?.value || "team_annual";
    const seats = Math.max(1, parseInt(el("adj-seats")?.value, 10) || 1);
    const currency = el("adj-currency")?.value || "USD";
    const subCents = computeTermBaseListCents(planCode, seats, currency);

    let discCents = 0;
    let totalCents = subCents;
    if (discType === "comp") {
      discCents = subCents;
      totalCents = 0;
    } else if (discType === "percent") {
      const pct = Math.max(0, Math.min(100, parseFloat(el("adj-discount-percent")?.value) || 0));
      discCents = Math.round(subCents * (pct / 100));
      totalCents = Math.max(0, subCents - discCents);
    } else if (discType === "fixed") {
      totalCents = Math.round(Math.max(0, parseFloat(el("adj-fixed-price")?.value) || 0) * 100);
      discCents = Math.max(0, subCents - totalCents);
    }
    if (el("adj-prev-sub")) el("adj-prev-sub").textContent = formatCents(subCents, currency);
    if (el("adj-prev-disc")) el("adj-prev-disc").textContent = `-${formatCents(discCents, currency)}`;
    if (el("adj-prev-total")) el("adj-prev-total").textContent = formatCents(totalCents, currency);
  }

  function renderSuperadminAdjustments() {
    const tbody = el("sa-adjustments-tbody");
    if (el("sa-tab-adj-count")) el("sa-tab-adj-count").textContent = String(state.adminAdjustments.length);
    if (!tbody) return;
    tbody.innerHTML = "";
    if (!state.adminAdjustments.length) {
      tbody.innerHTML = '<tr><td colspan="7"><div class="empty-state"><h3>No plan adjustments yet</h3><p>Grant complimentary or discounted plans to specific accounts or organizations with automatic itemized bills.</p><button class="btn btn-primary btn-sm" type="button" id="empty-create-adj-btn">New plan adjustment</button></div></td></tr>';
      el("empty-create-adj-btn")?.addEventListener("click", () => { updateAdjustmentPreview(); openModal("modal-create-adjustment"); });
      return;
    }
    for (const adj of state.adminAdjustments) {
      const tr = document.createElement("tr");
      const targetMain = adj.target_type === "org" ? (adj.target_name || "Organization") : (adj.target_email || adj.target_name || "Account");
      const targetSub = adj.target_type === "org" ? "Organization" : (adj.target_account_id ? "Linked account" : "Pre-assigned email");
      const discText = adj.discount_type === "comp" ? "100% Comp" : (adj.discount_type === "percent" ? `${Math.round(adj.discount_percent || 0)}% Off` : "Custom Rate");
      tr.innerHTML = `
        <td><strong>${esc(targetMain)}</strong><div class="cell-muted mono" style="font-size:12px;">${esc(targetSub)}</div></td>
        <td>${esc(formatPlanNameTB(adj.plan_code))}${adj.seats > 1 ? ` ×${esc(adj.seats)}` : ""}</td>
        <td><span class="pill pill-accent mono">${esc(discText)}</span></td>
        <td class="mono"><strong>${esc(formatCents(adj.final_total_cents, adj.currency))}</strong><div class="cell-muted" style="font-size:12px;">List ${esc(formatCents(adj.subtotal_cents, adj.currency))}</div></td>
        <td class="cell-muted">${esc(adj.reason || "—")}</td>
        <td><span class="pill ${adj.active ? "pill-accent" : ""} mono">${adj.active ? "ACTIVE" : "REVOKED"}</span></td>
        <td class="cell-actions">${adj.active ? '<div class="inline-actions"><button class="btn btn-sm" data-sa-bill type="button">Issue bill</button><button class="btn btn-sm btn-danger" data-sa-rev type="button">Revoke</button></div>' : '<span class="cell-muted">—</span>'}</td>`;
      tr.querySelector("[data-sa-bill]")?.addEventListener("click", async () => {
        const res = await apiFetch(`/v2/admin/plan-adjustments/${encodeURIComponent(adj.id)}/generate-bill`, { method: "POST" });
        const data = await res.json().catch(() => ({}));
        if (!res.ok) { banner(data.detail || "Failed to generate bill.", "error"); return; }
        banner(`Generated itemized bill ${data.invoice?.invoice_number || ""}.`, "ok");
        await Promise.all([loadSuperadminData(), loadBilling()]);
        if (data.invoice) openInvoiceModal(data.invoice);
      });
      tr.querySelector("[data-sa-rev]")?.addEventListener("click", async () => {
        const res = await apiFetch(`/v2/admin/plan-adjustments/${encodeURIComponent(adj.id)}`, { method: "DELETE" });
        if (!res.ok) { banner("Failed to revoke plan adjustment.", "error"); return; }
        banner("Plan adjustment revoked.", "ok");
        await Promise.all([loadSuperadminData(), loadBilling()]);
      });
      tbody.appendChild(tr);
    }
  }

  function renderSuperadminInvoices() {
    const tbody = el("sa-invoices-tbody");
    if (el("sa-tab-inv-count")) el("sa-tab-inv-count").textContent = String(state.adminInvoices.length);
    if (!tbody) return;
    tbody.innerHTML = "";
    if (!state.adminInvoices.length) {
      tbody.innerHTML = '<tr><td colspan="8" class="cell-muted" style="text-align:center;padding:28px;">No bills generated yet.</td></tr>';
      return;
    }
    for (const inv of state.adminInvoices) {
      const tr = document.createElement("tr");
      const stUp = String(inv.status || "paid").toUpperCase();
      const stCls = stUp === "PAID" ? "pill pill-accent mono" : (stUp === "VOID" ? "pill pill-danger mono" : "pill pill-warn mono");
      const hasDisc = Number(inv.discount_cents || 0) > 0 || Boolean(inv.discount_label);
      tr.innerHTML = `
        <td class="mono"><strong>${esc(inv.invoice_number)}</strong></td>
        <td><div>${esc(inv.billed_to_email || inv.billed_to_name || "—")}</div><div class="cell-muted" style="font-size:12px;">${inv.target_type === "org" ? `Org · ${esc(inv.billed_to_name)}` : "Account"}</div></td>
        <td>${esc(inv.plan_name || formatPlanNameTB(inv.plan_code))}${inv.seats > 1 ? ` ×${esc(inv.seats)}` : ""}</td>
        <td class="mono cell-muted">${esc(formatCents(inv.subtotal_cents, inv.currency))}</td>
        <td>${hasDisc ? `<div class="mono" style="color:var(--p-accent);">-${esc(formatCents(inv.discount_cents, inv.currency))}</div><div class="cell-muted" style="font-size:12px;">${esc(inv.discount_label || `${Math.round(inv.discount_percent || 0)}% off`)}</div>` : '<span class="cell-muted">—</span>'}</td>
        <td class="mono"><strong>${esc(formatCents(inv.total_cents, inv.currency))}</strong></td>
        <td><span class="${stCls}">${esc(stUp)}</span></td>
        <td class="cell-actions"><div class="inline-actions"><button class="btn btn-sm" data-sa-view type="button">View</button>${stUp !== "VOID" ? '<button class="btn btn-sm btn-danger" data-sa-void type="button">Void</button>' : ""}</div></td>`;
      tr.querySelector("[data-sa-view]")?.addEventListener("click", () => openInvoiceModal(inv));
      tr.querySelector("[data-sa-void]")?.addEventListener("click", async () => {
        const res = await apiFetch(`/v2/admin/invoices/${encodeURIComponent(inv.id)}/void`, { method: "POST" });
        if (!res.ok) { banner("Failed to void invoice.", "error"); return; }
        banner(`Voided invoice ${inv.invoice_number}.`, "ok");
        await Promise.all([loadSuperadminData(), loadBilling()]);
      });
      tbody.appendChild(tr);
    }
  }

  function renderSuperadminAccess() {
    const s = state.adminAccess;
    if (!s) return;
    if (el("sa-profile-pill")) el("sa-profile-pill").textContent = s.profile || "saas";
    const envParts = [];
    if ((s.env_superadmin_domains || []).length) envParts.push(`Domains: ${s.env_superadmin_domains.join(", ")}`);
    if ((s.env_superadmin_emails || []).length) envParts.push(`Emails: ${s.env_superadmin_emails.join(", ")}`);
    if ((s.env_allowed_domains || []).length) envParts.push(`Allowed domains: ${s.env_allowed_domains.join(", ")}`);
    if (el("sa-env-baseline")) el("sa-env-baseline").textContent = envParts.length ? envParts.join(" · ") : "No environment-level overrides (using server defaults & bootstrap admin)";
    const effAdminParts = [
      ...(s.effective_superadmin_domains || []).map((d) => `*@${d}`),
      ...(s.effective_superadmin_emails || []),
    ];
    if (el("sa-effective-admins")) el("sa-effective-admins").textContent = effAdminParts.length ? effAdminParts.join(", ") : "Bootstrapped Server Admin accounts only";
    if (el("sa-effective-domains")) {
      el("sa-effective-domains").textContent = (s.effective_allowed_domains || []).length
        ? s.effective_allowed_domains.join(", ")
        : "Any email domain (unrestricted)";
    }
    if (el("sa-emails-input")) el("sa-emails-input").value = (s.superadmin_emails || []).join(", ");
    if (el("sa-domains-input")) el("sa-domains-input").value = (s.superadmin_domains || []).join(", ");
    if (el("sa-allowed-domains-input")) el("sa-allowed-domains-input").value = (s.allowed_domains || []).join(", ");

    const mailOn = Boolean(s.mail_enabled);
    const mailPill = el("sa-mail-pill");
    if (mailPill) {
      mailPill.textContent = mailOn ? (s.mail_driver || "ON").toUpperCase() : "NOT CONFIGURED";
      mailPill.className = mailOn ? "pill pill-accent mono" : "pill pill-warn mono";
    }
    if (el("sa-mail-status")) {
      const modeLabel = s.effective_email_login_mode === "magic_link" ? "Magic Link only" : (s.effective_email_login_mode === "both" ? "Password + Magic Link" : "Password only");
      el("sa-mail-status").textContent = mailOn
        ? `From ${s.mail_from_address || "configured sender"} · Active login mode: ${modeLabel}`
        : `Outbound email disabled · Active login mode: ${modeLabel} (configure MAIL_DRIVER + MAIL_FROM_ADDRESS first for Magic Links)`;
    }
    const modeSel = el("sa-email-login-mode-select");
    if (modeSel) {
      modeSel.value = s.effective_email_login_mode || "password";
      Array.from(modeSel.options).forEach((opt) => {
        if (opt.value === "magic_link" || opt.value === "both") opt.disabled = !mailOn;
      });
    }
    if (el("sa-mail-mode-hint")) {
      el("sa-mail-mode-hint").textContent = mailOn
        ? `Outbound email is active via ${s.mail_driver} (${s.mail_from_address}). Choose whether email sign-in uses Password, Magic Link, or both.`
        : "Outbound email is not configured on this server. Set MAIL_DRIVER=smtp or gmail-api and MAIL_FROM_ADDRESS before enabling Magic Link logins.";
    }
  }

  // ================= Account Security (Passkeys + TOTP MFA) =================
  let pendingMfaUri = "";
  let activeMfaActionMode = "";

  function b64uToArrayBuffer(b64u) {
    const pad = "=".repeat((4 - (b64u.length % 4)) % 4);
    const bin = atob((b64u + pad).replace(/-/g, "+").replace(/_/g, "/"));
    const arr = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) arr[i] = bin.charCodeAt(i);
    return arr.buffer;
  }

  function arrayBufferToB64u(buf) {
    const bytes = new Uint8Array(buf);
    let bin = "";
    for (let i = 0; i < bytes.length; i++) bin += String.fromCharCode(bytes[i]);
    return btoa(bin).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
  }

  async function loadSecurityData() {
    if (!state.session?.access_token) return;
    const res = await apiFetch("/v2/account/security");
    if (!res.ok) { banner("Failed to load security settings.", "error"); return; }
    state.security = await res.json();
    renderSecurityPane();
  }

  function renderSecurityPane() {
    const s = state.security;
    if (!s) return;
    if (el("sec-rpid-pill") && s.rp_id) el("sec-rpid-pill").textContent = s.rp_id;
    const mfa = s.mfa || { enabled: false, recovery_codes_remaining: 0 };
    const pill = el("sec-mfa-pill");
    if (pill) {
      pill.textContent = mfa.enabled ? "ENABLED" : "OFF";
      pill.className = mfa.enabled ? "pill pill-accent mono" : "pill mono";
    }
    if (el("sec-mfa-title")) {
      el("sec-mfa-title").textContent = mfa.enabled ? "Authenticator app MFA is active" : "Authenticator app not enabled";
    }
    if (el("sec-mfa-sub")) {
      el("sec-mfa-sub").textContent = mfa.enabled
        ? `Enabled ${mfa.enabled_at ? String(mfa.enabled_at).slice(0, 10) : ""} · ${mfa.recovery_codes_remaining || 0} unused recovery codes remaining.`
        : "Add TOTP 2FA and store 10 single-use recovery codes for emergency access.";
    }
    el("btn-mfa-begin")?.classList.toggle("is-hidden", Boolean(mfa.enabled));
    el("btn-mfa-regen")?.classList.toggle("is-hidden", !mfa.enabled);
    el("btn-mfa-disable")?.classList.toggle("is-hidden", !mfa.enabled);

    const tbody = el("sec-passkeys-tbody");
    if (!tbody) return;
    const list = Array.isArray(s.passkeys) ? s.passkeys : [];
    if (!list.length) {
      tbody.innerHTML = '<tr><td colspan="4" class="cell-muted" style="text-align:center;padding:24px;">No passkeys registered yet. Register your device above for passwordless sign-in.</td></tr>';
      return;
    }
    tbody.innerHTML = list.map((pk) => `<tr>
      <td><strong>${esc(pk.name || "Passkey")}</strong><div class="cell-muted mono" style="font-size:11.5px;">${esc((pk.transports || []).join(", ") || "WebAuthn")}</div></td>
      <td class="mono cell-muted">${esc(String(pk.created_at || "").slice(0, 16).replace("T", " "))}</td>
      <td class="mono cell-muted">${pk.last_used_at ? esc(String(pk.last_used_at).slice(0, 16).replace("T", " ")) : "Never"}</td>
      <td class="cell-actions"><button class="btn btn-sm btn-danger" data-del-pk="${esc(pk.id)}" data-del-pk-name="${esc(pk.name || "Passkey")}" type="button">Remove</button></td>
    </tr>`).join("");
    tbody.querySelectorAll("[data-del-pk]").forEach((btn) => btn.addEventListener("click", async () => {
      const res = await apiFetch(`/v2/account/passkeys/${encodeURIComponent(btn.dataset.delPk)}`, { method: "DELETE" });
      if (res.ok) { banner(`Removed passkey "${btn.dataset.delPkName}".`, "ok"); await loadSecurityData(); }
      else banner("Could not remove passkey.", "error");
    }));
  }

  function renderBillingPlans() {
    const grid = el("billing-plans-grid");
    if (!grid) return;
    grid.innerHTML = state.plans.map((p) => {
      const minor = p.prices?.[state.currency] || 0;
      const amt = state.currency === "MVR" ? `MVR ${(minor / 100).toFixed(2)}` : `$${(minor / 100).toFixed(2)}`;
      return `<div class="pricing-card">
        <div class="pricing-tier">${esc(p.name)}</div>
        <div class="pricing-price">
          <span class="amount">${amt}</span>
          <span class="period">/ ${esc(p.billing_cycle)}${p.per_seat ? " / seat" : ""}</span>
        </div>
        <button class="btn btn-primary" style="width:100%;" data-checkout-plan="${esc(p.plan_code)}" ${state.checkoutReady ? "" : "disabled"} type="button">${state.checkoutReady ? "Pay with Swipe" : "Swipe Pending"}</button>
      </div>`;
    }).join("");
    grid.querySelectorAll("[data-checkout-plan]").forEach((btn) => btn.addEventListener("click", async () => {
      const res = await apiFetch("/v2/billing/checkout", {
        method: "POST",
        body: JSON.stringify({ plan_code: btn.dataset.checkoutPlan, currency: state.currency, payment_type: "LINK", seats: 1 }),
      });
      const data = await res.json().catch(() => ({}));
      if (!res.ok) { banner(data.detail || "Checkout failed.", "error"); return; }
      if (data.comp_adjusted && data.invoice) {
        banner(`Complimentary adjusted plan active — Bill ${data.invoice.invoice_number} ($0.00) generated.`, "ok");
        await loadBilling();
        openInvoiceModal(data.invoice);
        return;
      }
      const box = el("billing-checkout-box");
      if (box) box.style.display = "block";
      const out = el("checkout-result");
      if (out) {
        out.innerHTML = `<span>Swipe payment created (<code>${esc(data.swipe_payment_id)}</code>).</span>${data.payment_url ? `<a class="btn btn-sm btn-primary" href="${esc(data.payment_url)}" target="_blank" rel="noopener noreferrer">Open Swipe Portal</a>` : ""}`;
      }
    }));
  }

  async function copyDesktopToken() {
    if (!state.session?.access_token) return;
    try {
      await navigator.clipboard.writeText(state.session.access_token);
      banner("Access token copied to clipboard for desktop app pairing.", "ok");
    } catch {
      banner("Could not access clipboard.", "error");
    }
  }

  async function doSignOut() {
    if (state.session?.refresh_token) {
      fetch(`${state.origin}/oauth/revoke`, {
        method: "POST",
        headers: { "Content-Type": "application/x-www-form-urlencoded" },
        body: new URLSearchParams({ token: state.session.refresh_token }).toString(),
      }).catch(() => {});
    }
    saveSession(null);
    updateSuperadminChrome(false);
    setAuthedUI(false);
    banner("Signed out cleanly.", "ok");
  }

  function bindAutoSlug(nameId, slugId) {
    const nameEl = el(nameId);
    const slugEl = el(slugId);
    if (!nameEl || !slugEl) return;
    let manual = false;
    slugEl.addEventListener("input", () => { manual = slugEl.value.trim().length > 0; });
    nameEl.addEventListener("input", () => { if (!manual) slugEl.value = slugify(nameEl.value); });
    nameEl.form?.addEventListener("reset", () => { manual = false; });
  }

  // ================= Boot & Event Wiring =================
  document.addEventListener("DOMContentLoaded", async () => {
    if (el("portal-origin")) el("portal-origin").value = state.origin;

    // Theme toggle & mobile drawer (portal.html is self-contained without marketing site.js)
    el("theme-toggle")?.addEventListener("click", () => {
      const next = document.documentElement.dataset.theme === "light" ? "dark" : "light";
      document.documentElement.dataset.theme = next;
      try { localStorage.setItem(STORAGE_THEME, next); } catch {}
    });
    el("sidebar-toggle")?.addEventListener("click", () => {
      setDrawerOpen(!el("portal-sidebar")?.classList.contains("drawer-open"));
    });
    el("nav-backdrop")?.addEventListener("click", () => setDrawerOpen(false));

    // Modals close & auto-slug
    document.querySelectorAll("[data-close-modal]").forEach((btn) => {
      btn.addEventListener("click", () => closeModal(btn.dataset.closeModal));
    });
    document.querySelectorAll("dialog.p-modal").forEach((dlg) => {
      dlg.addEventListener("click", (e) => { if (e.target === dlg) dlg.close(); });
    });
    bindAutoSlug("org-name", "org-slug");
    bindAutoSlug("team-name", "team-slug");

    // Workspace Switcher popovers
    const wsBtn = el("ws-switcher-btn");
    const topWsBtn = el("topbar-ws-btn");
    wsBtn?.addEventListener("click", (e) => {
      e.stopPropagation();
      if (el("ws-popover")?.classList.contains("open")) closeWorkspacePopover();
      else openWorkspacePopover(wsBtn);
    });
    topWsBtn?.addEventListener("click", (e) => {
      e.stopPropagation();
      if (el("ws-popover")?.classList.contains("open")) closeWorkspacePopover();
      else openWorkspacePopover(topWsBtn);
    });
    document.addEventListener("click", (e) => {
      const pop = el("ws-popover");
      if (pop && pop.classList.contains("open") && !pop.contains(e.target) && e.target !== wsBtn && e.target !== topWsBtn) {
        closeWorkspacePopover();
      }
    });
    document.addEventListener("keydown", (e) => {
      if (e.key === "Escape" && el("ws-popover")?.classList.contains("open")) closeWorkspacePopover();
    });

    // Navigation & Member underline tabs
    document.querySelectorAll(".portal-nav-btn").forEach((btn) => {
      btn.addEventListener("click", () => activatePane(btn.dataset.pane));
    });
    document.querySelectorAll("[data-jump-pane]").forEach((btn) => {
      btn.addEventListener("click", () => activatePane(btn.dataset.jumpPane));
    });
    document.querySelectorAll("[data-member-tab]").forEach((btn) => {
      btn.addEventListener("click", () => {
        state.activeMemberTab = btn.dataset.memberTab === "pending" ? "pending" : "active";
        document.querySelectorAll("[data-member-tab]").forEach((b) => b.classList.toggle("active", b.dataset.memberTab === state.activeMemberTab));
        el("members-active-wrap")?.classList.toggle("is-hidden", state.activeMemberTab !== "active");
        el("members-pending-wrap")?.classList.toggle("is-hidden", state.activeMemberTab !== "pending");
      });
    });

    // Auth & Topbar buttons
    el("btn-check-server")?.addEventListener("click", () => { saveOrigin(el("portal-origin").value); checkServerAndProviders(); });
    el("btn-use-cloud")?.addEventListener("click", () => { el("portal-origin").value = DEFAULT_API; saveOrigin(DEFAULT_API); checkServerAndProviders(); });
    el("btn-google-signin")?.addEventListener("click", () => startOAuth("google", el("signin-email").value.trim()));
    el("signin-form")?.addEventListener("submit", (e) => { e.preventDefault(); startOAuth("password", el("signin-email").value.trim()); });
    el("portal-refresh-btn")?.addEventListener("click", loadAll);
    el("portal-signout-btn")?.addEventListener("click", doSignOut);
    el("btn-copy-token")?.addEventListener("click", copyDesktopToken);
    el("btn-copy-account-id")?.addEventListener("click", async () => {
      const raw = el("ov-account-id")?.dataset.rawId || el("ov-account-id")?.textContent || "";
      if (!raw || raw === "—") return;
      try { await navigator.clipboard.writeText(raw.trim()); banner("Account ID copied to clipboard.", "ok"); }
      catch { banner("Could not copy Account ID.", "error"); }
    });

    // Modal Triggers
    el("btn-open-create-org-modal")?.addEventListener("click", () => openModal("modal-create-org"));
    el("btn-open-create-team-modal")?.addEventListener("click", () => openCreateTeamModal());
    el("btn-open-invite-modal")?.addEventListener("click", () => openInviteModal());
    el("btn-open-link-server-modal")?.addEventListener("click", () => openModal("modal-link-server"));

    el("link-server-form")?.addEventListener("submit", async (e) => {
      e.preventDefault();
      const origin = (el("link-server-origin")?.value || "").trim();
      const label = (el("link-server-label")?.value || "").trim();
      const includePersonal = Boolean(el("link-server-personal")?.checked);
      const res = await apiFetch("/v2/account/linked-servers", {
        method: "POST",
        body: JSON.stringify({ origin, label, include_personal_vault: includePersonal }),
      });
      const data = await res.json().catch(() => ({}));
      if (!res.ok) { banner(data.detail || "Could not save self-hosted server.", "error"); return; }
      e.target.reset();
      closeModal("modal-link-server");
      banner(`Connected server "${data.label}" saved to your account.`, "ok");
      await loadLinkedServers();
    });

    // Modal Form Submissions
    el("create-org-form")?.addEventListener("submit", async (e) => {
      e.preventDefault();
      const name = el("org-name").value.trim();
      const slug = (el("org-slug").value.trim() || slugify(name)).toLowerCase();
      const res = await apiFetch("/v2/orgs", { method: "POST", body: JSON.stringify({ name, slug }) });
      const data = await res.json().catch(() => ({}));
      if (!res.ok) { banner(data.detail || "Failed to create organization.", "error"); return; }
      e.target.reset();
      closeModal("modal-create-org");
      banner(`Created organization "${data.name}".`, "ok");
      saveWorkspace({ kind: "org", id: data.id });
      await loadAll();
      activatePane("members");
    });

    el("create-team-form")?.addEventListener("submit", async (e) => {
      e.preventDefault();
      const oId = activeOrgId();
      if (!oId) return;
      const name = el("team-name").value.trim();
      const slug = (el("team-slug").value.trim() || slugify(name)).toLowerCase();
      const body = { name, slug };
      const parent = el("team-parent")?.value;
      if (parent) body.parent_team_id = parent;
      const res = await apiFetch(`/v2/orgs/${encodeURIComponent(oId)}/teams`, { method: "POST", body: JSON.stringify(body) });
      const data = await res.json().catch(() => ({}));
      if (!res.ok) { banner(data.detail || "Failed to create team.", "error"); return; }
      e.target.reset();
      closeModal("modal-create-team");
      banner(`Created nested team "${data.name}".`, "ok");
      await Promise.all([fetchOrgDetail(oId), loadSync()]);
      updateWorkspaceChrome();
      renderTeamsPane();
      renderSyncScopes();
    });

    el("invite-form")?.addEventListener("submit", async (e) => {
      e.preventDefault();
      const oId = activeOrgId();
      if (!oId) return;
      const body = { email: el("invite-email").value.trim(), role: el("invite-role").value };
      const team = el("invite-team")?.value;
      if (team) body.team_id = team;
      const res = await apiFetch(`/v2/orgs/${encodeURIComponent(oId)}/invitations`, { method: "POST", body: JSON.stringify(body) });
      const data = await res.json().catch(() => ({}));
      if (!res.ok) { banner(data.detail || "Failed to send invite.", "error"); return; }
      e.target.reset();
      closeModal("modal-invite-member");
      banner(`Invitation sent to ${data.email}.`, "ok");
      await fetchOrgDetail(oId);
      renderMembersPane();
    });

    el("btn-audit-refresh")?.addEventListener("click", () => loadAudit(false));
    el("btn-audit-csv")?.addEventListener("click", () => loadAudit(true));
    el("btn-refresh-invoices")?.addEventListener("click", () => loadBilling());
    el("btn-print-invoice")?.addEventListener("click", () => window.print());
    el("btn-sa-refresh")?.addEventListener("click", () => loadSuperadminData());
    el("btn-open-adjustment-modal")?.addEventListener("click", () => {
      populateAdjustmentTargetPickers();
      updateAdjustmentPreview();
      openModal("modal-create-adjustment");
    });

    document.querySelectorAll("[data-sa-tab]").forEach((btn) => {
      btn.addEventListener("click", () => {
        state.activeSuperadminTab = btn.dataset.saTab || "adjustments";
        document.querySelectorAll("[data-sa-tab]").forEach((b) => b.classList.toggle("active", b.dataset.saTab === state.activeSuperadminTab));
        el("sa-panel-adjustments")?.classList.toggle("is-hidden", state.activeSuperadminTab !== "adjustments");
        el("sa-panel-invoices")?.classList.toggle("is-hidden", state.activeSuperadminTab !== "invoices");
        el("sa-panel-access")?.classList.toggle("is-hidden", state.activeSuperadminTab !== "access");
      });
    });

    ["adj-target-type", "adj-plan", "adj-seats", "adj-discount-type", "adj-discount-percent", "adj-fixed-price", "adj-currency"].forEach((id) => {
      el(id)?.addEventListener("input", updateAdjustmentPreview);
      el(id)?.addEventListener("change", updateAdjustmentPreview);
    });

    el("create-adjustment-form")?.addEventListener("submit", async (e) => {
      e.preventDefault();
      const targetType = el("adj-target-type")?.value || "account";
      const planCode = el("adj-plan")?.value || "team_annual";
      const seats = Math.max(1, parseInt(el("adj-seats")?.value, 10) || 1);
      const discountType = el("adj-discount-type")?.value || "comp";
      const currency = el("adj-currency")?.value || "USD";
      const reason = (el("adj-reason")?.value || "").trim();
      const generateBill = Boolean(el("adj-generate-bill")?.checked);

      const payload = {
        target_type: targetType,
        plan_code: planCode,
        seats,
        discount_type: discountType,
        currency,
        reason,
        generate_bill: generateBill,
      };
      if (targetType === "account") payload.target_email = (el("adj-target-email")?.value || "").trim();
      else payload.target_org_id = el("adj-target-org")?.value || "";
      if (discountType === "percent") payload.discount_percent = parseFloat(el("adj-discount-percent")?.value) || 0;
      else if (discountType === "fixed") payload.fixed_price_cents = Math.round((parseFloat(el("adj-fixed-price")?.value) || 0) * 100);

      const res = await apiFetch("/v2/admin/plan-adjustments", { method: "POST", body: JSON.stringify(payload) });
      const data = await res.json().catch(() => ({}));
      if (!res.ok) { banner(data.detail || "Failed to save plan adjustment.", "error"); return; }
      e.target.reset();
      closeModal("modal-create-adjustment");
      banner(`Plan adjustment saved.${data.invoice ? ` Bill ${data.invoice.invoice_number} generated.` : ""}`, "ok");
      await Promise.all([loadSuperadminData(), loadBilling()]);
      if (data.invoice) openInvoiceModal(data.invoice);
    });

    el("sa-access-form")?.addEventListener("submit", async (e) => {
      e.preventDefault();
      const res = await apiFetch("/v2/admin/access", {
        method: "PUT",
        body: JSON.stringify({
          superadmin_emails: parseListInput(el("sa-emails-input")?.value),
          superadmin_domains: parseListInput(el("sa-domains-input")?.value),
          allowed_domains: parseListInput(el("sa-allowed-domains-input")?.value),
          email_login_mode: el("sa-email-login-mode-select")?.value || "password",
        }),
      });
      const data = await res.json().catch(() => ({}));
      if (!res.ok) { banner(data.detail || "Failed to save access policy.", "error"); return; }
      state.adminAccess = data;
      renderSuperadminAccess();
      banner("Server access & mail login policy saved.", "ok");
    });

    // Security pane handlers (Passkeys + TOTP MFA)
    el("btn-sec-refresh")?.addEventListener("click", () => loadSecurityData());
    el("passkey-register-form")?.addEventListener("submit", async (e) => {
      e.preventDefault();
      if (!window.PublicKeyCredential || !navigator.credentials) {
        banner("WebAuthn Passkeys are not supported in this browser.", "error");
        return;
      }
      const nameInput = el("passkey-name-input");
      const submitBtn = el("btn-register-passkey");
      if (submitBtn) submitBtn.disabled = true;
      try {
        const bRes = await apiFetch("/v2/account/passkeys/begin", { method: "POST" });
        const beginData = await bRes.json().catch(() => ({}));
        if (!bRes.ok) throw new Error(beginData.detail || "Could not begin passkey registration.");
        const pk = beginData.publicKey;
        pk.challenge = b64uToArrayBuffer(pk.challenge);
        pk.user.id = b64uToArrayBuffer(pk.user.id);
        if (Array.isArray(pk.excludeCredentials)) {
          pk.excludeCredentials = pk.excludeCredentials.map((c) => ({ ...c, id: b64uToArrayBuffer(c.id) }));
        }
        const cred = await navigator.credentials.create({ publicKey: pk });
        if (!cred) throw new Error("Passkey registration was cancelled.");
        const transports = typeof cred.response.getTransports === "function" ? cred.response.getTransports() : [];
        const label = (nameInput?.value || "").trim() || "Passkey";
        const fRes = await apiFetch("/v2/account/passkeys/finish", {
          method: "POST",
          body: JSON.stringify({
            challenge_id: beginData.challenge_id,
            name: label,
            id: cred.id,
            rawId: arrayBufferToB64u(cred.rawId),
            response: {
              clientDataJSON: arrayBufferToB64u(cred.response.clientDataJSON),
              attestationObject: arrayBufferToB64u(cred.response.attestationObject),
              transports,
            },
          }),
        });
        const finData = await fRes.json().catch(() => ({}));
        if (!fRes.ok) throw new Error(finData.detail || "Passkey verification failed.");
        if (nameInput) nameInput.value = "";
        banner(`Passkey "${label}" registered.`, "ok");
        await loadSecurityData();
      } catch (err) {
        banner(err?.name === "NotAllowedError" ? "Passkey registration was cancelled." : `Passkey registration failed: ${err.message}`, "error");
      } finally {
        if (submitBtn) submitBtn.disabled = false;
      }
    });

    el("btn-mfa-begin")?.addEventListener("click", async () => {
      const res = await apiFetch("/v2/account/mfa/totp/setup", { method: "POST" });
      const data = await res.json().catch(() => ({}));
      if (!res.ok) { banner(data.detail || "Could not start MFA setup.", "error"); return; }
      pendingMfaUri = data.otpauth_uri || "";
      if (el("sec-mfa-secret")) el("sec-mfa-secret").textContent = data.secret || "";
      el("sec-mfa-setup-box")?.classList.remove("is-hidden");
      el("sec-recovery-codes-box")?.classList.add("is-hidden");
      el("sec-mfa-confirm-code")?.focus();
    });
    el("btn-mfa-cancel-setup")?.addEventListener("click", () => el("sec-mfa-setup-box")?.classList.add("is-hidden"));
    el("btn-copy-mfa-secret")?.addEventListener("click", async () => {
      const s = el("sec-mfa-secret")?.textContent?.trim();
      if (s) { await navigator.clipboard.writeText(s).catch(() => {}); banner("TOTP secret copied.", "ok"); }
    });
    el("btn-copy-mfa-uri")?.addEventListener("click", async () => {
      if (pendingMfaUri) { await navigator.clipboard.writeText(pendingMfaUri).catch(() => {}); banner("otpauth:// URI copied.", "ok"); }
    });
    el("mfa-confirm-form")?.addEventListener("submit", async (e) => {
      e.preventDefault();
      const code = (el("sec-mfa-confirm-code")?.value || "").trim();
      const res = await apiFetch("/v2/account/mfa/totp/confirm", { method: "POST", body: JSON.stringify({ code }) });
      const data = await res.json().catch(() => ({}));
      if (!res.ok) { banner(data.detail || "Invalid 6-digit authenticator code.", "error"); return; }
      el("sec-mfa-setup-box")?.classList.add("is-hidden");
      if (el("sec-mfa-confirm-code")) el("sec-mfa-confirm-code").value = "";
      if (Array.isArray(data.recovery_codes) && data.recovery_codes.length) {
        if (el("sec-recovery-codes-pre")) el("sec-recovery-codes-pre").textContent = data.recovery_codes.join("\n");
        el("sec-recovery-codes-box")?.classList.remove("is-hidden");
      }
      banner("Authenticator app MFA enabled! Save your recovery codes now.", "ok");
      await loadSecurityData();
    });
    el("btn-mfa-regen")?.addEventListener("click", () => {
      activeMfaActionMode = "regen";
      if (el("sec-mfa-action-label")) el("sec-mfa-action-label").textContent = "Enter 6-digit authenticator code to regenerate recovery codes";
      if (el("btn-mfa-action-submit")) el("btn-mfa-action-submit").textContent = "Regenerate codes";
      el("sec-mfa-action-box")?.classList.remove("is-hidden");
      el("sec-mfa-action-code")?.focus();
    });
    el("btn-mfa-disable")?.addEventListener("click", () => {
      activeMfaActionMode = "disable";
      if (el("sec-mfa-action-label")) el("sec-mfa-action-label").textContent = "Enter authenticator or recovery code to disable MFA";
      if (el("btn-mfa-action-submit")) el("btn-mfa-action-submit").textContent = "Disable MFA";
      el("sec-mfa-action-box")?.classList.remove("is-hidden");
      el("sec-mfa-action-code")?.focus();
    });
    el("btn-mfa-action-cancel")?.addEventListener("click", () => {
      activeMfaActionMode = "";
      el("sec-mfa-action-box")?.classList.add("is-hidden");
    });
    el("mfa-action-form")?.addEventListener("submit", async (e) => {
      e.preventDefault();
      const code = (el("sec-mfa-action-code")?.value || "").trim();
      const endpoint = activeMfaActionMode === "regen" ? "/v2/account/mfa/recovery-codes/regenerate" : "/v2/account/mfa/totp/disable";
      const res = await apiFetch(endpoint, { method: "POST", body: JSON.stringify({ code }) });
      const data = await res.json().catch(() => ({}));
      if (!res.ok) { banner(data.detail || "Invalid authenticator or recovery code.", "error"); return; }
      if (activeMfaActionMode === "regen") {
        if (el("sec-recovery-codes-pre")) el("sec-recovery-codes-pre").textContent = (data.recovery_codes || []).join("\n");
        el("sec-recovery-codes-box")?.classList.remove("is-hidden");
        banner("Generated 10 fresh recovery codes. Previous codes are invalidated.", "ok");
      } else {
        el("sec-recovery-codes-box")?.classList.add("is-hidden");
        banner("Authenticator app MFA disabled.", "ok");
      }
      if (el("sec-mfa-action-code")) el("sec-mfa-action-code").value = "";
      el("sec-mfa-action-box")?.classList.add("is-hidden");
      await loadSecurityData();
    });
    el("btn-copy-recovery-codes")?.addEventListener("click", async () => {
      const txt = el("sec-recovery-codes-pre")?.textContent?.trim();
      if (txt) { await navigator.clipboard.writeText(txt).catch(() => {}); banner("Recovery codes copied to clipboard.", "ok"); }
    });

    document.querySelectorAll("[data-bill-cur]").forEach((b) => b.addEventListener("click", () => {
      state.currency = b.dataset.billCur;
      document.querySelectorAll("[data-bill-cur]").forEach((x) => x.classList.toggle("active", x === b));
      renderBillingPlans();
    }));

    // Command Palette (Cmd+K / Ctrl+K) with Workspace Switching
    (function initCmdK() {
      const backdrop = el("portal-cmdk");
      const input = el("portal-cmdk-input");
      const list = el("portal-cmdk-list");
      const trigger = el("portal-cmdk-btn");
      if (!backdrop || !input || !list) return;

      function buildActions() {
        const items = [
          { label: "Switch to Personal account", hint: "Workspace", run: () => selectWorkspace({ kind: "personal" }) },
        ];
        for (const org of state.orgs) {
          items.push({ label: `Switch to ${org.name}`, hint: `Org · ${org.caller_role}`, run: () => selectWorkspace({ kind: "org", id: org.id }) });
          const det = state.orgDetailsById[org.id];
          for (const tm of (det && det.teams) || []) {
            items.push({ label: `Switch to ${org.name} / ${tm.name}`, hint: "Nested team", run: () => selectWorkspace({ kind: "team", orgId: org.id, id: tm.id }) });
          }
        }
        items.push(
          { label: "Create organization", hint: "New org", run: () => openModal("modal-create-org") },
          { label: "Overview", hint: "Page", run: () => activatePane("overview") },
          { label: "Sync Vaults", hint: "Suite tb1", run: () => activatePane("sync") },
          { label: "Security", hint: "Passkeys & TOTP MFA", run: () => activatePane("security") },
          { label: "Plan & Billing", hint: "Swipe USD/MVR", run: () => activatePane("billing") },
          { label: "Self-Host Setup", hint: "OIDC discovery", run: () => activatePane("selfhost") },
          ...(state.isSuperadmin ? [{ label: "Superadmin", hint: "Adjusted plans, bills & domains", run: () => activatePane("superadmin") }] : []),
          { label: "Copy Desktop Token", hint: "Pair desktop app", run: copyDesktopToken },
          { label: "Refresh Data", hint: "Sync now", run: loadAll },
          { label: "Toggle Dark / Light Theme", hint: "Appearance", run: () => el("theme-toggle")?.click() },
          { label: "Sign Out", hint: "Revoke session", run: doSignOut },
        );
        return items;
      }

      let activeIdx = 0;
      let filtered = [];
      function render() {
        const all = buildActions();
        const q = (input.value || "").trim().toLowerCase();
        filtered = q ? all.filter((a) => (a.label + " " + a.hint).toLowerCase().includes(q)) : all;
        if (activeIdx >= filtered.length) activeIdx = 0;
        list.innerHTML = filtered.length
          ? filtered.map((a, idx) => `<button type="button" class="cmdk-item${idx === activeIdx ? " active" : ""}" data-cmdk-idx="${idx}"><span>${esc(a.label)}</span><span class="cmdk-hint">${esc(a.hint)}</span></button>`).join("")
          : '<div style="padding:14px 12px;font-size:13px;color:var(--p-muted);">No matching commands.</div>';
        list.querySelectorAll("[data-cmdk-idx]").forEach((btn) => {
          btn.addEventListener("click", () => { const fn = filtered[Number(btn.dataset.cmdkIdx)]?.run; close(); fn?.(); });
        });
      }
      function open() {
        if (!state.session?.access_token) return;
        closeWorkspacePopover();
        backdrop.classList.add("open");
        input.value = "";
        activeIdx = 0;
        render();
        setTimeout(() => input.focus(), 10);
      }
      function close() { backdrop.classList.remove("open"); }
      trigger?.addEventListener("click", open);
      backdrop.addEventListener("click", (e) => { if (e.target === backdrop) close(); });
      input.addEventListener("input", () => { activeIdx = 0; render(); });
      input.addEventListener("keydown", (e) => {
        if (e.key === "ArrowDown") { e.preventDefault(); activeIdx = (activeIdx + 1) % Math.max(1, filtered.length); render(); }
        else if (e.key === "ArrowUp") { e.preventDefault(); activeIdx = (activeIdx - 1 + Math.max(1, filtered.length)) % Math.max(1, filtered.length); render(); }
        else if (e.key === "Enter" && filtered[activeIdx]) { e.preventDefault(); const fn = filtered[activeIdx].run; close(); fn(); }
        else if (e.key === "Escape") close();
      });
      document.addEventListener("keydown", (e) => {
        if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k" && state.session?.access_token) {
          e.preventDefault();
          if (backdrop.classList.contains("open")) close(); else open();
        } else if (e.key === "Escape" && backdrop.classList.contains("open")) {
          close();
        }
      });
    })();

    // Cross-tab sync
    window.addEventListener("storage", (ev) => {
      if (ev.key === STORAGE_SESSION) {
        state.session = loadSession();
        if (!state.session?.access_token) {
          setAuthedUI(false);
          banner("Signed out in another tab.", "ok");
        } else {
          preHydrateFromCache();
          loadAll();
        }
      }
    });

    // Zero-flash boot
    const hasCallback = new URLSearchParams(location.search).has("code") || new URLSearchParams(location.search).has("error");
    if (!hasCallback) preHydrateFromCache();
    await maybeHandleCallback();
    if (hasCallback) preHydrateFromCache();
    await Promise.all([checkServerAndProviders(), loadAll()]);
    document.documentElement.classList.remove("portal-booting");
    if (location.hash === "#teams" || location.hash === "#orgs") {
      activatePane("teams", false);
    }
  });
})();
