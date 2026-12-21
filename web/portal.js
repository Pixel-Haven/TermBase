// TermBase Account, Organization, Nested Team & Vault Portal (OAuth2 PKCE S256 + Google Sign-In)
(function () {
  "use strict";

  const DEFAULT_API = "https://api.termbase.app";
  const STORAGE_ORIGIN = "tb_api_origin";
  const STORAGE_SESSION = "tb_portal_session";
  const STORAGE_PROFILE_CACHE = "tb_portal_profile_cache";
  const STORAGE_PROVIDERS_CACHE = "tb_providers_cache";
  const STORAGE_ACTIVE_PANE = "tb_portal_active_pane";
  const STORAGE_PKCE = "tb_pkce_tx";
  const AUTH_HINT_COOKIE = "tb_authed";

  const PANE_TITLES = {
    overview: "Overview",
    devices: "Connected Devices",
    sync: "Encrypted Sync Vaults",
    orgs: "Orgs & Teams",
    audit: "Compliance Audit Logs",
    billing: "Plan & Swipe Billing",
    selfhost: "Self-Host Setup",
  };

  const CAPABILITY_META = {
    ai_free_relay_enabled: { title: "Cloudflare AI Relay", desc: "Daily free AI shell synthesis quota", color: "violet" },
    billing_enabled: { title: "Swipe Billing", desc: "USD & MVR Pro/Team subscriptions", color: "emerald" },
    donations_enabled: { title: "Open-Source Donations", desc: "Account-free Swipe supporter gifts", color: "amber" },
    google_oauth_enabled: { title: "Google Sign-In", desc: "One-click Google OIDC authentication", color: "blue" },
    oidc_sso_enabled: { title: "Enterprise OIDC SSO", desc: "Custom identity provider federation", color: "violet" },
    ota_updates_enabled: { title: "Signed OTA Updates", desc: "Ed25519-verified desktop updates", color: "emerald" },
  };

  const state = {
    origin: loadOrigin(),
    session: loadSession(),
    me: null,
    orgs: [],
    activeOrg: null,
    currency: "USD",
    plans: [],
    checkoutReady: false,
  };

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
      }));
    } catch {}
  }
  function computeInitials(email, displayName) {
    const src = (displayName || email || "T").trim();
    const parts = src.split(/[\s@._-]+/).filter(Boolean);
    if (parts.length >= 2) return (parts[0][0] + parts[1][0]).toUpperCase();
    return src.slice(0, 2).toUpperCase() || "T";
  }
  function syncIdentityChrome(email, displayName, profile) {
    const initials = computeInitials(email, displayName);
    ["portal-topbar-avatar", "portal-sidebar-avatar", "portal-hero-avatar"].forEach((id) => {
      const node = el(id);
      if (node) node.textContent = initials;
    });
    const se = el("portal-sidebar-email");
    if (se) se.textContent = displayName || email || "TermBase Account";
    const senv = el("portal-sidebar-env");
    if (senv) senv.textContent = profile === "selfhosted" ? "Self-Hosted Server" : "TermBase Cloud";
  }
  function setSyncing(syncing) {
    document.documentElement.classList.toggle("portal-syncing", Boolean(syncing));
  }
  function activatePane(name, persist = true) {
    const target = el(`pane-${name}`) ? name : "overview";
    document.querySelectorAll(".portal-nav-btn").forEach((b) => b.classList.toggle("active", b.dataset.pane === target));
    document.querySelectorAll(".portal-pane").forEach((p) => p.classList.toggle("active", p.id === `pane-${target}`));
    const crumb = el("portal-breadcrumb-label");
    if (crumb) crumb.textContent = PANE_TITLES[target] || "Overview";
    if (target === "audit") loadAudit(false);
    if (persist) {
      try { sessionStorage.setItem(STORAGE_ACTIVE_PANE, target); } catch {}
    }
    el("portal-sidebar")?.classList.remove("open");
  }

  function el(id) { return document.getElementById(id); }
  function banner(msg, kind) {
    const b = el("portal-banner");
    if (!b) return;
    b.textContent = msg;
    b.className = "alert-banner " + (kind === "error" ? "alert-err" : "alert-ok");
    b.style.display = "block";
  }
  function clearBanner() {
    const b = el("portal-banner");
    if (b) { b.style.display = "none"; b.textContent = ""; }
  }
  function esc(s) {
    return String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
  }

  function randomB64URL(bytesLen) {
    const arr = new Uint8Array(bytesLen);
    crypto.getRandomValues(arr);
    return btoa(String.fromCharCode(...arr)).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
  }
  async function pkceChallenge(verifier) {
    const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(verifier));
    return btoa(String.fromCharCode(...new Uint8Array(digest))).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
  }
  function redirectURI() {
    return location.origin + location.pathname;
  }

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
      const tok = await resp.json();
      saveSession(tok);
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
    if (err) {
      banner(q.get("error_description") || `Sign-in error: ${err}`, "error");
      return true;
    }
    const rawTx = sessionStorage.getItem(STORAGE_PKCE);
    sessionStorage.removeItem(STORAGE_PKCE);
    if (!rawTx) {
      banner("Sign-in session expired. Please try again.", "error");
      return true;
    }
    const tx = JSON.parse(rawTx);
    if (tx.state !== returnedState) {
      banner("OAuth state mismatch. Sign-in aborted.", "error");
      return true;
    }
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
    if (pill) { pill.textContent = "Checking…"; pill.className = "badge badge-neutral mono"; }
    try {
      const [hz, prov] = await Promise.all([
        fetch(`${state.origin}/healthz`),
        fetch(`${state.origin}/v2/auth/providers`).catch(() => null),
      ]);
      if (!hz.ok) throw new Error(`HTTP ${hz.status}`);
      const h = await hz.json();
      if (pill) { pill.textContent = `OK · ${h.profile}`; pill.className = "badge mono"; }
      const googleOn = Boolean(prov && prov.ok && (await prov.json()).google);
      document.documentElement.classList.toggle("portal-google-ready", googleOn);
      try { localStorage.setItem(STORAGE_PROVIDERS_CACHE, JSON.stringify({ origin: state.origin, google: googleOn })); } catch {}
    } catch {
      if (pill) { pill.textContent = "Unreachable"; pill.className = "badge badge-danger mono"; }
      document.documentElement.classList.remove("portal-google-ready");
    }
  }

  function setAuthedUI(authed) {
    document.documentElement.classList.remove("portal-booting");
    document.documentElement.classList.toggle("portal-authed", authed);
    document.body.classList.toggle("portal-authed", authed);
    document.title = authed ? "Account Portal — TermBase" : "Sign In — TermBase";
    if (!authed) syncIdentityChrome("", "", "");
  }

  function preHydrateFromCache() {
    if (!state.session?.access_token) return false;
    setAuthedUI(true);
    setAuthHintCookie(true);
    const cached = loadCachedProfile();
    if (cached) {
      el("portal-user-pill").textContent = cached.email;
      el("portal-profile-badge").textContent = cached.profile === "selfhosted" ? "Self-Hosted" : "Cloud";
      el("ov-email").textContent = cached.display_name ? `${cached.display_name} (${cached.email})` : cached.email;
      const accEl = el("ov-account-id");
      if (accEl && cached.account_id) { accEl.textContent = cached.account_id; accEl.dataset.rawId = cached.account_id; }
      el("ov-profile").textContent = cached.profile === "selfhosted" ? "Self-Hosted" : "TermBase Cloud";
      el("ov-server-url").textContent = state.origin;
      syncIdentityChrome(cached.email, cached.display_name, cached.profile);
    }
    const hashPane = (location.hash || "").replace(/^#/, "").toLowerCase();
    const savedPane = (() => { try { return sessionStorage.getItem(STORAGE_ACTIVE_PANE); } catch { return null; } })();
    const initial = (hashPane === "teams" || hashPane === "orgs")
      ? "orgs"
      : (hashPane && el(`pane-${hashPane}`) ? hashPane : (savedPane || "overview"));
    activatePane(initial, false);
    return true;
  }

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
      const profLabel = prof === "selfhosted" ? "Self-Hosted" : "TermBase Cloud";
      el("portal-user-pill").textContent = state.me.email;
      el("portal-profile-badge").textContent = prof === "selfhosted" ? "Self-Hosted" : "Cloud";
      el("ov-email").textContent = state.me.display_name ? `${state.me.display_name} (${state.me.email})` : state.me.email;
      const accEl = el("ov-account-id");
      accEl.textContent = state.me.account_id;
      accEl.dataset.rawId = state.me.account_id;
      el("ov-profile").textContent = profLabel;
      el("ov-server-url").textContent = state.origin;
      syncIdentityChrome(state.me.email, state.me.display_name, prof);

      const featEl = el("ov-features");
      featEl.innerHTML = Object.entries(state.me.capabilities || {}).filter(([k]) => k !== "profile").map(([k, v]) => {
        const meta = CAPABILITY_META[k] || { title: k.replace(/_/g, " "), desc: k, color: "emerald" };
        const iconStyle = v ? "" : 'style="background:var(--tb-hover);color:var(--tb-muted);border-color:var(--tb-border);"';
        const svg = v
          ? '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="20 6 9 17 4 12"/></svg>'
          : '<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="12" cy="12" r="9"/><line x1="8" y1="12" x2="16" y2="12"/></svg>';
        return `<div class="portal-feature-card">
          <div class="portal-feature-left">
            <span class="portal-tile-icon sm ${v ? meta.color : ""}" style="width:28px;height:28px;" ${iconStyle}>${svg}</span>
            <div style="min-width:0;">
              <div class="portal-feature-name">${esc(meta.title)}</div>
              <div class="portal-feature-desc">${esc(meta.desc)}</div>
            </div>
          </div>
          <span class="portal-status-pill ${v ? "on" : "off"}"><span class="portal-status-dot"></span><span>${v ? "Active" : "Off"}</span></span>
        </div>`;
      }).join("");

      await Promise.all([loadJWKS(), loadDevices(), loadSync(), loadOrgs(), loadIncomingInvitations(), loadDiscovery(), loadBilling()]);
    } finally {
      setSyncing(false);
    }
  }

  async function loadJWKS() {
    const r = await apiFetch("/v2/entitlement-keys");
    if (!r.ok) return;
    const j = await r.json();
    el("ov-jwks-count").textContent = `${(j.keys || []).length} Ed25519 key`;
    el("ov-jwks-kid").textContent = j.keys?.[0]?.kid || "—";
  }

  async function loadDevices() {
    const r = await apiFetch("/v2/devices");
    if (!r.ok) return;
    const d = (await r.json()).devices || [];
    el("nav-device-count").textContent = String(d.length);
    el("devices-count-label").textContent = String(d.length);
    if (el("kpi-devices")) el("kpi-devices").textContent = String(d.length);
    const tb = el("devices-tbody");
    if (!d.length) { tb.innerHTML = '<tr><td colspan="6" class="null">No devices registered yet. Sign in from macOS, Linux, or Windows to link this account.</td></tr>'; return; }
    tb.innerHTML = d.map((dev) => `<tr>
      <td><strong>${esc(dev.name)}</strong></td>
      <td class="mono">${esc(dev.platform)}</td>
      <td class="mono">${esc(dev.os_version)} · v${esc(dev.app_version)}</td>
      <td><span class="badge ${dev.revoked_at ? "badge-danger" : ""} mono">${dev.revoked_at ? "REVOKED" : "ACTIVE"}</span></td>
      <td class="mono">${esc((dev.last_seen_at || "").slice(0, 19).replace("T", " "))}</td>
      <td>${dev.revoked_at ? "—" : `<button class="btn btn-sm btn-danger" data-revoke-dev="${esc(dev.id)}" type="button">Revoke</button>`}</td>
    </tr>`).join("");
    tb.querySelectorAll("[data-revoke-dev]").forEach((btn) => {
      btn.addEventListener("click", async () => {
        const res = await apiFetch(`/v2/devices/${encodeURIComponent(btn.dataset.revokeDev)}`, { method: "DELETE" });
        if (res.ok) { banner("Device revoked.", "ok"); loadDevices(); }
      });
    });
  }

  async function loadSync() {
    const r = await apiFetch("/v2/sync/scopes");
    if (!r.ok) return;
    el("sync-etag-badge").textContent = r.headers.get("ETag") || "ETag";
    const scopes = (await r.json()).scopes || [];
    el("nav-scope-count").textContent = String(scopes.length);
    if (el("kpi-scopes")) el("kpi-scopes").textContent = String(scopes.length);
    el("sync-tbody").innerHTML = scopes.length ? scopes.map((s) => `<tr>
      <td class="mono"><strong>${esc(s.scope)}</strong></td>
      <td class="mono">${esc(s.role)}</td>
      <td class="mono">${esc(s.epoch)}</td>
      <td class="mono">${esc(s.head_revision)}</td>
      <td><span class="badge ${s.vault_key_rotation_required ? "badge-warn" : "badge-neutral"} mono">${s.vault_key_rotation_required ? "ROTATE KEY" : "CURRENT"}</span></td>
    </tr>`).join("") : '<tr><td colspan="5" class="null">No sync scopes found.</td></tr>';
  }

  async function loadIncomingInvitations() {
    const r = await apiFetch("/v2/invitations");
    if (!r.ok) return;
    const invs = (await r.json()).invitations || [];
    const card = el("incoming-invites-card");
    card.style.display = invs.length ? "block" : "none";
    el("incoming-invites-badge").textContent = `${invs.length} pending`;
    const kpiOrgSub = el("kpi-orgs-sub");
    if (kpiOrgSub) {
      kpiOrgSub.textContent = invs.length ? `${invs.length} pending invite(s) →` : "Nested team vaults →";
      kpiOrgSub.style.color = invs.length ? "var(--tb-emerald)" : "";
    }
    const tb = el("incoming-invites-tbody");
    tb.innerHTML = invs.map((i) => `<tr>
      <td class="mono">${esc(i.kind.toUpperCase())}</td>
      <td><strong>${esc(i.organization_name)}${i.team_name ? ` / ${esc(i.team_name)}` : ""}</strong></td>
      <td class="mono">${esc(i.role)}</td>
      <td>${esc(i.inviter_email || i.inviter_name || "Admin")}</td>
      <td style="display:flex;gap:6px;">
        <button class="btn btn-sm btn-primary" data-acc-kind="${esc(i.kind)}" data-acc-id="${esc(i.id)}" type="button">Accept</button>
        <button class="btn btn-sm btn-danger" data-dec-kind="${esc(i.kind)}" data-dec-id="${esc(i.id)}" type="button">Decline</button>
      </td>
    </tr>`).join("");
    tb.querySelectorAll("[data-acc-id]").forEach((b) => b.addEventListener("click", async () => {
      const res = await apiFetch(`/v2/invitations/${b.dataset.accKind}/${b.dataset.accId}/accept`, { method: "POST" });
      if (res.ok) { banner("Invitation accepted! Vault scope provisioned.", "ok"); await Promise.all([loadIncomingInvitations(), loadOrgs(), loadSync()]); }
      else banner("Could not accept invitation.", "error");
    }));
    tb.querySelectorAll("[data-dec-id]").forEach((b) => b.addEventListener("click", async () => {
      const res = await apiFetch(`/v2/invitations/${b.dataset.decKind}/${b.dataset.decId}/decline`, { method: "POST" });
      if (res.ok) { banner("Invitation declined.", "ok"); loadIncomingInvitations(); }
    }));
  }

  async function loadOrgs() {
    const r = await apiFetch("/v2/orgs");
    if (!r.ok) return;
    state.orgs = (await r.json()).organizations || [];
    el("nav-org-count").textContent = String(state.orgs.length);
    if (el("kpi-orgs")) el("kpi-orgs").textContent = String(state.orgs.length);
    const auditSel = el("audit-org-select");
    auditSel.innerHTML = state.orgs.map((o) => `<option value="${esc(o.id)}">${esc(o.name)} (${esc(o.slug)})</option>`).join("");

    const tb = el("orgs-tbody");
    if (!state.orgs.length) {
      tb.innerHTML = '<tr><td colspan="5" class="null">No organizations yet. Create one above.</td></tr>';
      el("org-detail-card").style.display = "none";
      return;
    }
    tb.innerHTML = state.orgs.map((o) => `<tr>
      <td><strong>${esc(o.name)}</strong></td>
      <td class="mono">${esc(o.slug)}</td>
      <td class="mono">${esc(o.caller_role)}</td>
      <td class="mono">${esc(o.seat_limit)}</td>
      <td><button class="btn btn-sm" data-open-org="${esc(o.id)}" type="button">Manage</button></td>
    </tr>`).join("");
    tb.querySelectorAll("[data-open-org]").forEach((b) => b.addEventListener("click", () => openOrg(b.dataset.openOrg)));
    if (state.activeOrg) {
      const stillExists = state.orgs.find((o) => o.id === state.activeOrg);
      if (stillExists) await openOrg(state.activeOrg);
    }
  }

  async function openOrg(orgId) {
    state.activeOrg = orgId;
    const r = await apiFetch(`/v2/orgs/${encodeURIComponent(orgId)}`);
    if (!r.ok) return;
    const detail = await r.json();
    el("org-detail-card").style.display = "block";
    el("org-detail-title").textContent = `${detail.name} (${detail.caller_role})`;
    el("org-detail-scope").textContent = `org:${detail.id}`;

    el("org-members-tbody").innerHTML = (detail.members || []).map((m) => `<tr>
      <td>${esc(m.email)}</td><td class="mono">${esc(m.role)}</td>
      <td><button class="btn btn-sm btn-danger" data-rem-mem="${esc(m.id)}" type="button">Remove</button></td>
    </tr>`).join("");
    el("org-members-tbody").querySelectorAll("[data-rem-mem]").forEach((b) => b.addEventListener("click", async () => {
      const res = await apiFetch(`/v2/orgs/${orgId}/members/${b.dataset.remMem}`, { method: "DELETE" });
      if (res.ok) { banner("Member removed & Vault Key rotation flagged.", "ok"); openOrg(orgId); }
      else { const p = await res.json().catch(() => ({})); banner(p.detail || "Step-up auth may be required.", "error"); }
    }));

    el("org-invites-tbody").innerHTML = (detail.invitations || []).length ? detail.invitations.map((i) => `<tr>
      <td>${esc(i.email)}</td><td class="mono">${esc(i.role)}</td>
      <td class="mono">${i.team_id ? "team" : "org"}</td>
      <td><button class="btn btn-sm btn-danger" data-rev-inv="${esc(i.id)}" type="button">Revoke</button></td>
    </tr>`).join("") : '<tr><td colspan="4" class="null">No pending invites.</td></tr>';
    el("org-invites-tbody").querySelectorAll("[data-rev-inv]").forEach((b) => b.addEventListener("click", async () => {
      const res = await apiFetch(`/v2/orgs/${orgId}/invitations/${b.dataset.revInv}`, { method: "DELETE" });
      if (res.ok) { banner("Invitation revoked.", "ok"); openOrg(orgId); }
    }));

    const teams = detail.teams || [];
    const teamById = Object.fromEntries(teams.map((t) => [t.id, t.name]));
    el("org-teams-tbody").innerHTML = teams.length ? teams.map((t) => `<tr>
      <td><strong>${esc(t.name)}</strong></td>
      <td>${t.parent_team_id ? esc(teamById[t.parent_team_id] || t.parent_team_id) : "—"}</td>
      <td class="mono">${esc(t.member_count || 1)}</td>
      <td class="mono">${esc(t.sync_scope)}</td>
    </tr>`).join("") : '<tr><td colspan="4" class="null">No teams yet.</td></tr>';

    const parentSel = el("team-parent");
    const invTeamSel = el("invite-team");
    parentSel.innerHTML = '<option value="">Top-Level Team</option>' + teams.map((t) => `<option value="${esc(t.id)}">${esc(t.name)}</option>`).join("");
    invTeamSel.innerHTML = '<option value="">Whole Organization</option>' + teams.map((t) => `<option value="${esc(t.id)}">Team: ${esc(t.name)}</option>`).join("");
  }

  async function loadAudit(asCSV) {
    const orgId = el("audit-org-select").value;
    if (!orgId) return;
    if (asCSV) {
      const res = await apiFetch(`/v2/orgs/${encodeURIComponent(orgId)}/audit-events?format=csv`);
      if (!res.ok) { banner("CSV export failed.", "error"); return; }
      const blob = await res.blob();
      const a = document.createElement("a");
      a.href = URL.createObjectURL(blob);
      a.download = `termbase-audit-${orgId}.csv`;
      a.click();
      return;
    }
    const res = await apiFetch(`/v2/orgs/${encodeURIComponent(orgId)}/audit-events?limit=50`);
    if (!res.ok) { el("audit-tbody").innerHTML = '<tr><td colspan="5" class="null">Owner or admin role required.</td></tr>'; return; }
    const evs = (await res.json()).events || [];
    el("audit-tbody").innerHTML = evs.length ? evs.map((e) => `<tr>
      <td class="mono">${esc((e.created_at || "").slice(0, 19).replace("T", " "))}</td>
      <td class="mono">${esc(e.action)}</td>
      <td class="mono">${esc(e.target_type)}</td>
      <td class="mono">${esc((e.actor_account_id || "system").slice(0, 8))}</td>
      <td class="mono">${esc(e.ip_addr || "—")}</td>
    </tr>`).join("") : '<tr><td colspan="5" class="null">No audit events recorded yet.</td></tr>';
  }

  async function loadDiscovery() {
    const r = await apiFetch("/.well-known/openid-configuration");
    if (r.ok) el("discovery-json").textContent = JSON.stringify(await r.json(), null, 2);
  }

  async function loadBilling() {
    if (!state.me?.capabilities?.billing_enabled) {
      el("sub-plan-label").textContent = "Self-Hosted (Unlimited / Free)";
      el("sub-meta-line").textContent = "Billing routes are strictly disabled on PROFILE=selfhosted.";
      el("billing-plans-grid").innerHTML = "";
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
      el("sub-plan-label").textContent = s.plan_code === "free" ? "Free Local / Personal" : `${s.plan_code} (${s.status})`;
      el("sub-meta-line").textContent = `Swipe gateway: ${s.checkout_ready ? "READY" : "Not configured"} · Environment: ${s.environment}`;
    }
    renderBillingPlans();
  }

  function renderBillingPlans() {
    const grid = el("billing-plans-grid");
    grid.innerHTML = state.plans.map((p) => {
      const minor = p.prices?.[state.currency] || 0;
      const amt = state.currency === "MVR" ? `MVR ${(minor / 100).toFixed(2)}` : `$${(minor / 100).toFixed(2)}`;
      return `<div class="price-card">
        <h3>${esc(p.name)}</h3>
        <div class="price-amount">${amt}<span style="font-size:13px;color:var(--tb-muted);"> / ${esc(p.billing_cycle)}${p.per_seat ? " / seat" : ""}</span></div>
        <button class="btn btn-primary btn-sm" data-checkout-plan="${esc(p.plan_code)}" ${state.checkoutReady ? "" : "disabled"} type="button">${state.checkoutReady ? "Pay with Swipe" : "Swipe Gateway Pending"}</button>
      </div>`;
    }).join("");
    grid.querySelectorAll("[data-checkout-plan]").forEach((btn) => btn.addEventListener("click", async () => {
      const res = await apiFetch("/v2/billing/checkout", {
        method: "POST",
        body: JSON.stringify({ plan_code: btn.dataset.checkoutPlan, currency: state.currency, payment_type: "LINK", seats: 1 }),
      });
      const data = await res.json().catch(() => ({}));
      if (!res.ok) { banner(data.detail || "Checkout failed.", "error"); return; }
      el("billing-checkout-box").style.display = "block";
      el("checkout-result").innerHTML = `Payment created (<code>${esc(data.swipe_payment_id)}</code>). ${data.payment_url ? `<a class="btn btn-sm btn-primary" href="${esc(data.payment_url)}" target="_blank" rel="noopener noreferrer">Open Swipe Payment Portal ↗</a>` : ""}`;
    }));
  }

  document.addEventListener("DOMContentLoaded", async () => {
    el("portal-origin").value = state.origin;
    document.querySelectorAll(".portal-nav-btn").forEach((btn) => {
      btn.addEventListener("click", () => activatePane(btn.dataset.pane));
    });
    document.querySelectorAll("[data-jump-pane]").forEach((btn) => {
      btn.addEventListener("click", () => {
        activatePane(btn.dataset.jumpPane);
        if (btn.dataset.jumpPane === "orgs" && btn.textContent.includes("New Org")) {
          setTimeout(() => el("org-name")?.focus(), 60);
        }
      });
    });

    el("btn-check-server").addEventListener("click", () => { saveOrigin(el("portal-origin").value); checkServerAndProviders(); });
    el("btn-use-cloud").addEventListener("click", () => { el("portal-origin").value = DEFAULT_API; saveOrigin(DEFAULT_API); checkServerAndProviders(); });
    el("btn-google-signin").addEventListener("click", () => startOAuth("google", el("signin-email").value.trim()));
    el("signin-form").addEventListener("submit", (e) => { e.preventDefault(); startOAuth("password", el("signin-email").value.trim()); });
    el("portal-refresh-btn").addEventListener("click", loadAll);
    el("btn-reload-all").addEventListener("click", loadAll);
    const doSignOut = async () => {
      if (state.session?.refresh_token) {
        fetch(`${state.origin}/oauth/revoke`, { method: "POST", headers: { "Content-Type": "application/x-www-form-urlencoded" }, body: new URLSearchParams({ token: state.session.refresh_token }).toString() }).catch(() => {});
      }
      saveSession(null);
      setAuthedUI(false);
      banner("Signed out cleanly.", "ok");
    };
    el("portal-signout-btn").addEventListener("click", doSignOut);
    const copyDesktopToken = async () => {
      if (state.session?.access_token) {
        await navigator.clipboard.writeText(state.session.access_token);
        banner("Access token copied to clipboard for desktop app pairing.", "ok");
      }
    };
    el("btn-copy-token").addEventListener("click", copyDesktopToken);
    el("ov-copy-token-btn")?.addEventListener("click", copyDesktopToken);
    el("btn-copy-account-id")?.addEventListener("click", async () => {
      const raw = el("ov-account-id")?.dataset.rawId || el("ov-account-id")?.textContent || "";
      if (!raw || raw === "—") return;
      try {
        await navigator.clipboard.writeText(raw.trim());
        banner("Account ID copied to clipboard.", "ok");
      } catch {
        banner("Could not copy Account ID.", "error");
      }
    });

    // Portal Cmd+K Command Palette
    (function initPortalCmdK() {
      const backdrop = el("portal-cmdk");
      const input = el("portal-cmdk-input");
      const list = el("portal-cmdk-list");
      const trigger = el("portal-cmdk-btn");
      if (!backdrop || !input || !list) return;
      const actions = [
        { label: "Overview", hint: "Account summary", run: () => activatePane("overview") },
        { label: "Connected Devices", hint: "Manage & revoke devices", run: () => activatePane("devices") },
        { label: "Encrypted Sync Vaults", hint: "Suite tb1 scopes", run: () => activatePane("sync") },
        { label: "Organizations & Teams", hint: "Nested team vaults & invites", run: () => activatePane("orgs") },
        { label: "Compliance Audit Logs", hint: "Inspect & export CSV", run: () => activatePane("audit") },
        { label: "Plan & Swipe Billing", hint: "USD / MVR subscriptions", run: () => activatePane("billing") },
        { label: "Self-Host Setup & Discovery", hint: "OIDC & air-gap", run: () => activatePane("selfhost") },
        { label: "Copy Desktop App Token", hint: "Pair macOS / Linux / Windows", run: copyDesktopToken },
        { label: "Refresh Portal Data", hint: "Sync now", run: loadAll },
        { label: "Toggle Dark / Light Theme", hint: "Appearance", run: () => el("theme-toggle")?.click() },
        { label: "Open Documentation", hint: "docs.termbase.app", run: () => window.open("https://docs.termbase.app/", "_blank", "noopener") },
        { label: "Sign Out", hint: "Revoke session", run: doSignOut },
      ];
      let activeIdx = 0;
      let filtered = actions;
      function render() {
        const q = (input.value || "").trim().toLowerCase();
        filtered = q ? actions.filter((a) => (a.label + " " + a.hint).toLowerCase().includes(q)) : actions;
        if (activeIdx >= filtered.length) activeIdx = 0;
        list.innerHTML = filtered.length
          ? filtered.map((a, idx) => `<button type="button" class="portal-cmdk-item${idx === activeIdx ? " active" : ""}" data-cmdk-idx="${idx}"><span>${esc(a.label)}</span><span class="portal-cmdk-item-hint">${esc(a.hint)}</span></button>`).join("")
          : '<div style="padding:14px 12px;font-size:12.5px;color:var(--tb-muted);">No matching commands.</div>';
        list.querySelectorAll("[data-cmdk-idx]").forEach((btn) => {
          btn.addEventListener("click", () => { const fn = filtered[Number(btn.dataset.cmdkIdx)]?.run; close(); fn?.(); });
        });
      }
      function open() {
        if (!state.session?.access_token) return;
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
        else if (e.key === "Escape") { close(); }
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

    // Cross-tab sign-out / sign-in sync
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
    el("create-org-form").addEventListener("submit", async (e) => {
      e.preventDefault();
      const res = await apiFetch("/v2/orgs", { method: "POST", body: JSON.stringify({ name: el("org-name").value.trim(), slug: el("org-slug").value.trim() }) });
      const data = await res.json().catch(() => ({}));
      if (!res.ok) { banner(data.detail || "Failed to create org.", "error"); return; }
      el("org-name").value = ""; el("org-slug").value = "";
      banner(`Created organization ${data.name}.`, "ok");
      await loadOrgs(); await openOrg(data.id); await loadSync();
    });
    el("create-team-form").addEventListener("submit", async (e) => {
      e.preventDefault();
      if (!state.activeOrg) return;
      const body = { name: el("team-name").value.trim(), slug: el("team-slug").value.trim() };
      const parent = el("team-parent").value;
      if (parent) body.parent_team_id = parent;
      const res = await apiFetch(`/v2/orgs/${state.activeOrg}/teams`, { method: "POST", body: JSON.stringify(body) });
      const data = await res.json().catch(() => ({}));
      if (!res.ok) { banner(data.detail || "Failed to create team.", "error"); return; }
      el("team-name").value = ""; el("team-slug").value = "";
      banner(`Created team vault ${data.name}.`, "ok");
      await openOrg(state.activeOrg); await loadSync();
    });
    el("invite-form").addEventListener("submit", async (e) => {
      e.preventDefault();
      if (!state.activeOrg) return;
      const body = { email: el("invite-email").value.trim(), role: el("invite-role").value };
      const team = el("invite-team").value;
      if (team) body.team_id = team;
      const res = await apiFetch(`/v2/orgs/${state.activeOrg}/invitations`, { method: "POST", body: JSON.stringify(body) });
      const data = await res.json().catch(() => ({}));
      if (!res.ok) { banner(data.detail || "Failed to send invite.", "error"); return; }
      el("invite-email").value = "";
      banner(`Invitation created for ${data.email}. They can accept from their portal.`, "ok");
      openOrg(state.activeOrg);
    });
    el("btn-audit-refresh").addEventListener("click", () => loadAudit(false));
    el("btn-audit-csv").addEventListener("click", () => loadAudit(true));
    document.querySelectorAll("[data-bill-cur]").forEach((b) => b.addEventListener("click", () => {
      state.currency = b.dataset.billCur;
      document.querySelectorAll("[data-bill-cur]").forEach((x) => x.classList.toggle("active", x === b));
      renderBillingPlans();
    }));

    // Zero-flash boot: pre-hydrate from local cache before any network await, then run health & session sync in parallel
    const hasCallback = new URLSearchParams(location.search).has("code") || new URLSearchParams(location.search).has("error");
    if (!hasCallback) preHydrateFromCache();
    await maybeHandleCallback();
    if (hasCallback) preHydrateFromCache();
    await Promise.all([checkServerAndProviders(), loadAll()]);
    document.documentElement.classList.remove("portal-booting");
    if (location.hash === "#teams" || location.hash === "#orgs") {
      activatePane("orgs", false);
    }
  });
})();
