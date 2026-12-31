using System.Net;
using System.Net.Sockets;
using System.Text;
using System.Text.Json;
using System.Web;
using TermBase.WinUI.Interop;

namespace TermBase.WinUI.Services;

/// <summary>
/// RFC 8252 loopback OAuth2 PKCE authentication service using Rust tb_pkce_generate_json / tb_pkce_exchange_json.
/// Works seamlessly in both installed and portable modes without requiring registry URI activation.
/// </summary>
public static class OAuthLoopbackService
{
    public sealed record OAuthResult(bool Ok, string? AccessToken, string? RefreshToken, string? Error);

    private static int GetFreeLoopbackPort()
    {
        using var l = new TcpListener(IPAddress.Loopback, 0);
        l.Start();
        var port = ((IPEndPoint)l.LocalEndpoint).Port;
        l.Stop();
        return port;
    }

    public static async Task<OAuthResult> SignInInteractiveAsync(string serverOrigin, string? provider, CancellationToken ct)
    {
        var port = GetFreeLoopbackPort();
        var redirectUri = $"http://127.0.0.1:{port}/oauth/callback";
        var pkceRaw = NativeBridge.ConsumeString(NativeBridge.PkceGenerateJson(serverOrigin, "termbase-windows", redirectUri, provider));
        if (string.IsNullOrWhiteSpace(pkceRaw))
            return new OAuthResult(false, null, null, "Failed to initialize PKCE sign-in request.");

        string authUrl;
        string verifier;
        string expectedState;
        try
        {
            using var doc = JsonDocument.Parse(pkceRaw);
            var root = doc.RootElement;
            if (root.TryGetProperty("ok", out var okEl) && okEl.ValueKind == JsonValueKind.False)
                return new OAuthResult(false, null, null, root.TryGetProperty("error", out var eEl) ? eEl.GetString() : "PKCE generation failed.");
            authUrl = root.TryGetProperty("authorize_url", out var uEl) ? uEl.GetString() ?? "" : "";
            verifier = root.TryGetProperty("code_verifier", out var vEl) ? vEl.GetString() ?? "" : "";
            expectedState = root.TryGetProperty("state", out var sEl) ? sEl.GetString() ?? "" : "";
        }
        catch (Exception ex)
        {
            return new OAuthResult(false, null, null, ex.Message);
        }

        if (string.IsNullOrWhiteSpace(authUrl) || string.IsNullOrWhiteSpace(verifier))
            return new OAuthResult(false, null, null, "Incomplete PKCE payload.");

        using var listener = new HttpListener();
        listener.Prefixes.Add($"http://127.0.0.1:{port}/");
        listener.Start();

        if (Uri.TryCreate(authUrl, UriKind.Absolute, out var launchUri))
        {
            _ = await Windows.System.Launcher.LaunchUriAsync(launchUri);
        }

        try
        {
            var ctxTask = listener.GetContextAsync();
            var completed = await Task.WhenAny(ctxTask, Task.Delay(TimeSpan.FromMinutes(3), ct));
            if (completed != ctxTask)
            {
                return new OAuthResult(false, null, null, "Sign-in timed out waiting for browser callback.");
            }
            var ctx = await ctxTask;
            var query = HttpUtility.ParseQueryString(ctx.Request.Url?.Query ?? "");
            var code = query["code"];
            var state = query["state"];
            var errParam = query["error"];

            var html = string.IsNullOrWhiteSpace(errParam) && !string.IsNullOrWhiteSpace(code)
                ? "<!doctype html><html><body style='background:#191919;color:#e5e5e5;font-family:system-ui,sans-serif;display:flex;align-items:center;justify-content:center;height:100vh;margin:0'><div style='text-align:center'><h2 style='color:#22c55e'>Signed in to TermBase</h2><p>You can close this tab and return to the TermBase desktop app.</p></div></body></html>"
                : "<!doctype html><html><body style='background:#191919;color:#e5e5e5;font-family:system-ui,sans-serif;display:flex;align-items:center;justify-content:center;height:100vh;margin:0'><div style='text-align:center'><h2 style='color:#e5484d'>Sign-in cancelled</h2><p>Return to TermBase to try again.</p></div></body></html>";
            var bytes = Encoding.UTF8.GetBytes(html);
            ctx.Response.ContentType = "text/html; charset=utf-8";
            ctx.Response.ContentLength64 = bytes.Length;
            await ctx.Response.OutputStream.WriteAsync(bytes, ct);
            ctx.Response.OutputStream.Close();

            if (!string.IsNullOrWhiteSpace(errParam))
                return new OAuthResult(false, null, null, $"Authorization error: {errParam}");
            if (string.IsNullOrWhiteSpace(code))
                return new OAuthResult(false, null, null, "Callback did not contain an authorization code.");
            if (!string.IsNullOrWhiteSpace(expectedState) && !string.Equals(state, expectedState, StringComparison.Ordinal))
                return new OAuthResult(false, null, null, "OAuth state mismatch.");

            var exchangeRaw = await Task.Run(() =>
                NativeBridge.ConsumeString(NativeBridge.PkceExchangeJson(serverOrigin, "termbase-windows", code, redirectUri, verifier)), ct);
            if (string.IsNullOrWhiteSpace(exchangeRaw))
                return new OAuthResult(false, null, null, "Token exchange returned an empty response.");

            using var exDoc = JsonDocument.Parse(exchangeRaw);
            var er = exDoc.RootElement;
            if (er.TryGetProperty("ok", out var ok2) && ok2.ValueKind == JsonValueKind.False)
                return new OAuthResult(false, null, null, er.TryGetProperty("error", out var err2) ? err2.GetString() : "Token exchange failed.");
            var token = er.TryGetProperty("access_token", out var tokEl) ? tokEl.GetString() : null;
            var refresh = er.TryGetProperty("refresh_token", out var refEl) && refEl.ValueKind == JsonValueKind.String ? refEl.GetString() : null;
            if (string.IsNullOrWhiteSpace(token))
                return new OAuthResult(false, null, null, "No access_token returned by server.");

            return new OAuthResult(true, token, refresh, null);
        }
        catch (OperationCanceledException)
        {
            return new OAuthResult(false, null, null, "Sign-in cancelled.");
        }
        catch (Exception ex)
        {
            return new OAuthResult(false, null, null, ex.Message);
        }
        finally
        {
            try { listener.Stop(); } catch { }
        }
    }
}
