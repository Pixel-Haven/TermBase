// TermBase Account, Organization, Nested Team & Vault Portal (OAuth2 PKCE S256 + Google Sign-In)
(function () {
  "use strict";

  const DEFAULT_API = "https://api.termbase.app";
  const STORAGE_ORIGIN = "tb_api_origin";
  const STORAGE_SESSION = "tb_portal_session";
  const STORAGE_PKCE = "tb_pkce_tx";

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
      const raw = sessionStorage.getItem(STORAGE_SESSION);
      return raw ? JSON.parse(raw) : null;
    } catch { return null; }
  }
  function saveSession(tok) {
    state.session = tok;
    try {
      if (tok) sessionStorage.setItem(STORAGE_SESSION, JSON.stringify(tok));
      else sessionStorage.removeItem(STORAGE_SESSION);
    } catch {}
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
    const googleWrap = el("portal-google-wrap");
    if (pill) { pill.textContent = "Checking…"; pill.className = "badge badge-neutral mono"; }
    try {
      const [hz, prov] = await Promise.all([
        fetch(`${state.origin}/healthz`),
        fetch(`${state.origin}/v2/auth/providers`).catch(() => null),
      ]);
      if (!hz.ok) throw new Error(`HTTP ${hz.status}`);
      const h = await hz.json();
      if (pill) { pill.textContent = `OK · ${h.profile}`; pill.className = "badge mono"; }
      if (prov && prov.ok && googleWrap) {
        const p = await prov.json();
        googleWrap.style.display = p.google ? "block" : "none";
      } else if (googleWrap) {
        googleWrap.style.display = "none";
      }
    } catch (e) {
      if (pill) { pill.textContent = "Unreachable"; pill.className = "badge badge-danger mono"; }
      if (googleWrap) googleWrap.style.display = "none";
    }
  }

  function setAuthedUI(authed) {
    document.body.classList.toggle("portal-authed", authed);
    el("portal-user-pill").style.display = authed ? "inline-flex" : "none";
    el("portal-refresh-btn").style.display = authed ? "inline-flex" : "none";
    el("portal-signout-btn").style.display = authed ? "inline-flex" : "none";
    el("portal-profile-badge").style.display = authed ? "inline-flex" : "none";
  }

  async function loadAll() {
    if (!state.session?.access_token) { setAuthedUI(false); return; }
    const meRes = await apiFetch("/v2/me");
    if (!meRes.ok) {
      saveSession(null);
      setAuthedUI(false);
      banner("Session expired. Please sign in again.", "error");
      return;
    }
    state.me = await meRes.json();
    setAuthedUI(true);
    document.title = "Account Portal — TermBase";
    el("portal-user-pill").textContent = state.me.email;
    el("portal-profile-badge").textContent = state.me.capabilities.profile;
    el("ov-email").textContent = state.me.email;
    el("ov-account-id").textContent = state.me.account_id;
    el("ov-profile").textContent = state.me.capabilities.profile;
    el("ov-server-url").textContent = state.origin;

    const featEl = el("ov-features");
    featEl.innerHTML = Object.entries(state.me.capabilities).filter(([k]) => k !== "profile").map(([k, v]) =>
      `<div class="feature-chip"><span>${esc(k.replace(/_/g, " "))}</span><span class="badge ${v ? "" : "badge-neutral"} mono">${v ? "ON" : "OFF"}</span></div>`
    ).join("");

    await Promise.all([loadJWKS(), loadDevices(), loadSync(), loadOrgs(), loadIncomingInvitations(), loadDiscovery(), loadBilling()]);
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
      btn.addEventListener("click", () => {
        document.querySelectorAll(".portal-nav-btn").forEach((b) => b.classList.toggle("active", b === btn));
        document.querySelectorAll(".portal-pane").forEach((p) => p.classList.toggle("active", p.id === `pane-${btn.dataset.pane}`));
        if (btn.dataset.pane === "audit") loadAudit(false);
        el("portal-sidebar")?.classList.remove("open");
      });
    });

    el("btn-check-server").addEventListener("click", () => { saveOrigin(el("portal-origin").value); checkServerAndProviders(); });
    el("btn-use-cloud").addEventListener("click", () => { el("portal-origin").value = DEFAULT_API; saveOrigin(DEFAULT_API); checkServerAndProviders(); });
    el("btn-google-signin").addEventListener("click", () => startOAuth("google", el("signin-email").value.trim()));
    el("signin-form").addEventListener("submit", (e) => { e.preventDefault(); startOAuth("password", el("signin-email").value.trim()); });
    el("portal-refresh-btn").addEventListener("click", loadAll);
    el("btn-reload-all").addEventListener("click", loadAll);
    el("portal-signout-btn").addEventListener("click", async () => {
      if (state.session?.refresh_token) {
        fetch(`${state.origin}/oauth/revoke`, { method: "POST", headers: { "Content-Type": "application/x-www-form-urlencoded" }, body: new URLSearchParams({ token: state.session.refresh_token }).toString() }).catch(() => {});
      }
      saveSession(null);
      setAuthedUI(false);
      banner("Signed out cleanly.", "ok");
    });
    el("btn-copy-token").addEventListener("click", async () => {
      if (state.session?.access_token) {
        await navigator.clipboard.writeText(state.session.access_token);
        banner("Access token copied to clipboard for desktop app pairing.", "ok");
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

    await checkServerAndProviders();
    await maybeHandleCallback();
    await loadAll();
    if (location.hash === "#teams" || location.hash === "#orgs") {
      document.querySelector('[data-pane="orgs"]')?.click();
    }
  });
})();
