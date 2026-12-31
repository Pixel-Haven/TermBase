using System.Diagnostics;
using System.Net.Http;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Text;
using System.Text.Json;
using TermBase.WinUI.Interop;

namespace TermBase.WinUI.Services;

public enum OtaUpdatePhase
{
    Idle,
    Checking,
    UpToDate,
    Disabled,
    Available,
    Downloading,
    Verifying,
    ReadyToInstall,
    Failed,
}

public sealed record OtaArtifactInfo(
    string Filename,
    string DownloadUrl,
    string Sha256,
    long SizeBytes,
    string? SizeHuman,
    string? Platform,
    string? Arch);

public sealed record OtaCheckResult(
    bool UpdateAvailable,
    bool UpdatesDisabled,
    string Message,
    string LatestVersion,
    int BuildNumber,
    string ReleaseNotes,
    OtaArtifactInfo? Artifact,
    bool SignatureVerified,
    string SigningKid);

/// <summary>
/// Clean-room Ed25519-verified OTA self-updater for TermBase Windows (1:1 parity with macOS TermBaseUpdater).
/// Queries /v2/updates/latest via Rust tb-cloud-api (Ed25519 JWKS verification), streams and SHA-256 verifies
/// the signed Inno Setup installer (.exe) or portable (.zip), and runs a detached silent in-place update + relaunch.
/// </summary>
public static class TermBaseUpdaterService
{
    private static readonly HttpClient DownloadHttp = new()
    {
        Timeout = TimeSpan.FromMinutes(10),
    };

    public static string CurrentArch =>
        RuntimeInformation.ProcessArchitecture == Architecture.Arm64 ? "arm64" : "x64";

    public static string? ValidateUpdateOrigin(string raw)
    {
        if (!Uri.TryCreate(raw.Trim(), UriKind.Absolute, out var uri))
        {
            return null;
        }
        var host = uri.Host.ToLowerInvariant();
        var isLoopback = host is "localhost" or "127.0.0.1" or "::1";
        if (uri.Scheme == Uri.UriSchemeHttps || (uri.Scheme == Uri.UriSchemeHttp && isLoopback))
        {
            return raw.Trim().TrimEnd('/');
        }
        return null;
    }

    public static async Task<OtaCheckResult> CheckForUpdatesAsync(
        string serverOrigin,
        string currentVersion,
        int currentBuild)
    {
        var normalized = ValidateUpdateOrigin(serverOrigin)
            ?? throw new InvalidOperationException("Update server origin must use HTTPS (or loopback HTTP for local development).");

        var rawJson = await Task.Run(() =>
            NativeBridge.ConsumeString(NativeBridge.UpdatesCheckVerifiedJson(
                normalized,
                "windows",
                CurrentArch,
                currentVersion,
                (ulong)Math.Max(0, currentBuild),
                null)))
            ?? throw new InvalidOperationException("Failed to contact update service.");

        using var doc = JsonDocument.Parse(rawJson);
        var root = doc.RootElement;
        if (root.TryGetProperty("error", out var errProp))
        {
            throw new InvalidOperationException(errProp.GetString() ?? "Failed to check for updates.");
        }

        var sigVerified = root.TryGetProperty("signature_verified", out var sv) && sv.ValueKind == JsonValueKind.True;
        var resp = root.TryGetProperty("response", out var respEl) && respEl.ValueKind == JsonValueKind.Object
            ? respEl
            : root;

        var updateAvailable = resp.TryGetProperty("update_available", out var av) && av.ValueKind == JsonValueKind.True;
        var updatesDisabled = resp.TryGetProperty("updates_disabled", out var ud) && ud.ValueKind == JsonValueKind.True;
        var message = resp.TryGetProperty("message", out var msg) && msg.ValueKind == JsonValueKind.String ? msg.GetString() ?? "" : "";
        var latestVersion = resp.TryGetProperty("latest_version", out var lv) && lv.ValueKind == JsonValueKind.String ? lv.GetString() ?? currentVersion : currentVersion;
        var buildNumber = resp.TryGetProperty("build_number", out var bn) && bn.ValueKind == JsonValueKind.Number && bn.TryGetInt32(out var bnVal) ? bnVal : currentBuild;
        var releaseNotes = resp.TryGetProperty("release_notes", out var rn) && rn.ValueKind == JsonValueKind.String ? rn.GetString() ?? "" : "";
        var signingKid = resp.TryGetProperty("signing_kid", out var kid) && kid.ValueKind == JsonValueKind.String ? kid.GetString() ?? "" : "";

        OtaArtifactInfo? artifact = null;
        if (resp.TryGetProperty("artifact", out var artEl) && artEl.ValueKind == JsonValueKind.Object)
        {
            var filename = artEl.TryGetProperty("filename", out var fn) && fn.ValueKind == JsonValueKind.String ? fn.GetString() ?? "" : "";
            var dlUrl = artEl.TryGetProperty("download_url", out var du) && du.ValueKind == JsonValueKind.String ? du.GetString() ?? "" : "";
            var sha = artEl.TryGetProperty("sha256", out var sh) && sh.ValueKind == JsonValueKind.String ? sh.GetString() ?? "" : "";
            var sizeBytes = artEl.TryGetProperty("size_bytes", out var sb) && sb.ValueKind == JsonValueKind.Number && sb.TryGetInt64(out var sbVal) ? sbVal : 0L;
            var sizeHuman = artEl.TryGetProperty("size_human", out var shh) && shh.ValueKind == JsonValueKind.String ? shh.GetString() : null;
            var plat = artEl.TryGetProperty("platform", out var pl) && pl.ValueKind == JsonValueKind.String ? pl.GetString() : null;
            var arch = artEl.TryGetProperty("arch", out var ar) && ar.ValueKind == JsonValueKind.String ? ar.GetString() : null;
            if (!string.IsNullOrWhiteSpace(dlUrl))
            {
                artifact = new OtaArtifactInfo(filename, dlUrl, sha, sizeBytes, sizeHuman, plat, arch);
            }
        }

        return new OtaCheckResult(
            updateAvailable,
            updatesDisabled,
            message,
            latestVersion,
            buildNumber,
            releaseNotes,
            artifact,
            sigVerified,
            signingKid);
    }

