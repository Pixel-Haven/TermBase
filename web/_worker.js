// Cloudflare Pages Advanced Mode Worker (_worker.js)
// Routes TermBase's production subdomains (termbase.app, www.termbase.app,
// docs.termbase.app, account.termbase.app), /downloads/* GitHub Releases redirects,
// clean /privacy and /terms URLs, and strict security headers.
export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    const host = url.hostname.toLowerCase();
    const path = url.pathname;

    // 1. Release manifests from Git; redirect versioned release binaries to GitHub Releases
    // before env.ASSETS.fetch so SPA fallback never intercepts missing binaries.
    if (path === "/downloads/latest") {
      return Response.redirect("https://github.com/Pixel-Haven/TermBase/releases/latest", 302);
    }
    if (path.startsWith("/downloads/") && path !== "/downloads/manifest.json") {
      const filename = path.slice("/downloads/".length);
      if (!filename || filename.includes("/") || filename.includes("..")) {
        return new Response("Invalid download artifact", { status: 400 });
      }
      const verMatch = filename.match(/^[A-Za-z0-9._-]+-(\d+\.\d+\.\d+)-[A-Za-z0-9._-]+\.(dmg|zip|tar\.gz|msix|deb|rpm|AppImage|exe)(\.asc)?$/);
      if (verMatch) {
        return Response.redirect(
          `https://github.com/Pixel-Haven/TermBase/releases/download/v${verMatch[1]}/${encodeURIComponent(filename)}`,
          302
        );
      }
      return Response.redirect(
        `https://github.com/Pixel-Haven/TermBase/releases/latest/download/${encodeURIComponent(filename)}`,
        302
      );
    }

    // 2. Static assets & machine-readable AI docs pass directly through.
    if (
      path === "/styles.css" ||
      path === "/portal.css" ||
      path === "/boot.js" ||
      path === "/site.js" ||
      path === "/portal.js" ||
      path === "/llms.txt" ||
      path === "/llms-full.txt" ||
      path === "/robots.txt" ||
      path === "/gpg.asc" ||
      path.startsWith("/.well-known/") ||
      path.endsWith(".asc") ||
      path.endsWith(".svg") ||
      path.endsWith(".png") ||
      path.endsWith(".ico") ||
      path.endsWith(".json") ||
      path.endsWith(".txt")
    ) {
      return withSecurityHeaders(await env.ASSETS.fetch(request));
    }

    // 3. Account, Org & Team Portal (https://account.termbase.app)
    if (host === "account.termbase.app") {
      if (path === "/" || path === "/portal" || path === "/portal.html" || path === "/callback" || path === "/oauth/callback") {
        return withSecurityHeaders(await env.ASSETS.fetch(new URL("/portal", url.origin)));
      }
      if (path === "/docs" || path === "/docs.html") return Response.redirect("https://docs.termbase.app/", 302);
      if (path === "/agents" || path === "/agents.html") return Response.redirect("https://termbase.app/agents", 302);
      if (path === "/pricing" || path === "/pricing.html") return Response.redirect("https://termbase.app/pricing", 302);
      if (path === "/donate" || path === "/donate.html") return Response.redirect(`https://termbase.app/donate${url.search}`, 302);
      if (path === "/privacy" || path === "/privacy.html") return Response.redirect("https://termbase.app/privacy", 302);
      if (path === "/terms" || path === "/terms.html") return Response.redirect("https://termbase.app/terms", 302);
      if (path === "/index.html") return Response.redirect("https://termbase.app/", 302);
      return withSecurityHeaders(await env.ASSETS.fetch(request));
    }

    // 4. Documentation (https://docs.termbase.app)
    if (host === "docs.termbase.app") {
      if (path === "/" || path === "/docs" || path === "/docs.html") {
        return withSecurityHeaders(await env.ASSETS.fetch(new URL("/docs", url.origin)));
      }
      if (path === "/portal" || path === "/portal.html") return Response.redirect(`https://account.termbase.app/${url.search}`, 302);
      if (path === "/agents" || path === "/agents.html") return Response.redirect("https://termbase.app/agents", 302);
      if (path === "/pricing" || path === "/pricing.html") return Response.redirect("https://termbase.app/pricing", 302);
      if (path === "/donate" || path === "/donate.html") return Response.redirect(`https://termbase.app/donate${url.search}`, 302);
      if (path === "/privacy" || path === "/privacy.html") return Response.redirect("https://termbase.app/privacy", 302);
      if (path === "/terms" || path === "/terms.html") return Response.redirect("https://termbase.app/terms", 302);
      if (path === "/index.html") return Response.redirect("https://termbase.app/", 302);
      return withSecurityHeaders(await env.ASSETS.fetch(request));
    }

    // 5. Primary site (https://termbase.app & https://www.termbase.app)
    if (host === "termbase.app" || host === "www.termbase.app") {
      if (path === "/portal" || path === "/portal.html") {
        return Response.redirect(`https://account.termbase.app/${url.search}`, 302);
      }
      if (path === "/docs" || path === "/docs.html") {
        return Response.redirect(`https://docs.termbase.app/${url.search}`, 302);
      }
      if (path === "/privacy" || path === "/privacy.html") {
        return withSecurityHeaders(await env.ASSETS.fetch(new URL("/privacy", url.origin)));
      }
      if (path === "/terms" || path === "/terms.html") {
        return withSecurityHeaders(await env.ASSETS.fetch(new URL("/terms", url.origin)));
      }
    }

    return withSecurityHeaders(await env.ASSETS.fetch(request));
  },
};

function withSecurityHeaders(res) {
  const headers = new Headers(res.headers);
  headers.set("X-Content-Type-Options", "nosniff");
  headers.set("Referrer-Policy", "strict-origin-when-cross-origin");
  headers.set("X-Frame-Options", "DENY");
  return new Response(res.body, {
    status: res.status,
    statusText: res.statusText,
    headers,
  });
}
