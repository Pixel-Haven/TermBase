// Synchronous pre-paint boot script (CSP script-src 'self' compliant).
// Eliminates dark/light theme FOUC, Sign-In <-> Account topbar flash,
// Portal login-screen flash, and Google Sign-In button layout jump.
(() => {
  const root = document.documentElement;

  function safeGet(store, key) {
    try { return store.getItem(key); } catch { return null; }
  }
  function safeSet(store, key, val) {
    try { store.setItem(key, val); } catch {}
  }

  // 1. Pre-paint pure-neutral Dark / Light theme
  const savedTheme = safeGet(window.localStorage, "tb_theme");
  root.dataset.theme = savedTheme === "light" ? "light" : "dark";

  // 2. Transparent one-time migration of legacy sessionStorage portal session -> localStorage
  if (!safeGet(window.localStorage, "tb_portal_session") && safeGet(window.sessionStorage, "tb_portal_session")) {
    const legacy = safeGet(window.sessionStorage, "tb_portal_session");
    if (legacy) {
      safeSet(window.localStorage, "tb_portal_session", legacy);
    }
  }

  // 3. Cross-subdomain non-secret signed-in hint (tb_authed=1 cookie or local token)
  const hasCookieHint = /(?:^|;\s*)tb_authed=1(?:;|$)/.test(document.cookie || "");
  let hasLocalToken = false;
  try {
    const raw = safeGet(window.localStorage, "tb_portal_session");
    if (raw) {
      const parsed = JSON.parse(raw);
      hasLocalToken = Boolean(parsed && parsed.access_token);
    }
  } catch {}
  if (hasCookieHint || hasLocalToken) {
    root.classList.add("is-signed-in");
  }

  // 4. Portal pre-paint state machine (account.termbase.app or /portal[.html])
  const host = (window.location.hostname || "").toLowerCase();
  const path = (window.location.pathname || "").toLowerCase();
  const isPortal = host === "account.termbase.app" || path === "/portal" || path === "/portal.html";

  if (isPortal) {
    const params = new URLSearchParams(window.location.search || "");
    const hasOAuthCode = Boolean(params.get("code") && !params.get("error"));
    const savedOrigin = (safeGet(window.localStorage, "tb_api_origin") || "https://api.termbase.app").replace(/\/+$/, "");

    if (hasOAuthCode) {
      root.classList.add("portal-booting");
      document.title = "Signing in… — TermBase";
    } else if (hasLocalToken) {
      root.classList.add("portal-authed");
      document.title = "Account Portal — TermBase";
    } else {
      let googleReady = savedOrigin === "https://api.termbase.app";
      try {
        const rawProv = safeGet(window.localStorage, "tb_providers_cache");
        if (rawProv) {
          const parsed = JSON.parse(rawProv);
          if (parsed && parsed.origin === savedOrigin && typeof parsed.google === "boolean") {
            googleReady = parsed.google;
          }
        }
      } catch {}
      if (googleReady) {
        root.classList.add("portal-google-ready");
      }
    }
  }
})();