    public static async Task<string> DownloadAndStageUpdateAsync(
        OtaCheckResult check,
        string currentVersion,
        Action<double, long, long> onProgress,
        Action<string> onStage,
        CancellationToken ct = default)
    {
        var artifact = check.Artifact
            ?? throw new InvalidOperationException("Update response does not contain a Windows installer artifact.");

        if (ValidateUpdateOrigin(artifact.DownloadUrl) is null)
        {
            throw new InvalidOperationException("Refused insecure non-HTTPS update download URL.");
        }

        var expectedHash = artifact.Sha256.Trim().ToLowerInvariant();
        if (expectedHash.Length != 64)
        {
            throw new InvalidOperationException("Update manifest is missing a valid 64-character SHA-256 checksum.");
        }

        var safeFileName = Path.GetFileName(artifact.Filename);
        if (string.IsNullOrWhiteSpace(safeFileName))
        {
            safeFileName = "TermBase-update-setup.exe";
        }
        var lower = safeFileName.ToLowerInvariant();
        if (!lower.EndsWith(".exe", StringComparison.Ordinal) && !lower.EndsWith(".zip", StringComparison.Ordinal))
        {
            throw new InvalidOperationException($"Expected Windows .exe installer or .zip archive, got {safeFileName}.");
        }

        var stagingRoot = Path.Combine(Path.GetTempPath(), $"TermBaseUpdate-{Guid.NewGuid():N}");
        Directory.CreateDirectory(stagingRoot);
        var stagedFile = Path.Combine(stagingRoot, safeFileName);

        try
        {
            using var req = new HttpRequestMessage(HttpMethod.Get, artifact.DownloadUrl);
            req.Headers.TryAddWithoutValidation("User-Agent", $"TermBase-Windows/{currentVersion}");

            using var resp = await DownloadHttp.SendAsync(req, HttpCompletionOption.ResponseHeadersRead, ct);
            if (!resp.IsSuccessStatusCode)
            {
                throw new InvalidOperationException($"Download failed with HTTP {(int)resp.StatusCode}.");
            }

            var expectedTotal = Math.Max(resp.Content.Headers.ContentLength ?? 0L, artifact.SizeBytes);

            using (var netStream = await resp.Content.ReadAsStreamAsync(ct))
            using (var fileStream = new FileStream(stagedFile, FileMode.Create, FileAccess.Write, FileShare.None, 65_536, useAsync: true))
            using (var hasher = IncrementalHash.CreateHash(HashAlgorithmName.SHA256))
            {
                var buffer = new byte[65_536];
                long received = 0;
                long lastReported = 0;

                while (true)
                {
                    var read = await netStream.ReadAsync(buffer.AsMemory(0, buffer.Length), ct);
                    if (read <= 0) break;

                    await fileStream.WriteAsync(buffer.AsMemory(0, read), ct);
                    hasher.AppendData(buffer, 0, read);
                    received += read;

                    if (received - lastReported >= 131_072)
                    {
                        lastReported = received;
                        var frac = expectedTotal > 0 ? Math.Min(1.0, (double)received / expectedTotal) : 0.0;
                        onProgress(frac, received, expectedTotal);
                    }
                }

                await fileStream.FlushAsync(ct);
                onProgress(1.0, received, Math.Max(received, expectedTotal));

                onStage("Verifying SHA-256 checksum…");
                var actualHash = Convert.ToHexString(hasher.GetHashAndReset()).ToLowerInvariant();
                if (!string.Equals(actualHash, expectedHash, StringComparison.Ordinal))
                {
                    throw new InvalidOperationException(
                        $"SHA-256 mismatch! Expected {expectedHash[..16]}…, got {actualHash[..16]}….");
                }
            }

            onStage("Validating Windows package header…");
            var header = new byte[2];
            using (var fs = File.OpenRead(stagedFile))
            {
                if (await fs.ReadAsync(header.AsMemory(0, 2), ct) < 2)
                {
                    throw new InvalidOperationException("Downloaded package is truncated or empty.");
                }
            }

            if (lower.EndsWith(".exe", StringComparison.Ordinal))
            {
                if (header[0] != (byte)'M' || header[1] != (byte)'Z')
                {
                    throw new InvalidOperationException("Downloaded installer is not a valid Windows executable.");
                }
            }
            else if (lower.EndsWith(".zip", StringComparison.Ordinal))
            {
                if (header[0] != (byte)'P' || header[1] != (byte)'K')
                {
                    throw new InvalidOperationException("Downloaded update archive is not a valid ZIP file.");
                }
            }

            return stagedFile;
        }
        catch
        {
            try { Directory.Delete(stagingRoot, recursive: true); } catch { }
            throw;
        }
    }

