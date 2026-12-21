// Cloudflare Pages Worker for termbase.app
// Handles subdomain routing (docs, account, share), /downloads/* GitHub Releases redirects,
// and strict security headers.

const GITHUB_RELEASES_BASE = 'https://github.com/Pixel-Haven/TermBase/releases/latest/download';

export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    const host = url.hostname.toLowerCase();

    // Redirect /downloads/* to GitHub Releases binaries (or serve signed manifest.json).
    if (url.pathname === '/downloads/latest') {
      return Response.redirect('https://github.com/Pixel-Haven/TermBase/releases/latest', 302);
    }
    if (url.pathname.startsWith('/downloads/') && url.pathname !== '/downloads/manifest.json') {
      const artifact = url.pathname.slice('/downloads/'.length);
      if (!artifact || artifact.includes('/') || artifact.includes('..')) {
        return new Response('Invalid download artifact', { status: 400 });
      }
      return Response.redirect(`${GITHUB_RELEASES_BASE}/${encodeURIComponent(artifact)}`, 302);
    }

    // Subdomain entry rewrites (pretty URLs matching Cloudflare Pages)
    if (host === 'docs.termbase.app' && url.pathname === '/') {
      url.pathname = '/docs';
    } else if (host === 'account.termbase.app' && url.pathname === '/') {
      url.pathname = '/portal';
    }

    const assetResponse = await env.ASSETS.fetch(new Request(url.toString(), request));
    const headers = new Headers(assetResponse.headers);
    headers.set('X-Content-Type-Options', 'nosniff');
    headers.set('Referrer-Policy', 'strict-origin-when-cross-origin');
    headers.set('X-Frame-Options', 'DENY');
    return new Response(assetResponse.body, {
      status: assetResponse.status,
      statusText: assetResponse.statusText,
      headers,
    });
  },
};
