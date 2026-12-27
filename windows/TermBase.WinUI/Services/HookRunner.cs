using System.Collections.Concurrent;
using System.Diagnostics;

namespace TermBase.WinUI.Services;

/// <summary>
/// Executes pre-connect and post-disconnect session hooks with a guaranteed teardown ledger
/// matching apple/Sources/TermBaseKit/HookRunner.swift.
/// </summary>
public sealed class HookRunner
{
    private readonly ConcurrentDictionary<string, string> _teardownLedger = new();

    public Task RunPreConnectAsync(string sessionId, string? preScript, string? postScript)
    {
        if (!string.IsNullOrWhiteSpace(postScript))
        {
            _teardownLedger[sessionId] = postScript.Trim();
        }
        if (string.IsNullOrWhiteSpace(preScript))
        {
            return Task.CompletedTask;
        }
        return RunScriptAsync(preScript.Trim());
    }

    public void TeardownSession(string sessionId)
    {
        if (_teardownLedger.TryRemove(sessionId, out var postScript) && !string.IsNullOrWhiteSpace(postScript))
        {
            _ = RunScriptAsync(postScript);
        }
    }

    public void TeardownAll()
    {
        foreach (var kv in _teardownLedger.ToArray())
        {
            if (_teardownLedger.TryRemove(kv.Key, out var script) && !string.IsNullOrWhiteSpace(script))
            {
                try { RunScriptSync(script, timeoutMs: 4000); } catch { }
            }
        }
    }

    private static Task RunScriptAsync(string script)
    {
        return Task.Run(() => RunScriptSync(script, timeoutMs: 15000));
    }

    private static void RunScriptSync(string script, int timeoutMs)
    {
        try
        {
            var psi = new ProcessStartInfo
            {
                FileName = "powershell.exe",
                Arguments = $"-NoProfile -NonInteractive -WindowStyle Hidden -Command \"{script.Replace("\"", "\\\"")}\"",
                UseShellExecute = false,
                CreateNoWindow = true,
                RedirectStandardOutput = true,
                RedirectStandardError = true,
            };
            using var proc = Process.Start(psi);
            proc?.WaitForExit(timeoutMs);
        }
        catch { }
    }
}