    public static void LaunchSelfInstallAndRelaunch(string stagedFilePath)
    {
        if (!File.Exists(stagedFilePath))
        {
            throw new FileNotFoundException("Staged update file was not found.", stagedFilePath);
        }

        var installDir = AppContext.BaseDirectory.TrimEnd('\\', '/');
        var stageRoot = Path.GetDirectoryName(stagedFilePath)
            ?? throw new InvalidOperationException("Invalid staged update path.");
        var oldPid = Environment.ProcessId;

        var localAppData = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
        var userProfile = Environment.GetFolderPath(Environment.SpecialFolder.UserProfile);
        var isPerUser =
            (!string.IsNullOrEmpty(localAppData) && installDir.StartsWith(localAppData, StringComparison.OrdinalIgnoreCase)) ||
            (!string.IsNullOrEmpty(userProfile) && installDir.StartsWith(userProfile, StringComparison.OrdinalIgnoreCase));

        var logsDir = Path.Combine(localAppData, "TermBase", "Logs");
        Directory.CreateDirectory(logsDir);
        var otaLog = Path.Combine(logsDir, "ota-update.log");
        var innoLog = Path.Combine(logsDir, "inno-ota.log");

        var scriptPath = Path.Combine(stageRoot, "apply_ota_update.ps1");
        var isExe = stagedFilePath.EndsWith(".exe", StringComparison.OrdinalIgnoreCase);

        static string PsQuote(string s) => "'" + s.Replace("'", "''") + "'";

        var scopeArg = isPerUser ? "/CURRENTUSER" : "/ALLUSERS";
        var script = new StringBuilder();
        script.AppendLine("$ErrorActionPreference = 'Stop'");
        script.AppendLine($"$OldPid = {oldPid}");
        script.AppendLine($"$Staged = {PsQuote(stagedFilePath)}");
        script.AppendLine($"$InstallDir = {PsQuote(installDir)}");
        script.AppendLine($"$StageRoot = {PsQuote(stageRoot)}");
        script.AppendLine($"$OtaLog = {PsQuote(otaLog)}");
        script.AppendLine($"$InnoLog = {PsQuote(innoLog)}");
        script.AppendLine("function Write-Log([string]$msg) {");
        script.AppendLine("  $line = \"[$(Get-Date -Format 'yyyy-MM-ddTHH:mm:ssZ')] $msg\"");
        script.AppendLine("  Add-Content -Path $OtaLog -Value $line -ErrorAction SilentlyContinue");
        script.AppendLine("}");
        script.AppendLine("try {");
        script.AppendLine("Write-Log \"Starting TermBase Windows OTA update (OldPid=$OldPid, InstallDir=$InstallDir, Staged=$Staged)\"");
        script.AppendLine("for ($i = 0; $i -lt 75; $i++) {");
        script.AppendLine("  $p = Get-Process -Id $OldPid -ErrorAction SilentlyContinue");
        script.AppendLine("  if (-not $p) { break }");
        script.AppendLine("  if ($i -eq 50) { Write-Log 'Old process still running at 10s; requesting close'; Stop-Process -Id $OldPid -ErrorAction SilentlyContinue }");
        script.AppendLine("  if ($i -eq 74) { Write-Log 'Old process still running at 15s; forcing exit'; Stop-Process -Id $OldPid -Force -ErrorAction SilentlyContinue }");
        script.AppendLine("  Start-Sleep -Milliseconds 200");
        script.AppendLine("}");
        script.AppendLine("Start-Sleep -Milliseconds 350");

        if (isExe)
        {
            script.AppendLine($"$argLine = \"/VERYSILENT /SP- /SUPPRESSMSGBOXES /NORESTART /CLOSEAPPLICATIONS \"\"/DIR=$InstallDir\"\" {scopeArg} \"\"/LOG=$InnoLog\"\"\"");
            script.AppendLine("Write-Log \"Running Inno Setup silently: $Staged $argLine\"");
            script.AppendLine("$proc = Start-Process -FilePath $Staged -ArgumentList $argLine -Wait -PassThru");
            script.AppendLine("Write-Log \"Inno Setup exited with code $($proc.ExitCode)\"");
            script.AppendLine("if ($proc.ExitCode -ne 0) { throw \"Installer exited with code $($proc.ExitCode)\" }");
        }
        else
        {
            script.AppendLine("$extractDir = Join-Path $StageRoot 'extracted'");
            script.AppendLine("Expand-Archive -Path $Staged -DestinationPath $extractDir -Force");
            script.AppendLine("$exeHit = Get-ChildItem -Path $extractDir -Filter 'TermBase.exe' -Recurse | Select-Object -First 1");
            script.AppendLine("if (-not $exeHit) { throw 'Extracted archive did not contain TermBase.exe' }");
            script.AppendLine("$srcRoot = $exeHit.Directory.FullName");
            script.AppendLine("Write-Log \"Swapping portable files from $srcRoot into $InstallDir\"");
            script.AppendLine("Copy-Item -Path (Join-Path $srcRoot '*') -Destination $InstallDir -Recurse -Force");
        }

        script.AppendLine("$targetExe = Join-Path $InstallDir 'TermBase.exe'");
        script.AppendLine("if (-not (Test-Path $targetExe)) {");
        script.AppendLine("  $fallback = Join-Path $env:LOCALAPPDATA 'Programs\\TermBase\\TermBase.exe'");
        script.AppendLine("  if (Test-Path $fallback) { $targetExe = $fallback }");
        script.AppendLine("}");
        script.AppendLine("if (Test-Path $targetExe) {");
        script.AppendLine("  Write-Log \"Relaunching $targetExe\"");
        script.AppendLine("  Start-Process -FilePath $targetExe -WorkingDirectory (Split-Path $targetExe -Parent)");
        script.AppendLine("} else {");
        script.AppendLine("  Write-Log \"WARNING: TermBase.exe not found after update at $targetExe\"");
        script.AppendLine("}");
        script.AppendLine("Start-Sleep -Seconds 2");
        script.AppendLine("Remove-Item -Path $StageRoot -Recurse -Force -ErrorAction SilentlyContinue");
        script.AppendLine("} catch {");
        script.AppendLine("  Write-Log \"ERROR: $($_.Exception.Message)\"");
        script.AppendLine("}");

        File.WriteAllText(scriptPath, script.ToString(), new UTF8Encoding(encoderShouldEmitUTF8Identifier: true));

        var psi = new ProcessStartInfo
        {
            FileName = "powershell.exe",
            Arguments = $"-NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File \"{scriptPath}\"",
            UseShellExecute = false,
            CreateNoWindow = true,
            WorkingDirectory = Path.GetTempPath(),
        };
        Process.Start(psi);
    }

    public static string FormatBytes(long bytes)
    {
        if (bytes < 0) bytes = 0;
        string[] units = ["B", "KB", "MB", "GB"];
        double val = bytes;
        var idx = 0;
        while (val >= 1024 && idx < units.Length - 1)
        {
            val /= 1024.0;
            idx++;
        }
        return idx == 0 ? $"{bytes} B" : $"{val:0.0} {units[idx]}";
    }
}
