using System.Net.Http;
using System.Runtime.InteropServices.WindowsRuntime;
using System.Text.Json;
using System.Text.Json.Nodes;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Media.Imaging;
using TermBase.WinUI.Interop;
using Windows.ApplicationModel.DataTransfer;
using Windows.ApplicationModel.DataTransfer.DragDrop;
using Windows.Security.Credentials;
using Windows.System;
using Windows.UI;

namespace TermBase.WinUI;

public sealed partial class MainWindow : Window
{
    private const string AppVersion = "0.1.0";
    private const int AppBuildNumber = 12;
    private const string VaultResourceName = "app.termbase.cloud";
    private static readonly HttpClient UpdateHttp = new() { Timeout = TimeSpan.FromSeconds(12) };
    private string _serverOrigin = "https://api.termbase.app";
    private string _currentSection = "Hosts";
    private string? _activeGroupId = null;
    private string _activeVaultScope = "personal";
    private bool _suppressVaultSelectorEvent = false;
    private bool _cardGridMode = true;
    private string? _accessToken = null;
    private string _cachedAccountEmail = "";
    private string _syncStatusSummary = "Local Vault";
    private nint _rdpHandle = nint.Zero;
    private ulong _lastRdpGen = ulong.MaxValue;
    private uint _rdpRemoteWidth = 1280;
    private uint _rdpRemoteHeight = 800;
    private bool _rdpConnected = false;
    private byte _rdpPressedButton = 0;
    private ushort _rdpLastResizeW = 0;
    private ushort _rdpLastResizeH = 0;
    private string _rdpLastLabel = "";
    private string _rdpLastHostId = "";
    private string _rdpLastAddr = "";
    private ushort _rdpLastPort = 3389;
    private string _rdpLastUser = "";
    private WriteableBitmap? _rdpBitmap;
    private readonly DispatcherTimer _rdpTimer;
    private readonly List<JsonElement> _groups = new();
    private readonly List<JsonElement> _hosts = new();
    private readonly List<JsonElement> _keychainItems = new();
    private readonly List<JsonElement> _tunnels = new();
    private readonly List<JsonElement> _snippets = new();
    private readonly List<JsonElement> _workspaces = new();
    private readonly List<CloudOrgRecord> _orgs = new();
    private readonly List<CloudTeamRecord> _teams = new();
    private readonly List<CloudScopeRecord> _syncScopes = new();

    private sealed record CloudOrgRecord(string Id, string Name, string Slug, string Role);
    private sealed record CloudTeamRecord(string Id, string OrgId, string? ParentTeamId, string Name, string Role);
    private sealed record CloudScopeRecord(string Scope, string Role, long Epoch, long Horizon, bool Stopped);
    private sealed record CloudUiCache(string Origin, string Email, List<CloudOrgRecord>? Orgs = null, List<CloudTeamRecord>? Teams = null);

    public MainWindow()
    {
        LoadPersistedCloudSession();
        InitializeComponent();
        ExtendsContentIntoTitleBar = true;
        SetTitleBar(TopDragRegion);
        _rdpTimer = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(33) };
        _rdpTimer.Tick += OnRdpFrameTick;
        Closed += (_, _) => CloseActiveRdp();
        var abi = NativeBridge.AbiVersion();
        if (!string.IsNullOrEmpty(_cachedAccountEmail))
        {
            SidebarAccountTitle.Text = _cachedAccountEmail;
            SyncBadgeText.Text = "Synced · Encrypted";
        }
        else if (_accessToken is not null)
        {
            SidebarAccountTitle.Text = "Signed In";
            SyncBadgeText.Text = "Synced · Encrypted";
        }
        var acctSuffix = string.IsNullOrEmpty(_cachedAccountEmail)
            ? (_accessToken is not null ? " · Signed in" : "")
            : $" · {_cachedAccountEmail}";
        TerminalStatusText.Text = $"TermBase · SSH, SFTP & RDP Ready{acctSuffix}";
        RebuildVaultSelector();
        MigrateAllLegacyWindowsVaultSecrets();
        PromoteDirectHostSecretsIntoKeychain();
        LoadVaultHosts();
        RenderSection();
        _ = CheckForUpdatesAsync(interactive: false);
        if (!string.IsNullOrWhiteSpace(_accessToken))
        {
            _ = RefreshCloudWorkspaceAsync();
        }
    }

    private string EffectiveWriteVaultScope => _activeVaultScope == "all" ? "personal" : _activeVaultScope;

    private bool MatchesActiveVault(JsonElement item)
    {
        if (_activeVaultScope == "all") return true;
        var vid = item.TryGetProperty("vault_id", out var vEl) && vEl.ValueKind == JsonValueKind.String
            ? vEl.GetString()
            : null;
        var norm = string.IsNullOrWhiteSpace(vid) ? "personal" : vid;
        return string.Equals(norm, _activeVaultScope, StringComparison.Ordinal);
    }

    private void SavePersistedCloudCache()
    {
        try
        {
            var dir = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "TermBase");
            Directory.CreateDirectory(dir);
            var cache = new CloudUiCache(_serverOrigin, _cachedAccountEmail, _orgs.ToList(), _teams.ToList());
            File.WriteAllText(Path.Combine(dir, "cloud_ui_cache.json"), JsonSerializer.Serialize(cache));
        }
        catch { }
    }

    private void RebuildVaultSelector()
    {
        if (VaultScopeSelector is null) return;
        _suppressVaultSelectorEvent = true;
        try
        {
            VaultScopeSelector.Items.Clear();
            VaultScopeSelector.Items.Add(new ComboBoxItem { Content = "All Vaults", Tag = "all" });
            VaultScopeSelector.Items.Add(new ComboBoxItem { Content = "Personal Vault", Tag = "personal" });
            foreach (var org in _orgs)
            {
                VaultScopeSelector.Items.Add(new ComboBoxItem { Content = $"🏢 {org.Name} ({org.Role})", Tag = $"org:{org.Id}" });
            }
            foreach (var team in _teams)
            {
                VaultScopeSelector.Items.Add(new ComboBoxItem { Content = $"👥 {team.Name}", Tag = $"team:{team.Id}" });
            }
            VaultScopeSelector.Items.Add(new ComboBoxItem { Content = "Manage Orgs & Teams…", Tag = "manage" });

            var matchIdx = 1;
            for (var i = 0; i < VaultScopeSelector.Items.Count; i++)
            {
                if (VaultScopeSelector.Items[i] is ComboBoxItem ci && string.Equals(ci.Tag as string, _activeVaultScope, StringComparison.Ordinal))
                {
                    matchIdx = i;
                    break;
                }
            }
            VaultScopeSelector.SelectedIndex = matchIdx;
        }
        finally
        {
            _suppressVaultSelectorEvent = false;
        }
    }

    private async Task RefreshCloudWorkspaceAsync()
    {
        var token = _accessToken;
        if (string.IsNullOrWhiteSpace(token)) return;
        var origin = _serverOrigin;
        SyncBadgeText.Text = "Syncing vaults…";
        try
        {
            var result = await Task.Run(() =>
            {
                var meRaw = NativeBridge.ConsumeString(NativeBridge.CloudGetMeJson(origin, token));
                if (string.IsNullOrWhiteSpace(meRaw)) return (ok: false, email: "", orgs: new List<CloudOrgRecord>(), teams: new List<CloudTeamRecord>(), scopes: new List<CloudScopeRecord>(), pulled: 0, pushed: 0);
                string email = "";
                using (var meDoc = JsonDocument.Parse(meRaw))
                {
                    if (meDoc.RootElement.TryGetProperty("ok", out var okEl) && !okEl.GetBoolean())
                        return (ok: false, email: "", orgs: new List<CloudOrgRecord>(), teams: new List<CloudTeamRecord>(), scopes: new List<CloudScopeRecord>(), pulled: 0, pushed: 0);
                    if (meDoc.RootElement.TryGetProperty("email", out var emEl) && emEl.ValueKind == JsonValueKind.String)
                        email = emEl.GetString() ?? "";
                }
                if (string.IsNullOrWhiteSpace(email))
                    return (ok: false, email: "", orgs: new List<CloudOrgRecord>(), teams: new List<CloudTeamRecord>(), scopes: new List<CloudScopeRecord>(), pulled: 0, pushed: 0);

                // Parse GET /v2/orgs ("organizations" + "caller_role", with fallback to "orgs" + "role")
                var fetchedOrgs = new List<CloudOrgRecord>();
                var orgsRaw = NativeBridge.ConsumeString(NativeBridge.CloudListOrgsJson(origin, token));
                if (!string.IsNullOrWhiteSpace(orgsRaw))
                {
                    using var orgsDoc = JsonDocument.Parse(orgsRaw);
                    JsonElement arrEl = default;
                    if ((orgsDoc.RootElement.TryGetProperty("organizations", out arrEl) || orgsDoc.RootElement.TryGetProperty("orgs", out arrEl)) && arrEl.ValueKind == JsonValueKind.Array)
                    {
                        foreach (var row in arrEl.EnumerateArray())
                        {
                            var oid = row.TryGetProperty("id", out var iEl) ? iEl.GetString() : null;
                            var oname = row.TryGetProperty("name", out var nEl) ? nEl.GetString() : null;
                            if (string.IsNullOrWhiteSpace(oid) || string.IsNullOrWhiteSpace(oname)) continue;
                            var oslug = row.TryGetProperty("slug", out var sEl) ? sEl.GetString() ?? "" : "";
                            var orole = row.TryGetProperty("caller_role", out var crEl) && crEl.ValueKind == JsonValueKind.String
                                ? crEl.GetString() ?? "member"
                                : (row.TryGetProperty("role", out var rEl) && rEl.ValueKind == JsonValueKind.String ? rEl.GetString() ?? "member" : "member");
                            fetchedOrgs.Add(new CloudOrgRecord(oid, oname, oslug, orole));
                        }
                    }
                }

                // Fetch nested teams for every organization
                var fetchedTeams = new List<CloudTeamRecord>();
                foreach (var org in fetchedOrgs)
                {
                    var detRaw = NativeBridge.ConsumeString(NativeBridge.CloudGetOrgJson(origin, token, org.Id));
                    if (string.IsNullOrWhiteSpace(detRaw)) continue;
                    using var detDoc = JsonDocument.Parse(detRaw);
                    if (detDoc.RootElement.TryGetProperty("teams", out var tArr) && tArr.ValueKind == JsonValueKind.Array)
                    {
                        foreach (var tRow in tArr.EnumerateArray())
                        {
                            var tid = tRow.TryGetProperty("id", out var iEl) ? iEl.GetString() : null;
                            var tname = tRow.TryGetProperty("name", out var nEl) ? nEl.GetString() : null;
                            if (string.IsNullOrWhiteSpace(tid) || string.IsNullOrWhiteSpace(tname)) continue;
                            var pid = tRow.TryGetProperty("parent_team_id", out var pEl) && pEl.ValueKind == JsonValueKind.String ? pEl.GetString() : null;
                            var trole = tRow.TryGetProperty("caller_role", out var crEl) && crEl.ValueKind == JsonValueKind.String
                                ? crEl.GetString() ?? "member"
                                : (tRow.TryGetProperty("role", out var rEl) && rEl.ValueKind == JsonValueKind.String ? rEl.GetString() ?? "member" : "member");
                            fetchedTeams.Add(new CloudTeamRecord(tid, org.Id, pid, tname, trole));
                        }
                    }
                }

                // Register this Windows installation via POST /v2/devices (persisted inside AES-256-GCM vault)
                var devKeyAccount = $"device-identity:{origin}";
                var devJsonStr = GetVaultSecret("cloud", devKeyAccount);
                if (string.IsNullOrWhiteSpace(devJsonStr))
                {
                    devJsonStr = NativeBridge.ConsumeString(NativeBridge.CloudGenerateDeviceKeysJson());
                    if (!string.IsNullOrWhiteSpace(devJsonStr))
                        SetVaultSecret("cloud", devKeyAccount, devJsonStr);
                }
                string? dskSeedB64 = null;
                if (!string.IsNullOrWhiteSpace(devJsonStr))
                {
                    try
                    {
                        using var devDoc = JsonDocument.Parse(devJsonStr);
                        var dr = devDoc.RootElement;
                        dskSeedB64 = dr.TryGetProperty("dsk_seed_b64", out var sEl) ? sEl.GetString() : null;
                        var regObj = new JsonObject
                        {
                            ["machine_id_hash"] = dr.TryGetProperty("machine_id_hash", out var mEl) ? mEl.GetString() ?? "" : "",
                            ["install_id"] = dr.TryGetProperty("install_id", out var iiEl) ? iiEl.GetString() ?? "" : "",
                            ["platform"] = "windows",
                            ["name"] = Environment.MachineName,
                            ["app_version"] = AppVersion,
                            ["os_version"] = Environment.OSVersion.VersionString,
                            ["key_device_id"] = dr.TryGetProperty("key_device_id", out var kEl) ? kEl.GetString() ?? "" : "",
                            ["dsk_public_key_b64"] = dr.TryGetProperty("dsk_public_key_b64", out var dpEl) ? dpEl.GetString() ?? "" : "",
                            ["dek_public_key_b64"] = dr.TryGetProperty("dek_public_key_b64", out var epEl) ? epEl.GetString() ?? "" : ""
                        };
                        _ = NativeBridge.ConsumeString(NativeBridge.CloudRegisterDeviceJson(origin, token, regObj.ToJsonString()));
                    }
                    catch { }
                }

                // List sync scopes and pull/push org & team records
                var fetchedScopes = new List<CloudScopeRecord>();
                var scopesRaw = NativeBridge.ConsumeString(NativeBridge.CloudListSyncScopesJson(origin, token));
                if (!string.IsNullOrWhiteSpace(scopesRaw))
                {
                    using var scDoc = JsonDocument.Parse(scopesRaw);
                    if (scDoc.RootElement.TryGetProperty("scopes", out var sArr) && sArr.ValueKind == JsonValueKind.Array)
                    {
                        foreach (var row in sArr.EnumerateArray())
                        {
                            var scName = row.TryGetProperty("scope", out var sEl) ? sEl.GetString() : null;
                            if (string.IsNullOrWhiteSpace(scName)) continue;
                            var scRole = row.TryGetProperty("role", out var rEl) ? rEl.GetString() ?? "member" : "member";
                            var scEpoch = row.TryGetProperty("epoch", out var eEl) && eEl.TryGetInt64(out var ep) ? ep : 1;
                            var scHorizon = row.TryGetProperty("horizon", out var hEl) && hEl.TryGetInt64(out var hz) ? hz : 0;
                            var scStopped = row.TryGetProperty("stopped", out var stEl) && stEl.GetBoolean();
                            fetchedScopes.Add(new CloudScopeRecord(scName, scRole, scEpoch, scHorizon, scStopped));
                        }
                    }
                }

                var pulledCount = 0;
                var pushedCount = 0;
                var vaultObj = LoadOrCreateVaultObject();
                var groupsArr = vaultObj["groups"] as JsonArray ?? new JsonArray();
                var hostsArr = vaultObj["hosts"] as JsonArray ?? new JsonArray();
                vaultObj["groups"] = groupsArr;
                vaultObj["hosts"] = hostsArr;
                var vaultChanged = false;

                foreach (var sc in fetchedScopes.Where(s => !s.Stopped))
                {
                    var serverVersions = new Dictionary<string, long>(StringComparer.Ordinal);
                    var pullRaw = NativeBridge.ConsumeString(NativeBridge.CloudSyncPullJson(origin, token, sc.Scope, null));
                    if (!string.IsNullOrWhiteSpace(pullRaw))
                    {
                        try
                        {
                            using var pDoc = JsonDocument.Parse(pullRaw);
                            if (pDoc.RootElement.TryGetProperty("records", out var recs) && recs.ValueKind == JsonValueKind.Array)
                            {
                                foreach (var rec in recs.EnumerateArray())
                                {
                                    var kind = rec.TryGetProperty("kind", out var kEl) ? kEl.GetString() ?? "" : "";
                                    var rid = rec.TryGetProperty("record_id", out var rEl) ? rEl.GetString() ?? "" : "";
                                    var ver = rec.TryGetProperty("version", out var vEl) && vEl.TryGetInt64(out var vv) ? vv : 0;
                                    var del = rec.TryGetProperty("deleted", out var dEl) && dEl.GetBoolean();
                                    serverVersions[$"{kind}|{rid}"] = ver;
                                    if (del || !rec.TryGetProperty("fields", out var fEl) || fEl.ValueKind != JsonValueKind.Object) continue;
                                    var node = JsonNode.Parse(fEl.GetRawText()) as JsonObject;
                                    if (node is null) continue;
                                    node["id"] = rid;
                                    node["vault_id"] = sc.Scope;
                                    var targetArr = kind == "group" ? groupsArr : (kind == "host" ? hostsArr : null);
                                    if (targetArr is null) continue;
                                    var existingIdx = -1;
                                    for (var i = 0; i < targetArr.Count; i++)
                                    {
                                        if (string.Equals(targetArr[i]?["id"]?.GetValue<string>(), rid, StringComparison.Ordinal))
                                        {
                                            existingIdx = i;
                                            break;
                                        }
                                    }
                                    if (existingIdx >= 0) targetArr[existingIdx] = node;
                                    else targetArr.Add(node);
                                    pulledCount++;
                                    vaultChanged = true;
                                }
                            }
                        }
                        catch { }
                    }

                    if (!string.Equals(sc.Role, "readonly", StringComparison.OrdinalIgnoreCase) && !string.IsNullOrWhiteSpace(dskSeedB64))
                    {
                        var changes = new JsonArray();
                        foreach (var gNode in groupsArr)
                        {
                            if (gNode is not JsonObject gObj) continue;
                            var gid = gObj["id"]?.GetValue<string>() ?? "";
                            var gvid = gObj["vault_id"]?.GetValue<string>();
                            if (!string.Equals(string.IsNullOrWhiteSpace(gvid) ? "personal" : gvid, sc.Scope, StringComparison.Ordinal)) continue;
                            var patch = gObj.DeepClone().AsObject();
                            patch.Remove("id");
                            serverVersions.TryGetValue($"group|{gid}", out var bVer);
                            changes.Add(new JsonObject { ["kind"] = "group", ["record_id"] = gid, ["base_version"] = bVer, ["op"] = "merge_patch", ["patch"] = patch });
                        }
                        foreach (var hNode in hostsArr)
                        {
                            if (hNode is not JsonObject hObj) continue;
                            var hid = hObj["id"]?.GetValue<string>() ?? "";
                            var proto = hObj["protocol"]?.GetValue<string>() ?? "";
                            if (string.Equals(proto, "local_pty", StringComparison.OrdinalIgnoreCase)) continue;
                            var hvid = hObj["vault_id"]?.GetValue<string>();
                            if (!string.Equals(string.IsNullOrWhiteSpace(hvid) ? "personal" : hvid, sc.Scope, StringComparison.Ordinal)) continue;
                            var patch = hObj.DeepClone().AsObject();
                            patch.Remove("id");
                            patch.Remove("pre_connect_hook");
                            patch.Remove("post_disconnect_hook");
                            serverVersions.TryGetValue($"host|{hid}", out var bVer);
                            changes.Add(new JsonObject { ["kind"] = "host", ["record_id"] = hid, ["base_version"] = bVer, ["op"] = "merge_patch", ["patch"] = patch });
                        }
                        if (changes.Count > 0)
                        {
                            var pushBody = new JsonObject { ["epoch"] = sc.Epoch, ["changes"] = changes };
                            var pushRaw = NativeBridge.ConsumeString(NativeBridge.CloudSyncPushJson(origin, token, dskSeedB64, sc.Scope, pushBody.ToJsonString()));
                            if (!string.IsNullOrWhiteSpace(pushRaw))
                            {
                                try
                                {
                                    using var pushDoc = JsonDocument.Parse(pushRaw);
                                    if (pushDoc.RootElement.TryGetProperty("results", out var resArr) && resArr.ValueKind == JsonValueKind.Array)
                                    {
                                        foreach (var r in resArr.EnumerateArray())
                                        {
                                            if (r.TryGetProperty("status", out var st) && st.GetString() == "applied") pushedCount++;
                                        }
                                    }
                                }
                                catch { }
                            }
                        }
                    }
                }
                if (vaultChanged)
                {
                    _ = NativeBridge.ConsumeString(NativeBridge.StorageSaveJson(null, vaultObj.ToJsonString()));
                }
                return (ok: true, email, orgs: fetchedOrgs, teams: fetchedTeams, scopes: fetchedScopes, pulled: pulledCount, pushed: pushedCount);
            });

            if (result.ok)
            {
                _cachedAccountEmail = result.email;
                _orgs.Clear();
                _orgs.AddRange(result.orgs);
                _teams.Clear();
                _teams.AddRange(result.teams);
                _syncScopes.Clear();
                _syncScopes.AddRange(result.scopes);
                _syncStatusSummary = $"Synced · {_orgs.Count} org(s), {_teams.Count} team(s) · ↑{result.pushed} ↓{result.pulled}";
                SidebarAccountTitle.Text = _cachedAccountEmail;
                SyncBadgeText.Text = _syncStatusSummary;
                SavePersistedCloudCache();
                RebuildVaultSelector();
                LoadVaultHosts();
                RenderSection();
            }
            else
            {
                SyncBadgeText.Text = "Offline · cached vault";
            }
        }
        catch
        {
            SyncBadgeText.Text = "Offline · cached vault";
        }
    }

    private static bool SetVaultSecret(string ns, string account, string value)
    {
        var raw = NativeBridge.ConsumeString(NativeBridge.SecretSetJson(null, ns, account, value));
        if (string.IsNullOrWhiteSpace(raw)) return false;
        try
        {
            using var doc = JsonDocument.Parse(raw);
            return doc.RootElement.TryGetProperty("ok", out var okEl) && okEl.GetBoolean();
        }
        catch { return false; }
    }

    private static string? GetVaultSecret(string ns, string account)
    {
        var raw = NativeBridge.ConsumeString(NativeBridge.SecretGetJson(null, ns, account));
        if (string.IsNullOrWhiteSpace(raw)) return null;
        try
        {
            using var doc = JsonDocument.Parse(raw);
            if (doc.RootElement.TryGetProperty("value", out var vEl) && vEl.ValueKind == JsonValueKind.String)
                return vEl.GetString();
        }
        catch { }
        return null;
    }

    private static void DeleteVaultSecret(string ns, string account)
    {
        _ = NativeBridge.ConsumeString(NativeBridge.SecretDeleteJson(null, ns, account));
    }

    private void LoadPersistedCloudSession()
    {
        try
        {
            var path = Path.Combine(
                Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
                "TermBase",
                "cloud_ui_cache.json");
            if (File.Exists(path))
            {
                var cache = JsonSerializer.Deserialize<CloudUiCache>(File.ReadAllText(path));
                if (cache is not null)
                {
                    if (!string.IsNullOrWhiteSpace(cache.Origin)) _serverOrigin = cache.Origin.Trim();
                    _cachedAccountEmail = cache.Email ?? "";
                    if (cache.Orgs is not null)
                    {
                        _orgs.Clear();
                        _orgs.AddRange(cache.Orgs);
                    }
                    if (cache.Teams is not null)
                    {
                        _teams.Clear();
                        _teams.AddRange(cache.Teams);
                    }
                }
            }
            var selfHostedTok = GetVaultSecret("cloud", "oauth-access-token");
            if (!string.IsNullOrWhiteSpace(selfHostedTok))
            {
                _accessToken = selfHostedTok;
                return;
            }
            // One-time silent migration from legacy Windows Credential Manager into TermBase AES-256-GCM vault
            var vault = new PasswordVault();
            var cred = vault.Retrieve(VaultResourceName, _serverOrigin);
            cred.RetrievePassword();
            if (!string.IsNullOrWhiteSpace(cred.Password))
            {
                _accessToken = cred.Password;
                if (SetVaultSecret("cloud", "oauth-access-token", cred.Password))
                {
                    try { vault.Remove(cred); } catch { }
                }
            }
        }
        catch
        {
            // No persisted session yet
        }
    }

    private void MigrateAllLegacyWindowsVaultSecrets()
    {
        try
        {
            var vault = new PasswordVault();
            var all = vault.RetrieveAll();
            foreach (var cred in all)
            {
                if (!cred.Resource.StartsWith("app.termbase.", StringComparison.OrdinalIgnoreCase)) continue;
                try
                {
                    cred.RetrievePassword();
                    if (string.IsNullOrEmpty(cred.Password)) continue;
                    var ns = cred.Resource.Equals("app.termbase.cloud", StringComparison.OrdinalIgnoreCase)
                        ? "cloud"
                        : (cred.Resource.Equals("app.termbase.ai", StringComparison.OrdinalIgnoreCase) ? "ai" : "host-secrets");
                    var acct = cred.Resource.Equals("app.termbase.cloud", StringComparison.OrdinalIgnoreCase)
                        ? "oauth-access-token"
                        : cred.UserName;
                    if (SetVaultSecret(ns, acct, cred.Password))
                    {
                        try { vault.Remove(cred); } catch { }
                    }
                }
                catch { }
            }
        }
        catch { }
    }

    private void PromoteDirectHostSecretsIntoKeychain()
    {
        try
        {
            var vaultObj = LoadOrCreateVaultObject();
            var hostsArr = vaultObj["hosts"] as JsonArray;
            if (hostsArr is null) return;
            var kcArr = vaultObj["keychain_items"] as JsonArray ?? new JsonArray();
            vaultObj["keychain_items"] = kcArr;
            var changed = false;

            foreach (var hNode in hostsArr)
            {
                if (hNode is not JsonObject hObj) continue;
                var hid = hObj["id"]?.GetValue<string>() ?? "";
                if (string.IsNullOrWhiteSpace(hid)) continue;
                var existingKc = hObj["keychain_item_id"]?.GetValue<string>();
                if (!string.IsNullOrWhiteSpace(existingKc) && kcArr.Any(k => string.Equals(k?["id"]?.GetValue<string>(), existingKc, StringComparison.Ordinal)))
                    continue;

                var pw = GetVaultSecret("host-secrets", $"host:{hid}:password");
                var key = string.IsNullOrEmpty(pw) ? GetVaultSecret("host-secrets", $"host:{hid}:key") : null;
                var secret = !string.IsNullOrEmpty(pw) ? pw : key;
                if (string.IsNullOrEmpty(secret)) continue;

                var kind = !string.IsNullOrEmpty(pw) ? "password" : (secret.Contains("RSA PRIVATE KEY") ? "rsa" : "ed25519");
                var huser = hObj["username"]?.GetValue<string>() ?? "";
                var hlabel = hObj["label"]?.GetValue<string>() ?? "Host";
                var hvault = hObj["vault_id"]?.GetValue<string>() ?? "personal";

                string? matchedId = null;
                foreach (var kNode in kcArr)
                {
                    if (kNode is not JsonObject kObj) continue;
                    var kid = kObj["id"]?.GetValue<string>() ?? "";
                    var kkind = kObj["kind"]?.GetValue<string>() ?? "";
                    var kuser = kObj["default_username"]?.GetValue<string>() ?? "";
                    if (string.Equals(kkind, kind, StringComparison.OrdinalIgnoreCase) &&
                        string.Equals(kuser, huser, StringComparison.OrdinalIgnoreCase) &&
                        string.Equals(GetVaultSecret("host-secrets", $"key:{kid}"), secret, StringComparison.Ordinal))
                    {
                        matchedId = kid;
                        break;
                    }
                }
                if (matchedId is null)
                {
                    matchedId = $"kc-{Guid.NewGuid():N}";
                    if (!SetVaultSecret("host-secrets", $"key:{matchedId}", secret)) continue;
                    var kLabel = string.IsNullOrWhiteSpace(huser)
                        ? $"{hlabel} ({(kind == "password" ? "Password" : kind.ToUpperInvariant())})"
                        : $"{huser} ({(kind == "password" ? "Password" : kind.ToUpperInvariant())})";
                    var kObj = new JsonObject
                    {
                        ["id"] = matchedId,
                        ["vault_id"] = hvault,
                        ["label"] = kLabel,
                        ["kind"] = kind,
                        ["hardware_backed"] = false
                    };
                    if (!string.IsNullOrWhiteSpace(huser)) kObj["default_username"] = huser;
                    kcArr.Add(kObj);
                }
                hObj["keychain_item_id"] = matchedId;
                if (!string.IsNullOrEmpty(pw)) DeleteVaultSecret("host-secrets", $"host:{hid}:password");
                else DeleteVaultSecret("host-secrets", $"host:{hid}:key");
                changed = true;
            }
            if (changed)
            {
                _ = NativeBridge.ConsumeString(NativeBridge.StorageSaveJson(null, vaultObj.ToJsonString()));
            }
        }
        catch { }
    }

    private string? ResolveHostPassword(string hostId)
    {
        var direct = GetVaultSecret("host-secrets", $"host:{hostId}:password");
        if (!string.IsNullOrEmpty(direct)) return direct;
        foreach (var h in _hosts)
        {
            if (h.TryGetProperty("id", out var idEl) && idEl.GetString() == hostId &&
                h.TryGetProperty("keychain_item_id", out var kcEl) && kcEl.ValueKind == JsonValueKind.String)
            {
                var kcId = kcEl.GetString();
                if (!string.IsNullOrEmpty(kcId))
                {
                    var item = _keychainItems.FirstOrDefault(k => k.TryGetProperty("id", out var ki) && ki.GetString() == kcId);
                    if (item.ValueKind == JsonValueKind.Object &&
                        item.TryGetProperty("kind", out var kk) && kk.GetString() == "password")
                    {
                        return GetVaultSecret("host-secrets", $"key:{kcId}");
                    }
                }
            }
        }
        return null;
    }

    private string? ResolveHostKeyPem(string hostId)
    {
        var direct = GetVaultSecret("host-secrets", $"host:{hostId}:key");
        if (!string.IsNullOrEmpty(direct)) return direct;
        foreach (var h in _hosts)
        {
            if (h.TryGetProperty("id", out var idEl) && idEl.GetString() == hostId &&
                h.TryGetProperty("keychain_item_id", out var kcEl) && kcEl.ValueKind == JsonValueKind.String)
            {
                var kcId = kcEl.GetString();
                if (!string.IsNullOrEmpty(kcId))
                {
                    var item = _keychainItems.FirstOrDefault(k => k.TryGetProperty("id", out var ki) && ki.GetString() == kcId);
                    if (item.ValueKind == JsonValueKind.Object &&
                        item.TryGetProperty("kind", out var kk) && kk.GetString() != "password")
                    {
                        return GetVaultSecret("host-secrets", $"key:{kcId}");
                    }
                }
            }
        }
        return null;
    }

    private void LoadVaultHosts()
    {
        _groups.Clear();
        _hosts.Clear();
        _keychainItems.Clear();
        _tunnels.Clear();
        _snippets.Clear();
        _workspaces.Clear();
        var raw = NativeBridge.ConsumeString(NativeBridge.StorageLoadJson(null));
        if (string.IsNullOrWhiteSpace(raw)) return;
        try
        {
            using var doc = JsonDocument.Parse(raw);
            if (doc.RootElement.TryGetProperty("groups", out var gArr) && gArr.ValueKind == JsonValueKind.Array)
            {
                foreach (var g in gArr.EnumerateArray()) _groups.Add(g.Clone());
            }
            if (doc.RootElement.TryGetProperty("hosts", out var arr) && arr.ValueKind == JsonValueKind.Array)
            {
                foreach (var item in arr.EnumerateArray()) _hosts.Add(item.Clone());
            }
            if (doc.RootElement.TryGetProperty("keychain_items", out var kcArr) && kcArr.ValueKind == JsonValueKind.Array)
            {
                foreach (var item in kcArr.EnumerateArray()) _keychainItems.Add(item.Clone());
            }
            if (doc.RootElement.TryGetProperty("tunnels", out var tArr) && tArr.ValueKind == JsonValueKind.Array)
            {
                foreach (var item in tArr.EnumerateArray()) _tunnels.Add(item.Clone());
            }
            if (doc.RootElement.TryGetProperty("snippets", out var sArr) && sArr.ValueKind == JsonValueKind.Array)
            {
                foreach (var item in sArr.EnumerateArray()) _snippets.Add(item.Clone());
            }
            if (doc.RootElement.TryGetProperty("workspaces", out var wArr) && wArr.ValueKind == JsonValueKind.Array)
            {
                foreach (var item in wArr.EnumerateArray()) _workspaces.Add(item.Clone());
            }
        }
        catch (JsonException)
        {
            // Ignore corrupt JSON gracefully and display empty list state.
        }
    }

    private void RenderSection()
    {
        CloseActiveRdp();
        RdpHostPanel.Visibility = Visibility.Collapsed;
        MainScrollViewer.Visibility = Visibility.Visible;
        MainContentPanel.Children.Clear();
        ActiveTabTitle.Text = _currentSection;

        if (_currentSection == "Hosts")
        {
            MainScrollViewer.ContextFlyout = BuildEmptyAreaContextFlyout();
            var query = SearchBox.Text?.Trim().ToLowerInvariant() ?? string.Empty;
            var isSearching = !string.IsNullOrEmpty(query);

            // Breadcrumb bar when inside a group (also a drop target: Drop = Move, Ctrl+Drop = Duplicate)
            if (!string.IsNullOrEmpty(_activeGroupId) && !isSearching)
            {
                var crumbs = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, Margin = new Thickness(0, 0, 0, 8) };
                var backBtn = new Button { Content = "← All Hosts", Background = Solid("#232323"), Foreground = Solid("#22C55E"), Padding = new Thickness(10, 4, 10, 4), AllowDrop = true };
                backBtn.Click += (_, _) => { _activeGroupId = null; RenderSection(); };
                backBtn.DragOver += (_, args) =>
                {
                    var isCtrl = args.Modifiers.HasFlag(DragDropModifiers.Control);
                    args.AcceptedOperation = isCtrl ? DataPackageOperation.Copy : DataPackageOperation.Move;
                    args.DragUIOverride.Caption = isCtrl ? "Duplicate into All Hosts" : "Move to All Hosts";
                };
                backBtn.Drop += async (_, args) =>
                {
                    if (!args.DataView.Contains(StandardDataFormats.Text)) return;
                    var text = await args.DataView.GetTextAsync();
                    if (!text.StartsWith("termbase-host:", StringComparison.Ordinal)) return;
                    var hid = text["termbase-host:".Length..];
                    if (args.Modifiers.HasFlag(DragDropModifiers.Control))
                        DuplicateHost(hid, null, useSourceGroup: false);
                    else
                        MoveHostToGroup(hid, null);
                };
                crumbs.Children.Add(backBtn);
                var activeName = _groups
                    .Where(g => g.TryGetProperty("id", out var idEl) && idEl.GetString() == _activeGroupId)
                    .Select(g => g.TryGetProperty("name", out var nEl) ? nEl.GetString() : "Group")
                    .FirstOrDefault() ?? "Group";
                crumbs.Children.Add(new TextBlock { Text = $"›  {activeName}", Foreground = Solid("#E5E5E5"), FontWeight = Microsoft.UI.Text.FontWeights.SemiBold, VerticalAlignment = VerticalAlignment.Center });
                MainContentPanel.Children.Add(crumbs);
            }

            // Termius-style Groups Card Grid (Drop Target: Move / Ctrl+Drop Duplicate + Right-click Menu)
            var visibleGroups = new List<JsonElement>();
            foreach (var g in _groups)
            {
                if (!MatchesActiveVault(g)) continue;
                var name = g.TryGetProperty("name", out var nEl) ? nEl.GetString() ?? "" : "";
                var parent = g.TryGetProperty("parent_group_id", out var pEl) ? pEl.GetString() : null;
                if (isSearching)
                {
                    if (name.ToLowerInvariant().Contains(query)) visibleGroups.Add(g);
                }
                else if (string.Equals(parent, _activeGroupId, StringComparison.Ordinal))
                {
                    visibleGroups.Add(g);
                }
            }

            if (visibleGroups.Count > 0)
            {
                MainContentPanel.Children.Add(new TextBlock
                {
                    Text = $"GROUPS ({visibleGroups.Count})",
                    Foreground = Solid("#8E8E8E"),
                    FontSize = 11,
                    FontWeight = Microsoft.UI.Text.FontWeights.Bold,
                    Margin = new Thickness(0, 2, 0, 4)
                });
                var gGrid = MakeCardRows(visibleGroups.Select(g =>
                {
                    var gid = g.TryGetProperty("id", out var idEl) ? idEl.GetString() ?? "" : "";
                    var gname = g.TryGetProperty("name", out var nEl) ? nEl.GetString() ?? "Group" : "Group";
                    var hostCount = _hosts.Count(h =>
                        h.TryGetProperty("group_id", out var hg) &&
                        (string.Equals(hg.GetString(), gid, StringComparison.Ordinal) ||
                         string.Equals(hg.GetString(), gname, StringComparison.OrdinalIgnoreCase)));
                    var btn = new Button
                    {
                        HorizontalAlignment = HorizontalAlignment.Stretch,
                        HorizontalContentAlignment = HorizontalAlignment.Left,
                        Background = Solid("#232323"),
                        BorderBrush = Solid("#333333"),
                        BorderThickness = new Thickness(1),
                        CornerRadius = new CornerRadius(10),
                        Padding = new Thickness(14, 12, 14, 12),
                        AllowDrop = true
                    };
                    var box = new StackPanel { Spacing = 3 };
                    box.Children.Add(new TextBlock { Text = $"📁  {gname}", Foreground = Solid("#E5E5E5"), FontWeight = Microsoft.UI.Text.FontWeights.SemiBold, FontSize = 13.5 });
                    box.Children.Add(new TextBlock { Text = $"{hostCount} {(hostCount == 1 ? "host" : "hosts")}", Foreground = Solid("#8E8E8E"), FontSize = 11.5 });
                    btn.Content = box;
                    btn.Click += (_, _) => { _activeGroupId = gid; RenderSection(); };
                    btn.DragOver += (_, args) =>
                    {
                        var isCtrl = args.Modifiers.HasFlag(DragDropModifiers.Control);
                        args.AcceptedOperation = isCtrl ? DataPackageOperation.Copy : DataPackageOperation.Move;
                        args.DragUIOverride.Caption = isCtrl ? $"Duplicate into {gname}" : $"Move to {gname}";
                    };
                    btn.Drop += async (_, args) =>
                    {
                        if (!args.DataView.Contains(StandardDataFormats.Text)) return;
                        var text = await args.DataView.GetTextAsync();
                        if (!text.StartsWith("termbase-host:", StringComparison.Ordinal)) return;
                        var hid = text["termbase-host:".Length..];
                        if (args.Modifiers.HasFlag(DragDropModifiers.Control))
                            DuplicateHost(hid, gid, useSourceGroup: false);
                        else
                            MoveHostToGroup(hid, gid);
                    };
                    var gMenu = new MenuFlyout();
                    var mOpen = new MenuFlyoutItem { Text = "Open Folder" };
                    mOpen.Click += (_, _) => { _activeGroupId = gid; RenderSection(); };
                    var mNewConn = new MenuFlyoutItem { Text = "New Connection in Folder…" };
                    mNewConn.Click += (_, _) => { _activeGroupId = gid; OnNewHostClick(this, new RoutedEventArgs()); };
                    var mNewSub = new MenuFlyoutItem { Text = "New Subfolder…" };
                    mNewSub.Click += (_, _) => { _activeGroupId = gid; OnNewGroupClick(this, new RoutedEventArgs()); };
                    var mDel = new MenuFlyoutItem { Text = "Delete Folder" };
                    mDel.Click += (_, _) => DeleteGroupById(gid);
                    gMenu.Items.Add(mOpen);
                    gMenu.Items.Add(mNewConn);
                    gMenu.Items.Add(mNewSub);
                    gMenu.Items.Add(new MenuFlyoutSeparator());
                    gMenu.Items.Add(mDel);
                    btn.ContextFlyout = gMenu;
                    return (FrameworkElement)btn;
                }).ToList(), columns: 3);
                MainContentPanel.Children.Add(gGrid);
            }

            // Filter hosts for current vault scope, group, or search
            var visibleHosts = new List<JsonElement>();
            foreach (var h in _hosts)
            {
                if (!MatchesActiveVault(h)) continue;
                var label = h.TryGetProperty("label", out var l) ? l.GetString() ?? "host" : "host";
                var addr = h.TryGetProperty("address", out var a) ? a.GetString() ?? "" : "";
                var hgid = h.TryGetProperty("group_id", out var hg) ? hg.GetString() : null;
                if (isSearching)
                {
                    if (label.ToLowerInvariant().Contains(query) || addr.ToLowerInvariant().Contains(query))
                        visibleHosts.Add(h);
                }
                else if (!string.IsNullOrEmpty(_activeGroupId))
                {
                    var activeName = _groups
                        .Where(g => g.TryGetProperty("id", out var idEl) && idEl.GetString() == _activeGroupId)
                        .Select(g => g.TryGetProperty("name", out var nEl) ? nEl.GetString() : null)
                        .FirstOrDefault();
                    if (string.Equals(hgid, _activeGroupId, StringComparison.Ordinal) ||
                        (!string.IsNullOrEmpty(activeName) && string.Equals(hgid, activeName, StringComparison.OrdinalIgnoreCase)))
                        visibleHosts.Add(h);
                }
                else
                {
                    var belongsToGroup = !string.IsNullOrEmpty(hgid) && _groups.Any(g =>
                        (g.TryGetProperty("id", out var idEl) && string.Equals(idEl.GetString(), hgid, StringComparison.Ordinal)) ||
                        (g.TryGetProperty("name", out var nEl) && string.Equals(nEl.GetString(), hgid, StringComparison.OrdinalIgnoreCase)));
                    if (!belongsToGroup) visibleHosts.Add(h);
                }
            }

            if (visibleGroups.Count == 0 && visibleHosts.Count == 0)
            {
                MainContentPanel.Children.Add(MakeMutedText("No saved hosts here yet. Click + New Group or + New Host to add an SSH, RDP, Mosh, Serial, or Local PTY connection."));
                return;
            }

            if (visibleHosts.Count > 0)
            {
                MainContentPanel.Children.Add(new TextBlock
                {
                    Text = $"HOSTS ({visibleHosts.Count})",
                    Foreground = Solid("#8E8E8E"),
                    FontSize = 11,
                    FontWeight = Microsoft.UI.Text.FontWeights.Bold,
                    Margin = new Thickness(0, 8, 0, 4)
                });
                var hostElements = visibleHosts.Select(h => BuildHostCardElement(h)).ToList();
                MainContentPanel.Children.Add(_cardGridMode ? MakeCardRows(hostElements, columns: 3) : MakeCardRows(hostElements, columns: 1));
            }
            return;
        }

        if (_currentSection == "Org & Team Vaults")
        {
            var hdr = new Grid { Margin = new Thickness(0, 0, 0, 8) };
            hdr.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            hdr.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            var hdrText = new StackPanel { Spacing = 2 };
            hdrText.Children.Add(new TextBlock { Text = "Organizations & Nested Team Vaults", Foreground = Solid("#E5E5E5"), FontSize = 16, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold });
            hdrText.Children.Add(MakeMutedText(string.IsNullOrEmpty(_accessToken)
                ? "Sign in with Google, Email/Passkey, or Desktop Token to unlock Organization & Team E2EE vaults."
                : $"Signed in as {(string.IsNullOrEmpty(_cachedAccountEmail) ? _serverOrigin : _cachedAccountEmail)} · {_syncStatusSummary}"));
            Grid.SetColumn(hdrText, 0);
            hdr.Children.Add(hdrText);

            var actions = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, VerticalAlignment = VerticalAlignment.Center };
            if (string.IsNullOrEmpty(_accessToken))
            {
                var signBtn = new Button { Content = "Sign In", Background = Solid("#22C55E"), Foreground = Solid("#0D0D0D"), FontWeight = Microsoft.UI.Text.FontWeights.SemiBold };
                signBtn.Click += OnOpenAccountClick;
                actions.Children.Add(signBtn);
            }
            else
            {
                var refreshBtn = new Button { Content = "Sync & Refresh", Background = Solid("#232323"), BorderBrush = Solid("#333333"), BorderThickness = new Thickness(1), Foreground = Solid("#E5E5E5") };
                refreshBtn.Click += async (_, _) => await RefreshCloudWorkspaceAsync();
                actions.Children.Add(refreshBtn);
            }
            Grid.SetColumn(actions, 1);
            hdr.Children.Add(actions);
            MainContentPanel.Children.Add(hdr);

            if (!string.IsNullOrEmpty(_accessToken))
            {
                MainContentPanel.Children.Add(new TextBlock { Text = $"ORGANIZATIONS ({_orgs.Count})", Foreground = Solid("#8E8E8E"), FontSize = 11, FontWeight = Microsoft.UI.Text.FontWeights.Bold, Margin = new Thickness(0, 6, 0, 4) });
                if (_orgs.Count == 0)
                {
                    MainContentPanel.Children.Add(MakeMutedText("No organizations yet. Create one in account.termbase.app and click Sync & Refresh."));
                }
                else
                {
                    foreach (var org in _orgs)
                    {
                        var scope = $"org:{org.Id}";
                        var isActive = string.Equals(_activeVaultScope, scope, StringComparison.Ordinal);
                        var row = new Grid();
                        row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
                        row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
                        var info = new StackPanel { Spacing = 2 };
                        info.Children.Add(new TextBlock { Text = $"{org.Name}  ({org.Role.ToUpperInvariant()})", Foreground = Solid("#E5E5E5"), FontSize = 13.5, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold });
                        info.Children.Add(MakeMutedText($"Slug: {org.Slug} · Scope: {scope}"));
                        Grid.SetColumn(info, 0);
                        row.Children.Add(info);
                        var switchBtn = new Button
                        {
                            Content = isActive ? "Active Vault" : "Switch Vault",
                            Background = Solid(isActive ? "#134E2A" : "#22C55E"),
                            Foreground = Solid(isActive ? "#22C55E" : "#0D0D0D"),
                            FontWeight = Microsoft.UI.Text.FontWeights.SemiBold,
                            VerticalAlignment = VerticalAlignment.Center
                        };
                        switchBtn.Click += (_, _) =>
                        {
                            _activeVaultScope = scope;
                            _activeGroupId = null;
                            RebuildVaultSelector();
                            _currentSection = "Hosts";
                            RenderSection();
                        };
                        Grid.SetColumn(switchBtn, 1);
                        row.Children.Add(switchBtn);
                        MainContentPanel.Children.Add(new Border
                        {
                            Background = Solid("#232323"),
                            BorderBrush = Solid(isActive ? "#22C55E" : "#333333"),
                            BorderThickness = new Thickness(1),
                            CornerRadius = new CornerRadius(9),
                            Padding = new Thickness(14, 10, 14, 10),
                            Child = row
                        });
                    }
                }

                MainContentPanel.Children.Add(new TextBlock { Text = $"NESTED TEAMS ({_teams.Count})", Foreground = Solid("#8E8E8E"), FontSize = 11, FontWeight = Microsoft.UI.Text.FontWeights.Bold, Margin = new Thickness(0, 10, 0, 4) });
                if (_teams.Count == 0)
                {
                    MainContentPanel.Children.Add(MakeMutedText("No nested teams yet."));
                }
                else
                {
                    foreach (var team in _teams)
                    {
                        var scope = $"team:{team.Id}";
                        var isActive = string.Equals(_activeVaultScope, scope, StringComparison.Ordinal);
                        var row = new Grid();
                        row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
                        row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
                        var info = new StackPanel { Spacing = 2 };
                        info.Children.Add(new TextBlock { Text = team.Name, Foreground = Solid("#E5E5E5"), FontSize = 13, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold });
                        info.Children.Add(MakeMutedText($"Role: {team.Role} · Scope: {scope}"));
                        Grid.SetColumn(info, 0);
                        row.Children.Add(info);
                        var switchBtn = new Button
                        {
                            Content = isActive ? "Active Vault" : "Switch Vault",
                            Background = Solid(isActive ? "#134E2A" : "#22C55E"),
                            Foreground = Solid(isActive ? "#22C55E" : "#0D0D0D"),
                            FontWeight = Microsoft.UI.Text.FontWeights.SemiBold,
                            VerticalAlignment = VerticalAlignment.Center
                        };
                        switchBtn.Click += (_, _) =>
                        {
                            _activeVaultScope = scope;
                            _activeGroupId = null;
                            RebuildVaultSelector();
                            _currentSection = "Hosts";
                            RenderSection();
                        };
                        Grid.SetColumn(switchBtn, 1);
                        row.Children.Add(switchBtn);
                        MainContentPanel.Children.Add(new Border
                        {
                            Background = Solid("#232323"),
                            BorderBrush = Solid(isActive ? "#22C55E" : "#333333"),
                            BorderThickness = new Thickness(1),
                            CornerRadius = new CornerRadius(9),
                            Padding = new Thickness(14, 10, 14, 10),
                            Child = row
                        });
                    }
                }
            }
            return;
        }

        if (_currentSection == "Keychain")
        {
            RenderKeychainSection();
            return;
        }
        if (_currentSection == "Port Forwarding")
        {
            RenderTunnelsSection();
            return;
        }
        if (_currentSection == "Snippets")
        {
            RenderSnippetsSection();
            return;
        }
        if (_currentSection == "Workspaces")
        {
            RenderWorkspacesSection();
            return;
        }
        if (_currentSection == "Known Hosts")
        {
            RenderKnownHostsSection();
            return;
        }
        if (_currentSection == "SFTP")
        {
            RenderSftpSection();
            return;
        }
    }

    private Button MakeIconActionButton(string glyph, string tooltip, string fgHex = "#E5E5E5", string bgHex = "#1E1E1E", bool accent = false)
    {
        var b = new Button
        {
            Content = new FontIcon { Glyph = glyph, FontSize = 11 },
            Background = Solid(bgHex),
            BorderBrush = accent ? null : Solid("#333333"),
            BorderThickness = accent ? new Thickness(0) : new Thickness(1),
            Foreground = Solid(fgHex),
            Width = accent ? 30 : 28,
            Height = 26,
            Padding = new Thickness(0),
            CornerRadius = new CornerRadius(6)
        };
        ToolTipService.SetToolTip(b, tooltip);
        return b;
    }

    private void RenderKeychainSection()
    {
        var hdr = new Grid { Margin = new Thickness(0, 0, 0, 8) };
        hdr.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        hdr.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        var tbox = new StackPanel { Spacing = 2 };
        tbox.Children.Add(new TextBlock { Text = "Keychain Identities", Foreground = Solid("#E5E5E5"), FontSize = 16, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold });
        tbox.Children.Add(MakeMutedText("Reusable SSH keys and passwords encrypted inside TermBase's own AES-256-GCM vault (zero Windows Credential Manager dependency)."));
        Grid.SetColumn(tbox, 0);
        hdr.Children.Add(tbox);
        var addBtn = MakeIconActionButton("\uE710", "New Keychain Identity", "#0D0D0D", "#22C55E", accent: true);
        addBtn.Click += async (_, _) => await ShowKeychainEditorDialogAsync(null);
        Grid.SetColumn(addBtn, 1);
        hdr.Children.Add(addBtn);
        MainContentPanel.Children.Add(hdr);

        if (_keychainItems.Count == 0)
        {
            MainContentPanel.Children.Add(MakeMutedText("No Keychain identities yet. Click + to add a Password or Ed25519/RSA SSH Key."));
            return;
        }

        foreach (var item in _keychainItems)
        {
            var kid = item.TryGetProperty("id", out var idEl) ? idEl.GetString() ?? "" : "";
            var label = item.TryGetProperty("label", out var lEl) ? lEl.GetString() ?? "Identity" : "Identity";
            var kind = item.TryGetProperty("kind", out var kEl) ? kEl.GetString() ?? "password" : "password";
            var user = item.TryGetProperty("default_username", out var uEl) ? uEl.GetString() ?? "any user" : "any user";

            var row = new Grid();
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            var meta = new StackPanel { Spacing = 2 };
            meta.Children.Add(new TextBlock { Text = label, Foreground = Solid("#E5E5E5"), FontSize = 13.5, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold });
            meta.Children.Add(MakeMutedText($"{kind.ToUpperInvariant()} · {user} · AES-256-GCM Vault"));
            Grid.SetColumn(meta, 0);
            row.Children.Add(meta);

            var acts = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 6, VerticalAlignment = VerticalAlignment.Center };
            var detBtn = MakeIconActionButton("\uE946", "View Details & Reveal Secret");
            detBtn.Click += async (_, _) => await ShowKeychainDetailsDialogAsync(kid, label, kind, user);
            var editBtn = MakeIconActionButton("\uE70F", "Edit Identity");
            editBtn.Click += async (_, _) => await ShowKeychainEditorDialogAsync(item);
            var delBtn = MakeIconActionButton("\uE74D", "Delete Identity", "#E5484D");
            delBtn.Click += (_, _) => DeleteKeychainItemById(kid);
            acts.Children.Add(detBtn);
            acts.Children.Add(editBtn);
            acts.Children.Add(delBtn);
            Grid.SetColumn(acts, 1);
            row.Children.Add(acts);

            MainContentPanel.Children.Add(new Border
            {
                Background = Solid("#232323"),
                BorderBrush = Solid("#333333"),
                BorderThickness = new Thickness(1),
                CornerRadius = new CornerRadius(9),
                Padding = new Thickness(14, 10, 14, 10),
                Child = row
            });
        }
    }

    private async Task ShowKeychainDetailsDialogAsync(string kid, string label, string kind, string user)
    {
        var secret = GetVaultSecret("host-secrets", $"key:{kid}") ?? "(empty)";
        var panel = new StackPanel { Spacing = 8, MinWidth = 420 };
        panel.Children.Add(MakeMutedText($"Type: {kind.ToUpperInvariant()}  ·  Default User: {user}  ·  AES-256-GCM"));
        var secBox = new TextBox { Header = "Stored Secret", Text = new string('•', Math.Clamp(secret.Length, 12, 24)), IsReadOnly = true, FontFamily = new FontFamily("Consolas") };
        var revealChk = new CheckBox { Content = "Reveal secret" };
        revealChk.Checked += (_, _) => secBox.Text = secret;
        revealChk.Unchecked += (_, _) => secBox.Text = new string('•', Math.Clamp(secret.Length, 12, 24));
        panel.Children.Add(secBox);
        panel.Children.Add(revealChk);
        var dlg = new ContentDialog { Title = label, Content = panel, CloseButtonText = "Done", XamlRoot = RootGrid.XamlRoot };
        await dlg.ShowAsync();
    }

    private async Task ShowKeychainEditorDialogAsync(JsonElement? existing)
    {
        var labelBox = new TextBox { Header = "Identity Label", PlaceholderText = "e.g. Production Deploy Key" };
        var kindCombo = new ComboBox { Header = "Type", HorizontalAlignment = HorizontalAlignment.Stretch };
        var kinds = new[] { ("password", "Password"), ("ed25519", "Ed25519 SSH Key"), ("rsa", "RSA SSH Key") };
        foreach (var (_, t) in kinds) kindCombo.Items.Add(t);
        kindCombo.SelectedIndex = 0;
        var userBox = new TextBox { Header = "Default Username (optional)", PlaceholderText = "e.g. deploy, Administrator" };
        var secretBox = new TextBox { Header = "Secret / PEM (AES-256-GCM Vault)", AcceptsReturn = true, TextWrapping = TextWrapping.Wrap, Height = 100, FontFamily = new FontFamily("Consolas") };
        string pubOpenSsh = "";
        string fingerprint = "";

        string? existingId = null;
        if (existing is JsonElement ex)
        {
            existingId = ex.TryGetProperty("id", out var ie) ? ie.GetString() : null;
            labelBox.Text = ex.TryGetProperty("label", out var le) ? le.GetString() ?? "" : "";
            userBox.Text = ex.TryGetProperty("default_username", out var ue) ? ue.GetString() ?? "" : "";
            var ek = ex.TryGetProperty("kind", out var ke) ? ke.GetString() ?? "password" : "password";
            kindCombo.SelectedIndex = ek == "ed25519" ? 1 : (ek == "rsa" ? 2 : 0);
            if (!string.IsNullOrEmpty(existingId))
                secretBox.Text = GetVaultSecret("host-secrets", $"key:{existingId}") ?? "";
        }

        var genBtn = new Button { Content = "Generate Ed25519 Keypair", Background = Solid("#232323"), BorderBrush = Solid("#333333"), BorderThickness = new Thickness(1), Foreground = Solid("#E5E5E5") };
        genBtn.Click += (_, _) =>
        {
            var raw = NativeBridge.ConsumeString(NativeBridge.SshKeygenEd25519Json(string.IsNullOrWhiteSpace(userBox.Text) ? "termbase-windows" : userBox.Text.Trim()));
            if (!string.IsNullOrWhiteSpace(raw))
            {
                try
                {
                    using var doc = JsonDocument.Parse(raw);
                    if (doc.RootElement.TryGetProperty("ok", out var okEl) && okEl.GetBoolean())
                    {
                        kindCombo.SelectedIndex = 1;
                        secretBox.Text = doc.RootElement.TryGetProperty("private_key_pem", out var pe) ? pe.GetString() ?? "" : "";
                        pubOpenSsh = doc.RootElement.TryGetProperty("public_key_openssh", out var pu) ? pu.GetString() ?? "" : "";
                        fingerprint = doc.RootElement.TryGetProperty("fingerprint", out var fp) ? fp.GetString() ?? "" : "";
                    }
                }
                catch { }
            }
        };

        var panel = new StackPanel { Spacing = 10, MinWidth = 440 };
        panel.Children.Add(labelBox);
        panel.Children.Add(kindCombo);
        panel.Children.Add(userBox);
        panel.Children.Add(genBtn);
        panel.Children.Add(secretBox);
        var dlg = new ContentDialog
        {
            Title = existingId is null ? "New Keychain Identity" : "Edit Keychain Identity",
            Content = panel,
            PrimaryButtonText = "Save Identity",
            CloseButtonText = "Cancel",
            DefaultButton = ContentDialogButton.Primary,
            XamlRoot = RootGrid.XamlRoot
        };
        if (await dlg.ShowAsync() != ContentDialogResult.Primary) return;
        var lbl = labelBox.Text?.Trim() ?? "";
        if (string.IsNullOrWhiteSpace(lbl)) return;
        var chosenKind = kinds[Math.Clamp(kindCombo.SelectedIndex, 0, kinds.Length - 1)].Item1;
        var id = existingId ?? $"kc-{Guid.NewGuid():N}";
        if (!string.IsNullOrEmpty(secretBox.Text))
            SetVaultSecret("host-secrets", $"key:{id}", secretBox.Text);

        var vaultObj = LoadOrCreateVaultObject();
        var arr = vaultObj["keychain_items"] as JsonArray ?? new JsonArray();
        vaultObj["keychain_items"] = arr;
        for (int i = arr.Count - 1; i >= 0; i--)
            if (string.Equals(arr[i]?["id"]?.GetValue<string>(), id, StringComparison.Ordinal)) arr.RemoveAt(i);
        var node = new JsonObject
        {
            ["id"] = id,
            ["vault_id"] = EffectiveWriteVaultScope,
            ["label"] = lbl,
            ["kind"] = chosenKind,
            ["hardware_backed"] = false
        };
        if (!string.IsNullOrWhiteSpace(userBox.Text)) node["default_username"] = userBox.Text.Trim();
        if (!string.IsNullOrWhiteSpace(fingerprint)) node["public_key_fingerprint"] = fingerprint;
        if (!string.IsNullOrWhiteSpace(pubOpenSsh)) node["public_key_openssh"] = pubOpenSsh;
        arr.Add(node);
        _ = NativeBridge.ConsumeString(NativeBridge.StorageSaveJson(null, vaultObj.ToJsonString()));
        LoadVaultHosts();
        RenderSection();
    }

    private void DeleteKeychainItemById(string kid)
    {
        var vaultObj = LoadOrCreateVaultObject();
        if (vaultObj["keychain_items"] is JsonArray arr)
        {
            for (int i = arr.Count - 1; i >= 0; i--)
                if (string.Equals(arr[i]?["id"]?.GetValue<string>(), kid, StringComparison.Ordinal)) arr.RemoveAt(i);
        }
        DeleteVaultSecret("host-secrets", $"key:{kid}");
        _ = NativeBridge.ConsumeString(NativeBridge.StorageSaveJson(null, vaultObj.ToJsonString()));
        LoadVaultHosts();
        RenderSection();
    }

    private void RenderTunnelsSection()
    {
        var hdr = new Grid { Margin = new Thickness(0, 0, 0, 8) };
        hdr.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        hdr.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        var tbox = new StackPanel { Spacing = 2 };
        tbox.Children.Add(new TextBlock { Text = "Port Forwarding Rules", Foreground = Solid("#E5E5E5"), FontSize = 16, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold });
        tbox.Children.Add(MakeMutedText("Local (-L), Remote (-R), and Dynamic SOCKS5 (-D) SSH tunnels."));
        Grid.SetColumn(tbox, 0);
        hdr.Children.Add(tbox);
        var addBtn = MakeIconActionButton("\uE710", "New Port Forwarding Rule", "#0D0D0D", "#22C55E", accent: true);
        addBtn.Click += async (_, _) => await ShowTunnelEditorDialogAsync();
        Grid.SetColumn(addBtn, 1);
        hdr.Children.Add(addBtn);
        MainContentPanel.Children.Add(hdr);
        if (_tunnels.Count == 0)
        {
            MainContentPanel.Children.Add(MakeMutedText("No port forwarding rules yet. Click + to create one."));
            return;
        }
        foreach (var t in _tunnels)
        {
            var tid = t.TryGetProperty("id", out var ie) ? ie.GetString() ?? "" : "";
            var lbl = t.TryGetProperty("label", out var le) ? le.GetString() ?? "Tunnel" : "Tunnel";
            var bindP = t.TryGetProperty("bind_port", out var bp) ? bp.GetInt32() : 0;
            var tgtH = t.TryGetProperty("target_host", out var th) ? th.GetString() ?? "SOCKS5" : "SOCKS5";
            var tgtP = t.TryGetProperty("target_port", out var tp) ? tp.GetInt32() : 0;
            var row = new Grid();
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            var meta = new StackPanel { Spacing = 2 };
            meta.Children.Add(new TextBlock { Text = lbl, Foreground = Solid("#E5E5E5"), FontSize = 13.5, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold });
            meta.Children.Add(MakeMutedText($"127.0.0.1:{bindP} → {tgtH}:{tgtP}"));
            Grid.SetColumn(meta, 0);
            row.Children.Add(meta);
            var delBtn = MakeIconActionButton("\uE74D", "Delete Rule", "#E5484D");
            delBtn.Click += (_, _) =>
            {
                var v = LoadOrCreateVaultObject();
                if (v["tunnels"] is JsonArray arr)
                    for (int i = arr.Count - 1; i >= 0; i--)
                        if (string.Equals(arr[i]?["id"]?.GetValue<string>(), tid, StringComparison.Ordinal)) arr.RemoveAt(i);
                _ = NativeBridge.ConsumeString(NativeBridge.StorageSaveJson(null, v.ToJsonString()));
                LoadVaultHosts();
                RenderSection();
            };
            Grid.SetColumn(delBtn, 1);
            row.Children.Add(delBtn);
            MainContentPanel.Children.Add(new Border { Background = Solid("#232323"), BorderBrush = Solid("#333333"), BorderThickness = new Thickness(1), CornerRadius = new CornerRadius(9), Padding = new Thickness(14, 10, 14, 10), Child = row });
        }
    }

    private async Task ShowTunnelEditorDialogAsync()
    {
        var sshHosts = _hosts.Where(h => h.TryGetProperty("protocol", out var p) && p.GetString() == "ssh").ToList();
        var lblBox = new TextBox { Header = "Rule Label", PlaceholderText = "e.g. Prod Postgres" };
        var hostCombo = new ComboBox { Header = "SSH Bastion Host", HorizontalAlignment = HorizontalAlignment.Stretch };
        foreach (var h in sshHosts)
            hostCombo.Items.Add(h.TryGetProperty("label", out var l) ? l.GetString() ?? "SSH" : "SSH");
        if (hostCombo.Items.Count > 0) hostCombo.SelectedIndex = 0;
        var bpBox = new TextBox { Header = "Local Bind Port", Text = "5432" };
        var thBox = new TextBox { Header = "Target Host", Text = "127.0.0.1" };
        var tpBox = new TextBox { Header = "Target Port", Text = "5432" };
        var panel = new StackPanel { Spacing = 10, MinWidth = 400 };
        panel.Children.Add(lblBox);
        panel.Children.Add(hostCombo);
        panel.Children.Add(bpBox);
        panel.Children.Add(thBox);
        panel.Children.Add(tpBox);
        var dlg = new ContentDialog { Title = "New Port Forwarding Rule", Content = panel, PrimaryButtonText = "Save Rule", CloseButtonText = "Cancel", DefaultButton = ContentDialogButton.Primary, XamlRoot = RootGrid.XamlRoot };
        if (await dlg.ShowAsync() != ContentDialogResult.Primary) return;
        if (sshHosts.Count == 0 || string.IsNullOrWhiteSpace(lblBox.Text) || !int.TryParse(bpBox.Text, out var bp)) return;
        var hEl = sshHosts[Math.Clamp(hostCombo.SelectedIndex, 0, sshHosts.Count - 1)];
        var hid = hEl.TryGetProperty("id", out var hi) ? hi.GetString() ?? "" : "";
        var v = LoadOrCreateVaultObject();
        var arr = v["tunnels"] as JsonArray ?? new JsonArray();
        v["tunnels"] = arr;
        arr.Add(new JsonObject
        {
            ["id"] = $"tun-{Guid.NewGuid():N}",
            ["vault_id"] = EffectiveWriteVaultScope,
            ["host_id"] = hid,
            ["label"] = lblBox.Text.Trim(),
            ["direction"] = "local",
            ["bind_address"] = "127.0.0.1",
            ["bind_port"] = bp,
            ["target_host"] = thBox.Text?.Trim() ?? "127.0.0.1",
            ["target_port"] = int.TryParse(tpBox.Text, out var tp) ? tp : 5432,
            ["auto_start"] = false
        });
        _ = NativeBridge.ConsumeString(NativeBridge.StorageSaveJson(null, v.ToJsonString()));
        LoadVaultHosts();
        RenderSection();
    }

    private void RenderSnippetsSection()
    {
        var hdr = new Grid { Margin = new Thickness(0, 0, 0, 8) };
        hdr.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        hdr.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        var tbox = new StackPanel { Spacing = 2 };
        tbox.Children.Add(new TextBlock { Text = "Command Snippets", Foreground = Solid("#E5E5E5"), FontSize = 16, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold });
        tbox.Children.Add(MakeMutedText("Reusable command templates ready to copy or broadcast across panes."));
        Grid.SetColumn(tbox, 0);
        hdr.Children.Add(tbox);
        var addBtn = MakeIconActionButton("\uE710", "New Command Snippet", "#0D0D0D", "#22C55E", accent: true);
        addBtn.Click += async (_, _) => await ShowSnippetEditorDialogAsync();
        Grid.SetColumn(addBtn, 1);
        hdr.Children.Add(addBtn);
        MainContentPanel.Children.Add(hdr);
        if (_snippets.Count == 0)
        {
            MainContentPanel.Children.Add(MakeMutedText("No command snippets yet. Click + to save one."));
            return;
        }
        foreach (var s in _snippets)
        {
            var sid = s.TryGetProperty("id", out var ie) ? ie.GetString() ?? "" : "";
            var name = s.TryGetProperty("name", out var ne) ? ne.GetString() ?? "Snippet" : "Snippet";
            var body = s.TryGetProperty("body", out var be) ? be.GetString() ?? "" : "";
            var row = new Grid();
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            var meta = new StackPanel { Spacing = 2 };
            meta.Children.Add(new TextBlock { Text = name, Foreground = Solid("#E5E5E5"), FontSize = 13.5, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold });
            meta.Children.Add(MakeMutedText(body));
            Grid.SetColumn(meta, 0);
            row.Children.Add(meta);
            var delBtn = MakeIconActionButton("\uE74D", "Delete Snippet", "#E5484D");
            delBtn.Click += (_, _) =>
            {
                var v = LoadOrCreateVaultObject();
                if (v["snippets"] is JsonArray arr)
                    for (int i = arr.Count - 1; i >= 0; i--)
                        if (string.Equals(arr[i]?["id"]?.GetValue<string>(), sid, StringComparison.Ordinal)) arr.RemoveAt(i);
                _ = NativeBridge.ConsumeString(NativeBridge.StorageSaveJson(null, v.ToJsonString()));
                LoadVaultHosts();
                RenderSection();
            };
            Grid.SetColumn(delBtn, 1);
            row.Children.Add(delBtn);
            MainContentPanel.Children.Add(new Border { Background = Solid("#232323"), BorderBrush = Solid("#333333"), BorderThickness = new Thickness(1), CornerRadius = new CornerRadius(9), Padding = new Thickness(14, 10, 14, 10), Child = row });
        }
    }

    private async Task ShowSnippetEditorDialogAsync()
    {
        var nameBox = new TextBox { Header = "Snippet Name", PlaceholderText = "e.g. Disk Usage" };
        var bodyBox = new TextBox { Header = "Command Template", PlaceholderText = "df -h", AcceptsReturn = true, Height = 90, FontFamily = new FontFamily("Consolas") };
        var panel = new StackPanel { Spacing = 10, MinWidth = 420 };
        panel.Children.Add(nameBox);
        panel.Children.Add(bodyBox);
        var dlg = new ContentDialog { Title = "New Command Snippet", Content = panel, PrimaryButtonText = "Save Snippet", CloseButtonText = "Cancel", DefaultButton = ContentDialogButton.Primary, XamlRoot = RootGrid.XamlRoot };
        if (await dlg.ShowAsync() != ContentDialogResult.Primary) return;
        if (string.IsNullOrWhiteSpace(nameBox.Text) || string.IsNullOrWhiteSpace(bodyBox.Text)) return;
        var v = LoadOrCreateVaultObject();
        var arr = v["snippets"] as JsonArray ?? new JsonArray();
        v["snippets"] = arr;
        arr.Add(new JsonObject
        {
            ["id"] = $"snip-{Guid.NewGuid():N}",
            ["vault_id"] = EffectiveWriteVaultScope,
            ["name"] = nameBox.Text.Trim(),
            ["folder"] = "Ops",
            ["body"] = bodyBox.Text.Trim(),
            ["execute_immediately"] = false,
            ["tags"] = new JsonArray()
        });
        _ = NativeBridge.ConsumeString(NativeBridge.StorageSaveJson(null, v.ToJsonString()));
        LoadVaultHosts();
        RenderSection();
    }

    private void RenderWorkspacesSection()
    {
        var hdr = new Grid { Margin = new Thickness(0, 0, 0, 8) };
        hdr.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        hdr.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        var tbox = new StackPanel { Spacing = 2 };
        tbox.Children.Add(new TextBlock { Text = "Saved Workspaces", Foreground = Solid("#E5E5E5"), FontSize = 16, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold });
        tbox.Children.Add(MakeMutedText("Saved multi-pane split layouts launched via their explicit Connect button."));
        Grid.SetColumn(tbox, 0);
        hdr.Children.Add(tbox);
        var addBtn = MakeIconActionButton("\uE710", "New Split Workspace", "#0D0D0D", "#22C55E", accent: true);
        addBtn.Click += async (_, _) => await ShowWorkspaceEditorDialogAsync();
        Grid.SetColumn(addBtn, 1);
        hdr.Children.Add(addBtn);
        MainContentPanel.Children.Add(hdr);
        if (_workspaces.Count == 0)
        {
            MainContentPanel.Children.Add(MakeMutedText("No saved workspaces yet. Click + to create one."));
            return;
        }
        foreach (var w in _workspaces)
        {
            var wid = w.TryGetProperty("id", out var ie) ? ie.GetString() ?? "" : "";
            var name = w.TryGetProperty("name", out var ne) ? ne.GetString() ?? "Workspace" : "Workspace";
            var row = new Grid();
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            row.Children.Add(new TextBlock { Text = name, Foreground = Solid("#E5E5E5"), FontSize = 13.5, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold, VerticalAlignment = VerticalAlignment.Center });
            var delBtn = MakeIconActionButton("\uE74D", "Delete Workspace", "#E5484D");
            delBtn.Click += (_, _) =>
            {
                var v = LoadOrCreateVaultObject();
                if (v["workspaces"] is JsonArray arr)
                    for (int i = arr.Count - 1; i >= 0; i--)
                        if (string.Equals(arr[i]?["id"]?.GetValue<string>(), wid, StringComparison.Ordinal)) arr.RemoveAt(i);
                _ = NativeBridge.ConsumeString(NativeBridge.StorageSaveJson(null, v.ToJsonString()));
                LoadVaultHosts();
                RenderSection();
            };
            Grid.SetColumn(delBtn, 1);
            row.Children.Add(delBtn);
            MainContentPanel.Children.Add(new Border { Background = Solid("#232323"), BorderBrush = Solid("#333333"), BorderThickness = new Thickness(1), CornerRadius = new CornerRadius(9), Padding = new Thickness(14, 10, 14, 10), Child = row });
        }
    }

    private async Task ShowWorkspaceEditorDialogAsync()
    {
        var nameBox = new TextBox { Header = "Workspace Name", PlaceholderText = "e.g. Prod API + DB" };
        var hostCombo = new ComboBox { Header = "Primary Host", HorizontalAlignment = HorizontalAlignment.Stretch };
        foreach (var h in _hosts)
            hostCombo.Items.Add(h.TryGetProperty("label", out var l) ? l.GetString() ?? "Host" : "Host");
        if (hostCombo.Items.Count > 0) hostCombo.SelectedIndex = 0;
        var panel = new StackPanel { Spacing = 10, MinWidth = 400 };
        panel.Children.Add(nameBox);
        panel.Children.Add(hostCombo);
        var dlg = new ContentDialog { Title = "New Split Workspace", Content = panel, PrimaryButtonText = "Save Workspace", CloseButtonText = "Cancel", DefaultButton = ContentDialogButton.Primary, XamlRoot = RootGrid.XamlRoot };
        if (await dlg.ShowAsync() != ContentDialogResult.Primary) return;
        if (_hosts.Count == 0 || string.IsNullOrWhiteSpace(nameBox.Text)) return;
        var hEl = _hosts[Math.Clamp(hostCombo.SelectedIndex, 0, _hosts.Count - 1)];
        var hid = hEl.TryGetProperty("id", out var hi) ? hi.GetString() ?? "" : "";
        var v = LoadOrCreateVaultObject();
        var arr = v["workspaces"] as JsonArray ?? new JsonArray();
        v["workspaces"] = arr;
        arr.Add(new JsonObject
        {
            ["id"] = $"ws-{Guid.NewGuid():N}",
            ["vault_id"] = EffectiveWriteVaultScope,
            ["name"] = nameBox.Text.Trim(),
            ["root"] = new JsonObject { ["node"] = "leaf", ["pane_id"] = "p0", ["host_id"] = hid },
            ["auto_start_tunnel_ids"] = new JsonArray()
        });
        _ = NativeBridge.ConsumeString(NativeBridge.StorageSaveJson(null, v.ToJsonString()));
        LoadVaultHosts();
        RenderSection();
    }

    private void RenderKnownHostsSection()
    {
        MainContentPanel.Children.Add(new TextBlock { Text = "Verified SSH & RDP Host Fingerprints", Foreground = Solid("#E5E5E5"), FontSize = 16, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold });
        var defaultPath = NativeBridge.ConsumeString(NativeBridge.StorageDefaultPath());
        var dir = string.IsNullOrEmpty(defaultPath) ? "" : Path.GetDirectoryName(defaultPath) ?? "";
        var foundAny = false;
        foreach (var (fname, proto) in new[] { ("known_hosts.json", "SSH"), ("rdp_known_hosts.json", "RDP") })
        {
            var full = Path.Combine(dir, fname);
            if (!File.Exists(full)) continue;
            try
            {
                using var doc = JsonDocument.Parse(File.ReadAllText(full));
                var root = doc.RootElement.TryGetProperty("pins", out var pEl) && pEl.ValueKind == JsonValueKind.Object ? pEl : doc.RootElement;
                if (root.ValueKind != JsonValueKind.Object) continue;
                foreach (var prop in root.EnumerateObject())
                {
                    if (prop.Value.ValueKind != JsonValueKind.String) continue;
                    foundAny = true;
                    var key = prop.Name;
                    var fp = prop.Value.GetString() ?? "";
                    var row = new Grid();
                    row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
                    row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
                    var meta = new StackPanel { Spacing = 2 };
                    meta.Children.Add(new TextBlock { Text = $"[{proto}] {key}", Foreground = Solid("#E5E5E5"), FontFamily = new FontFamily("Consolas"), FontWeight = Microsoft.UI.Text.FontWeights.SemiBold });
                    meta.Children.Add(MakeMutedText(fp));
                    Grid.SetColumn(meta, 0);
                    row.Children.Add(meta);
                    var delBtn = MakeIconActionButton("\uE74D", "Forget Pinned Key", "#E5484D");
                    var fileCopy = full;
                    delBtn.Click += (_, _) =>
                    {
                        try
                        {
                            var node = JsonNode.Parse(File.ReadAllText(fileCopy))?.AsObject();
                            if (node?["pins"] is JsonObject pins) pins.Remove(key);
                            else node?.Remove(key);
                            if (node is not null) File.WriteAllText(fileCopy, node.ToJsonString());
                            RenderSection();
                        }
                        catch { }
                    };
                    Grid.SetColumn(delBtn, 1);
                    row.Children.Add(delBtn);
                    MainContentPanel.Children.Add(new Border { Background = Solid("#232323"), BorderBrush = Solid("#333333"), BorderThickness = new Thickness(1), CornerRadius = new CornerRadius(9), Padding = new Thickness(14, 10, 14, 10), Child = row });
                }
            }
            catch { }
        }
        if (!foundAny)
            MainContentPanel.Children.Add(MakeMutedText("No pinned SSH or RDP host keys yet."));
    }

    private void RenderSftpSection()
    {
        MainContentPanel.Children.Add(new TextBlock { Text = "SFTP File Browser", Foreground = Solid("#E5E5E5"), FontSize = 16, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold });
        var sshHosts = _hosts.Where(h => h.TryGetProperty("protocol", out var p) && p.GetString() == "ssh").ToList();
        var bar = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        var hostCombo = new ComboBox { Width = 240 };
        foreach (var h in sshHosts)
            hostCombo.Items.Add(h.TryGetProperty("label", out var l) ? l.GetString() ?? "SSH" : "SSH");
        if (hostCombo.Items.Count > 0) hostCombo.SelectedIndex = 0;
        var pathBox = new TextBox { Text = ".", Width = 200, PlaceholderText = "Remote path" };
        var status = MakeMutedText(sshHosts.Count == 0 ? "Add an SSH host first to browse files over SFTP." : "Select an SSH host and click Connect.");
        var entriesPanel = new StackPanel { Spacing = 6 };
        var listBtn = MakeIconActionButton("\uE768", "Connect & List Remote Directory", "#0D0D0D", "#22C55E", accent: true);
        listBtn.Click += async (_, _) =>
        {
            if (sshHosts.Count == 0) { status.Text = "Add an SSH host first."; return; }
            var h = sshHosts[Math.Clamp(hostCombo.SelectedIndex, 0, sshHosts.Count - 1)];
            var hid = h.TryGetProperty("id", out var ie) ? ie.GetString() ?? "" : "";
            var addr = h.TryGetProperty("address", out var ae) ? ae.GetString() ?? "" : "";
            var user = h.TryGetProperty("username", out var ue) ? ue.GetString() ?? Environment.UserName : Environment.UserName;
            var port = h.TryGetProperty("port", out var pe) && pe.TryGetInt32(out var pv) ? (ushort)pv : (ushort)22;
            var pw = ResolveHostPassword(hid);
            var pem = ResolveHostKeyPem(hid);
            var rpath = string.IsNullOrWhiteSpace(pathBox.Text) ? "." : pathBox.Text.Trim();
            status.Text = $"Listing {addr}:{port} ({rpath})…";
            var raw = await Task.Run(() => NativeBridge.ConsumeString(NativeBridge.SftpListAuthJson(addr, port, user, pw, pem, rpath)));
            entriesPanel.Children.Clear();
            if (string.IsNullOrWhiteSpace(raw)) { status.Text = "Empty SFTP response."; return; }
            try
            {
                using var doc = JsonDocument.Parse(raw);
                if (doc.RootElement.TryGetProperty("ok", out var okEl) && okEl.GetBoolean() &&
                    doc.RootElement.TryGetProperty("entries", out var arr) && arr.ValueKind == JsonValueKind.Array)
                {
                    var cnt = 0;
                    foreach (var row in arr.EnumerateArray())
                    {
                        cnt++;
                        var name = row.TryGetProperty("name", out var n) ? n.GetString() ?? "" : "";
                        var isDir = row.TryGetProperty("is_dir", out var d) && d.GetBoolean();
                        var sz = row.TryGetProperty("size_bytes", out var s) && s.TryGetInt64(out var sv) ? sv : 0;
                        entriesPanel.Children.Add(new TextBlock { Text = $"{(isDir ? "📁" : "📄")}  {name}  ({sz} B)", Foreground = Solid("#E5E5E5"), FontFamily = new FontFamily("Consolas"), FontSize = 12 });
                    }
                    status.Text = $"{cnt} remote item(s)";
                }
                else
                {
                    status.Text = doc.RootElement.TryGetProperty("error", out var er) ? er.GetString() ?? "SFTP error" : "SFTP error";
                }
            }
            catch (Exception ex) { status.Text = ex.Message; }
        };
        bar.Children.Add(hostCombo);
        bar.Children.Add(pathBox);
        bar.Children.Add(listBtn);
        MainContentPanel.Children.Add(bar);
        MainContentPanel.Children.Add(status);
        MainContentPanel.Children.Add(entriesPanel);
    }

    private async void OnPrimaryAddClick(object sender, RoutedEventArgs e)
    {
        switch (_currentSection)
        {
            case "Keychain":
                await ShowKeychainEditorDialogAsync(null);
                break;
            case "Port Forwarding":
                await ShowTunnelEditorDialogAsync();
                break;
            case "Snippets":
                await ShowSnippetEditorDialogAsync();
                break;
            case "Workspaces":
                await ShowWorkspaceEditorDialogAsync();
                break;
            default:
                await ShowHostEditorDialogAsync(null);
                break;
        }
    }

    private void LaunchHostStatus(string label, string proto, string addr, ushort port, string user)
    {
        ActiveTabTitle.Text = label;
        if (string.Equals(proto, "rdp", StringComparison.OrdinalIgnoreCase))
        {
            CloseActiveRdp();
            _rdpLastLabel = label;
            _rdpLastAddr = addr;
            _rdpLastPort = port == 0 ? (ushort)3389 : port;
            _rdpLastUser = user;
            _rdpConnected = false;
            _rdpLastResizeW = 0;
            _rdpLastResizeH = 0;
            MainScrollViewer.Visibility = Visibility.Collapsed;
            RdpHostPanel.Visibility = Visibility.Visible;
            RdpBannerText.Text = $"RDP · {user}@{addr}:{_rdpLastPort} · TLS + NLA · Connecting…";
            var rdpPass = string.IsNullOrEmpty(_rdpLastHostId) ? null : ResolveHostPassword(_rdpLastHostId);
            _rdpHandle = NativeBridge.RdpSessionOpen(addr, _rdpLastPort, null, user, rdpPass, 1280, 800, 1, 1);
            if (_rdpHandle != nint.Zero)
            {
                _rdpTimer.Start();
                RdpFocusHost.Focus(FocusState.Programmatic);
            }
            return;
        }
        RdpHostPanel.Visibility = Visibility.Collapsed;
        MainScrollViewer.Visibility = Visibility.Visible;
        MainContentPanel.Children.Clear();
        MainContentPanel.Children.Add(new TextBlock { Text = $"Connected channel target: {proto.ToUpperInvariant()} · {label} ({addr})", Foreground = Solid("#22C55E"), FontFamily = new FontFamily("Consolas") });
        MainContentPanel.Children.Add(MakeMutedText("Native interactive SSH sessions run via tb_ssh_session_open / read / write / resize / free with Safe Mode command evaluation before every transmission."));
    }

    private void CloseActiveRdp()
    {
        _rdpTimer.Stop();
        if (_rdpHandle != nint.Zero)
        {
            NativeBridge.RdpSessionFree(_rdpHandle);
            _rdpHandle = nint.Zero;
        }
        _rdpConnected = false;
        _lastRdpGen = ulong.MaxValue;
    }

    private void OnRdpReconnectClick(object sender, RoutedEventArgs e)
    {
        if (!string.IsNullOrEmpty(_rdpLastAddr))
        {
            LaunchHostStatus(_rdpLastLabel, "rdp", _rdpLastAddr, _rdpLastPort, _rdpLastUser);
        }
    }

    private void OnRdpHostSizeChanged(object sender, SizeChangedEventArgs e)
    {
        SendRdpResizeIfNeeded();
    }

    private void SendRdpResizeIfNeeded()
    {
        if (_rdpHandle == nint.Zero || !_rdpConnected) return;
        var w = (int)Math.Floor(RdpFocusHost.ActualWidth) & ~1;
        var h = (int)Math.Floor(RdpFocusHost.ActualHeight);
        if (w < 320 || h < 200) return;
        var cw = (ushort)Math.Clamp(w, 320, 7680);
        var ch = (ushort)Math.Clamp(h, 200, 4320);
        if (Math.Abs(cw - _rdpLastResizeW) < 16 && Math.Abs(ch - _rdpLastResizeH) < 16) return;
        _rdpLastResizeW = cw;
        _rdpLastResizeH = ch;
        NativeBridge.RdpSessionResize(_rdpHandle, cw, ch);
    }

    private (ushort x, ushort y) MapRdpPoint(Windows.Foundation.Point pt)
    {
        var ctlW = Math.Max(1.0, RdpImage.ActualWidth);
        var ctlH = Math.Max(1.0, RdpImage.ActualHeight);
        var remW = Math.Max(1.0, _rdpRemoteWidth);
        var remH = Math.Max(1.0, _rdpRemoteHeight);
        var aspect = remW / remH;
        var drawW = ctlW;
        var drawH = drawW / Math.Max(0.1, aspect);
        if (drawH > ctlH)
        {
            drawH = ctlH;
            drawW = drawH * aspect;
        }
        var offX = (ctlW - drawW) / 2.0;
        var offY = (ctlH - drawH) / 2.0;
        var nx = Math.Clamp((pt.X - offX) / Math.Max(1.0, drawW), 0.0, 1.0);
        var ny = Math.Clamp((pt.Y - offY) / Math.Max(1.0, drawH), 0.0, 1.0);
        var rx = (ushort)Math.Clamp((int)Math.Round(nx * remW), 0, Math.Max(0, (int)_rdpRemoteWidth - 1));
        var ry = (ushort)Math.Clamp((int)Math.Round(ny * remH), 0, Math.Max(0, (int)_rdpRemoteHeight - 1));
        return (rx, ry);
    }

    private unsafe void OnRdpFrameTick(object? sender, object e)
    {
        if (_rdpHandle == nint.Zero) return;
        var status = NativeBridge.ConsumeString(NativeBridge.RdpSessionStatusJson(_rdpHandle));
        if (!string.IsNullOrEmpty(status))
        {
            try
            {
                using var doc = JsonDocument.Parse(status);
                var root = doc.RootElement;
                var connected = root.TryGetProperty("connected", out var cEl) && cEl.GetBoolean();
                var closed = root.TryGetProperty("closed", out var clEl) && clEl.GetBoolean();
                var err = root.TryGetProperty("error", out var errEl) && errEl.ValueKind == JsonValueKind.String ? errEl.GetString() : null;
                var fp = root.TryGetProperty("cert_fingerprint", out var fpEl) && fpEl.ValueKind == JsonValueKind.String ? fpEl.GetString() : null;
                if (root.TryGetProperty("width", out var wEl) && wEl.TryGetUInt32(out var rw) && rw > 0) _rdpRemoteWidth = rw;
                if (root.TryGetProperty("height", out var hEl) && hEl.TryGetUInt32(out var rh) && rh > 0) _rdpRemoteHeight = rh;
                var wasConnected = _rdpConnected;
                _rdpConnected = connected && !closed;
                if (_rdpConnected && !wasConnected)
                {
                    RdpFocusHost.Focus(FocusState.Programmatic);
                    SendRdpResizeIfNeeded();
                }
                if (!string.IsNullOrEmpty(err))
                {
                    RdpBannerText.Text = $"RDP Disconnected · {err}";
                }
                else if (closed)
                {
                    RdpBannerText.Text = "RDP Session Disconnected · Click Reconnect to resume.";
                }
                else if (_rdpConnected)
                {
                    RdpBannerText.Text = $"RDP · {_rdpLastUser}@{_rdpLastAddr}:{_rdpLastPort} · {_rdpRemoteWidth}×{_rdpRemoteHeight}{(fp is not null ? $" · {fp}" : "")}";
                }
                if (closed)
                {
                    _rdpTimer.Stop();
                    return;
                }
            }
            catch
            {
                RdpBannerText.Text = $"RDP · {status}";
            }
        }
        if (!_rdpConnected) return;
        var lease = NativeBridge.RdpSessionLockFrame(_rdpHandle);
        try
        {
            if (lease.Pixels == nint.Zero || lease.Width == 0 || lease.Height == 0 || lease.DirtyGen == _lastRdpGen)
                return;
            _lastRdpGen = lease.DirtyGen;
            _rdpRemoteWidth = lease.Width;
            _rdpRemoteHeight = lease.Height;
            if (_rdpBitmap is null || _rdpBitmap.PixelWidth != (int)lease.Width || _rdpBitmap.PixelHeight != (int)lease.Height)
            {
                _rdpBitmap = new WriteableBitmap((int)lease.Width, (int)lease.Height);
                RdpImage.Source = _rdpBitmap;
            }
            var byteCount = checked((int)(lease.Height * lease.Stride));
            var src = new ReadOnlySpan<byte>((void*)lease.Pixels, byteCount);
            using var dst = _rdpBitmap.PixelBuffer.AsStream();
            var bgra = new byte[byteCount];
            for (var i = 0; i + 3 < byteCount; i += 4)
            {
                bgra[i] = src[i + 2];
                bgra[i + 1] = src[i + 1];
                bgra[i + 2] = src[i];
                bgra[i + 3] = 255;
            }
            dst.Write(bgra, 0, byteCount);
            _rdpBitmap.Invalidate();
        }
        finally
        {
            NativeBridge.RdpSessionUnlockFrame(lease);
        }
    }

    private void OnRdpPointerMoved(object sender, PointerRoutedEventArgs e)
    {
        if (_rdpHandle == nint.Zero || !_rdpConnected) return;
        var (rx, ry) = MapRdpPoint(e.GetCurrentPoint(RdpImage).Position);
        NativeBridge.RdpSessionSendMouse(_rdpHandle, 0, rx, ry, 0, 0);
    }

    private void OnRdpPointerPressed(object sender, PointerRoutedEventArgs e)
    {
        if (_rdpHandle == nint.Zero || !_rdpConnected) return;
        RdpFocusHost.Focus(FocusState.Programmatic);
        var cp = e.GetCurrentPoint(RdpImage);
        var (rx, ry) = MapRdpPoint(cp.Position);
        byte btn = cp.Properties.IsRightButtonPressed ? (byte)2 : (cp.Properties.IsMiddleButtonPressed ? (byte)1 : (byte)0);
        _rdpPressedButton = btn;
        NativeBridge.RdpSessionSendMouse(_rdpHandle, 1, rx, ry, btn, 0);
    }

    private void OnRdpPointerReleased(object sender, PointerRoutedEventArgs e)
    {
        if (_rdpHandle == nint.Zero || !_rdpConnected) return;
        var cp = e.GetCurrentPoint(RdpImage);
        var (rx, ry) = MapRdpPoint(cp.Position);
        var btn = cp.Properties.PointerUpdateKind switch
        {
            Microsoft.UI.Input.PointerUpdateKind.RightButtonReleased => (byte)2,
            Microsoft.UI.Input.PointerUpdateKind.MiddleButtonReleased => (byte)1,
            Microsoft.UI.Input.PointerUpdateKind.LeftButtonReleased => (byte)0,
            _ => _rdpPressedButton
        };
        NativeBridge.RdpSessionSendMouse(_rdpHandle, 2, rx, ry, btn, 0);
    }

    private void OnRdpPointerWheelChanged(object sender, PointerRoutedEventArgs e)
    {
        if (_rdpHandle == nint.Zero || !_rdpConnected) return;
        var cp = e.GetCurrentPoint(RdpImage);
        var (rx, ry) = MapRdpPoint(cp.Position);
        var kind = cp.Properties.IsHorizontalMouseWheel ? (byte)4 : (byte)3;
        NativeBridge.RdpSessionSendMouse(_rdpHandle, kind, rx, ry, 0, (short)Math.Clamp(cp.Properties.MouseWheelDelta, -240, 240));
    }

    private void OnRdpKeyDown(object sender, KeyRoutedEventArgs e)
    {
        if (_rdpHandle == nint.Zero || !_rdpConnected) return;
        if (TryMapVirtualKeyToXt(e.Key, out var sc, out var ext))
        {
            NativeBridge.RdpSessionSendKey(_rdpHandle, sc, ext, 1);
            e.Handled = true;
        }
    }

    private void OnRdpKeyUp(object sender, KeyRoutedEventArgs e)
    {
        if (_rdpHandle == nint.Zero || !_rdpConnected) return;
        if (TryMapVirtualKeyToXt(e.Key, out var sc, out var ext))
        {
            NativeBridge.RdpSessionSendKey(_rdpHandle, sc, ext, 0);
            e.Handled = true;
        }
    }

    private static bool TryMapVirtualKeyToXt(VirtualKey key, out byte scancode, out byte extended)
    {
        extended = 0;
        switch (key)
        {
            case VirtualKey.Escape: scancode = 0x01; return true;
            case VirtualKey.Number1: scancode = 0x02; return true;
            case VirtualKey.Number2: scancode = 0x03; return true;
            case VirtualKey.Number3: scancode = 0x04; return true;
            case VirtualKey.Number4: scancode = 0x05; return true;
            case VirtualKey.Number5: scancode = 0x06; return true;
            case VirtualKey.Number6: scancode = 0x07; return true;
            case VirtualKey.Number7: scancode = 0x08; return true;
            case VirtualKey.Number8: scancode = 0x09; return true;
            case VirtualKey.Number9: scancode = 0x0A; return true;
            case VirtualKey.Number0: scancode = 0x0B; return true;
            case VirtualKey.Back: scancode = 0x0E; return true;
            case VirtualKey.Tab: scancode = 0x0F; return true;
            case VirtualKey.Q: scancode = 0x10; return true;
            case VirtualKey.W: scancode = 0x11; return true;
            case VirtualKey.E: scancode = 0x12; return true;
            case VirtualKey.R: scancode = 0x13; return true;
            case VirtualKey.T: scancode = 0x14; return true;
            case VirtualKey.Y: scancode = 0x15; return true;
            case VirtualKey.U: scancode = 0x16; return true;
            case VirtualKey.I: scancode = 0x17; return true;
            case VirtualKey.O: scancode = 0x18; return true;
            case VirtualKey.P: scancode = 0x19; return true;
            case VirtualKey.Enter: scancode = 0x1C; return true;
            case VirtualKey.Control:
            case VirtualKey.LeftControl: scancode = 0x1D; return true;
            case VirtualKey.RightControl: scancode = 0x1D; extended = 1; return true;
            case VirtualKey.A: scancode = 0x1E; return true;
            case VirtualKey.S: scancode = 0x1F; return true;
            case VirtualKey.D: scancode = 0x20; return true;
            case VirtualKey.F: scancode = 0x21; return true;
            case VirtualKey.G: scancode = 0x22; return true;
            case VirtualKey.H: scancode = 0x23; return true;
            case VirtualKey.J: scancode = 0x24; return true;
            case VirtualKey.K: scancode = 0x25; return true;
            case VirtualKey.L: scancode = 0x26; return true;
            case VirtualKey.Shift:
            case VirtualKey.LeftShift: scancode = 0x2A; return true;
            case VirtualKey.RightShift: scancode = 0x36; return true;
            case VirtualKey.Z: scancode = 0x2C; return true;
            case VirtualKey.X: scancode = 0x2D; return true;
            case VirtualKey.C: scancode = 0x2E; return true;
            case VirtualKey.V: scancode = 0x2F; return true;
            case VirtualKey.B: scancode = 0x30; return true;
            case VirtualKey.N: scancode = 0x31; return true;
            case VirtualKey.M: scancode = 0x32; return true;
            case VirtualKey.Menu:
            case VirtualKey.LeftMenu: scancode = 0x38; return true;
            case VirtualKey.RightMenu: scancode = 0x38; extended = 1; return true;
            case VirtualKey.Space: scancode = 0x39; return true;
            case VirtualKey.CapitalLock: scancode = 0x3A; return true;
            case VirtualKey.F1: scancode = 0x3B; return true;
            case VirtualKey.F2: scancode = 0x3C; return true;
            case VirtualKey.F3: scancode = 0x3D; return true;
            case VirtualKey.F4: scancode = 0x3E; return true;
            case VirtualKey.F5: scancode = 0x3F; return true;
            case VirtualKey.F6: scancode = 0x40; return true;
            case VirtualKey.F7: scancode = 0x41; return true;
            case VirtualKey.F8: scancode = 0x42; return true;
            case VirtualKey.F9: scancode = 0x43; return true;
            case VirtualKey.F10: scancode = 0x44; return true;
            case VirtualKey.F11: scancode = 0x57; return true;
            case VirtualKey.F12: scancode = 0x58; return true;
            case VirtualKey.Home: scancode = 0x47; extended = 1; return true;
            case VirtualKey.Up: scancode = 0x48; extended = 1; return true;
            case VirtualKey.PageUp: scancode = 0x49; extended = 1; return true;
            case VirtualKey.Left: scancode = 0x4B; extended = 1; return true;
            case VirtualKey.Right: scancode = 0x4D; extended = 1; return true;
            case VirtualKey.End: scancode = 0x4F; extended = 1; return true;
            case VirtualKey.Down: scancode = 0x50; extended = 1; return true;
            case VirtualKey.PageDown: scancode = 0x51; extended = 1; return true;
            case VirtualKey.Insert: scancode = 0x52; extended = 1; return true;
            case VirtualKey.Delete: scancode = 0x53; extended = 1; return true;
            case VirtualKey.LeftWindows: scancode = 0x5B; extended = 1; return true;
            case VirtualKey.RightWindows: scancode = 0x5C; extended = 1; return true;
            case (VirtualKey)0xBD: scancode = 0x0C; return true; // - _
            case (VirtualKey)0xBB: scancode = 0x0D; return true; // = +
            case (VirtualKey)0xDB: scancode = 0x1A; return true; // [ {
            case (VirtualKey)0xDD: scancode = 0x1B; return true; // ] }
            case (VirtualKey)0xDC: scancode = 0x2B; return true; // \ |
            case (VirtualKey)0xBA: scancode = 0x27; return true; // ; :
            case (VirtualKey)0xDE: scancode = 0x28; return true; // ' "
            case (VirtualKey)0xC0: scancode = 0x29; return true; // ` ~
            case (VirtualKey)0xBC: scancode = 0x33; return true; // , <
            case (VirtualKey)0xBE: scancode = 0x34; return true; // . >
            case (VirtualKey)0xBF: scancode = 0x35; return true; // / ?
            default: scancode = 0; return false;
        }
    }

    private void OnNavClick(object sender, RoutedEventArgs e)
    {
        if (sender is Button b && b.Tag is string section)
        {
            _currentSection = section;
            RenderSection();
        }
    }

    private void OnToggleSidebarClick(object sender, RoutedEventArgs e)
    {
        var visible = SidebarPane.Visibility == Visibility.Visible;
        SidebarPane.Visibility = visible ? Visibility.Collapsed : Visibility.Visible;
        SidebarColumn.Width = visible ? new GridLength(0) : new GridLength(228);
    }

    private void OnVaultScopeChanged(object sender, SelectionChangedEventArgs e)
    {
        if (_suppressVaultSelectorEvent) return;
        if (VaultScopeSelector?.SelectedItem is not ComboBoxItem item || item.Tag is not string tag) return;
        if (tag == "manage")
        {
            _currentSection = "Org & Team Vaults";
            RenderSection();
            return;
        }
        _activeVaultScope = tag;
        _activeGroupId = null;
        _currentSection = "Hosts";
        RenderSection();
    }

    private void OnVaultsTabClick(object sender, RoutedEventArgs e)
    {
        _currentSection = "Hosts";
        RenderSection();
    }

    private MenuFlyout BuildEmptyAreaContextFlyout()
    {
        var menu = new MenuFlyout();
        var newConn = new MenuFlyoutItem { Text = "New Connection…" };
        newConn.Click += OnNewHostClick;
        var newFolder = new MenuFlyoutItem { Text = string.IsNullOrEmpty(_activeGroupId) ? "New Folder / Group…" : "New Subfolder…" };
        newFolder.Click += OnNewGroupClick;
        var imp = new MenuFlyoutItem { Text = "Import Connections…" };
        imp.Click += OnImportHostsClick;
        var toggleView = new MenuFlyoutItem { Text = _cardGridMode ? "Switch to List View" : "Switch to Card Grid View" };
        toggleView.Click += OnToggleViewModeClick;
        menu.Items.Add(newConn);
        menu.Items.Add(newFolder);
        menu.Items.Add(imp);
        menu.Items.Add(new MenuFlyoutSeparator());
        menu.Items.Add(toggleView);
        if (!string.IsNullOrEmpty(_activeGroupId))
        {
            menu.Items.Add(new MenuFlyoutSeparator());
            var allHosts = new MenuFlyoutItem { Text = "All Hosts" };
            allHosts.Click += (_, _) => { _activeGroupId = null; RenderSection(); };
            menu.Items.Add(allHosts);
        }
        return menu;
    }

    private JsonObject LoadOrCreateVaultObject()
    {
        var existingRaw = NativeBridge.ConsumeString(NativeBridge.StorageLoadJson(null));
        return (!string.IsNullOrWhiteSpace(existingRaw) ? JsonNode.Parse(existingRaw)?.AsObject() : null)
            ?? new JsonObject
            {
                ["schema_version"] = 1,
                ["core_version"] = AppVersion,
                ["vaults"] = new JsonArray(),
                ["groups"] = new JsonArray(),
                ["hosts"] = new JsonArray(),
                ["keychain_items"] = new JsonArray(),
                ["tunnels"] = new JsonArray(),
                ["snippets"] = new JsonArray(),
                ["workspaces"] = new JsonArray()
            };
    }

    private void MoveHostToGroup(string hostId, string? targetGroupId)
    {
        try
        {
            var vaultObj = LoadOrCreateVaultObject();
            if (vaultObj["hosts"] is not JsonArray hostsArr) return;
            foreach (var node in hostsArr)
            {
                if (node is JsonObject obj && string.Equals(obj["id"]?.GetValue<string>(), hostId, StringComparison.Ordinal))
                {
                    obj["group_id"] = string.IsNullOrEmpty(targetGroupId) ? null : JsonValue.Create(targetGroupId);
                    _ = NativeBridge.ConsumeString(NativeBridge.StorageSaveJson(null, vaultObj.ToJsonString()));
                    LoadVaultHosts();
                    RenderSection();
                    return;
                }
            }
        }
        catch { }
    }

    private void DuplicateHost(string hostId, string? targetGroupId, bool useSourceGroup)
    {
        try
        {
            var vaultObj = LoadOrCreateVaultObject();
            if (vaultObj["hosts"] is not JsonArray hostsArr) return;
            JsonObject? srcObj = null;
            foreach (var node in hostsArr)
            {
                if (node is JsonObject obj && string.Equals(obj["id"]?.GetValue<string>(), hostId, StringComparison.Ordinal))
                {
                    srcObj = obj;
                    break;
                }
            }
            if (srcObj is null) return;
            var copyObj = JsonNode.Parse(srcObj.ToJsonString())?.AsObject();
            if (copyObj is null) return;
            var newId = $"host-{Guid.NewGuid():N}";
            var baseLabel = srcObj["label"]?.GetValue<string>() ?? "Host";
            copyObj["id"] = newId;
            copyObj["label"] = $"{baseLabel} Copy";
            if (!useSourceGroup)
            {
                copyObj["group_id"] = string.IsNullOrEmpty(targetGroupId) ? null : JsonValue.Create(targetGroupId);
            }
            hostsArr.Add(copyObj);
            var pw = GetVaultSecret("host-secrets", $"host:{hostId}:password");
            if (!string.IsNullOrEmpty(pw)) SetVaultSecret("host-secrets", $"host:{newId}:password", pw);
            var key = GetVaultSecret("host-secrets", $"host:{hostId}:key");
            if (!string.IsNullOrEmpty(key)) SetVaultSecret("host-secrets", $"host:{newId}:key", key);
            _ = NativeBridge.ConsumeString(NativeBridge.StorageSaveJson(null, vaultObj.ToJsonString()));
            LoadVaultHosts();
            RenderSection();
            TerminalStatusText.Text = $"Duplicated \"{baseLabel}\".";
        }
        catch { }
    }

    private void DeleteHostById(string hostId)
    {
        try
        {
            var vaultObj = LoadOrCreateVaultObject();
            if (vaultObj["hosts"] is not JsonArray hostsArr) return;
            for (int i = hostsArr.Count - 1; i >= 0; i--)
            {
                if (hostsArr[i] is JsonObject obj && string.Equals(obj["id"]?.GetValue<string>(), hostId, StringComparison.Ordinal))
                {
                    hostsArr.RemoveAt(i);
                }
            }
            DeleteVaultSecret("host-secrets", $"host:{hostId}:password");
            DeleteVaultSecret("host-secrets", $"host:{hostId}:key");
            _ = NativeBridge.ConsumeString(NativeBridge.StorageSaveJson(null, vaultObj.ToJsonString()));
            LoadVaultHosts();
            RenderSection();
        }
        catch { }
    }

    private void DeleteGroupById(string groupId)
    {
        try
        {
            var vaultObj = LoadOrCreateVaultObject();
            if (vaultObj["groups"] is JsonArray groupsArr)
            {
                for (int i = groupsArr.Count - 1; i >= 0; i--)
                {
                    if (groupsArr[i] is JsonObject obj && string.Equals(obj["id"]?.GetValue<string>(), groupId, StringComparison.Ordinal))
                        groupsArr.RemoveAt(i);
                }
            }
            if (vaultObj["hosts"] is JsonArray hostsArr)
            {
                foreach (var node in hostsArr)
                {
                    if (node is JsonObject obj && string.Equals(obj["group_id"]?.GetValue<string>(), groupId, StringComparison.Ordinal))
                        obj["group_id"] = null;
                }
            }
            if (_activeGroupId == groupId) _activeGroupId = null;
            _ = NativeBridge.ConsumeString(NativeBridge.StorageSaveJson(null, vaultObj.ToJsonString()));
            LoadVaultHosts();
            RenderSection();
        }
        catch { }
    }

    private FrameworkElement BuildHostCardElement(JsonElement h)
    {
        var hid = h.TryGetProperty("id", out var idEl) ? idEl.GetString() ?? "" : "";
        var label = h.TryGetProperty("label", out var l) ? l.GetString() ?? "host" : "host";
        var addr = h.TryGetProperty("address", out var a) ? a.GetString() ?? "" : "";
        var proto = h.TryGetProperty("protocol", out var p) ? p.GetString() ?? "ssh" : "ssh";
        var env = h.TryGetProperty("environment", out var e) ? e.GetString() ?? "default" : "default";
        var user = h.TryGetProperty("username", out var u) ? u.GetString() ?? "Administrator" : "Administrator";
        var port = h.TryGetProperty("port", out var pt) && pt.TryGetInt32(out var pv) ? (ushort)pv : (proto == "rdp" ? (ushort)3389 : (ushort)22);

        var card = new Border
        {
            Background = Solid("#232323"),
            BorderBrush = Solid("#333333"),
            BorderThickness = new Thickness(1),
            CornerRadius = new CornerRadius(10),
            Padding = new Thickness(14, 12, 14, 12),
            CanDrag = true
        };
        card.DragStarting += (_, args) =>
        {
            args.Data.SetText($"termbase-host:{hid}");
            args.Data.RequestedOperation = DataPackageOperation.Move | DataPackageOperation.Copy;
        };

        var ctx = new MenuFlyout();
        var mConn = new MenuFlyoutItem { Text = "Connect" };
        mConn.Click += (_, _) => { _rdpLastHostId = hid; LaunchHostStatus(label, proto, addr, port, user); };
        var mDup = new MenuFlyoutItem { Text = "Duplicate Connection" };
        mDup.Click += (_, _) => DuplicateHost(hid, null, useSourceGroup: true);
        var mMoveSub = new MenuFlyoutSubItem { Text = "Move to Folder" };
        var mMoveRoot = new MenuFlyoutItem { Text = "All Hosts (Top Level)" };
        mMoveRoot.Click += (_, _) => MoveHostToGroup(hid, null);
        mMoveSub.Items.Add(mMoveRoot);
        var mDupSub = new MenuFlyoutSubItem { Text = "Duplicate into Folder" };
        var mDupRoot = new MenuFlyoutItem { Text = "All Hosts (Top Level)" };
        mDupRoot.Click += (_, _) => DuplicateHost(hid, null, useSourceGroup: false);
        mDupSub.Items.Add(mDupRoot);
        foreach (var g in _groups)
        {
            var gid = g.TryGetProperty("id", out var gi) ? gi.GetString() ?? "" : "";
            var gname = g.TryGetProperty("name", out var gn) ? gn.GetString() ?? "Group" : "Group";
            var mvItem = new MenuFlyoutItem { Text = gname };
            mvItem.Click += (_, _) => MoveHostToGroup(hid, gid);
            mMoveSub.Items.Add(mvItem);
            var dpItem = new MenuFlyoutItem { Text = gname };
            dpItem.Click += (_, _) => DuplicateHost(hid, gid, useSourceGroup: false);
            mDupSub.Items.Add(dpItem);
        }
        var mDel = new MenuFlyoutItem { Text = "Delete Connection" };
        mDel.Click += (_, _) => DeleteHostById(hid);
        ctx.Items.Add(mConn);
        ctx.Items.Add(mDup);
        ctx.Items.Add(mMoveSub);
        ctx.Items.Add(mDupSub);
        ctx.Items.Add(new MenuFlyoutSeparator());
        ctx.Items.Add(mDel);
        card.ContextFlyout = ctx;

        var outer = new StackPanel { Spacing = 10 };
        var top = new Grid();
        top.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        top.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

        var meta = new StackPanel { Spacing = 2 };
        meta.Children.Add(new TextBlock { Text = label, Foreground = Solid("#E5E5E5"), FontWeight = Microsoft.UI.Text.FontWeights.SemiBold, FontSize = 13.5, TextTrimming = TextTrimming.CharacterEllipsis });
        meta.Children.Add(new TextBlock { Text = $"{user}@{addr}{(port > 0 ? $":{port}" : "")}", Foreground = Solid("#8E8E8E"), FontFamily = new FontFamily("Consolas"), FontSize = 11, TextTrimming = TextTrimming.CharacterEllipsis });
        top.Children.Add(meta);

        var envBadge = new Border
        {
            Background = Solid(env == "production" ? "#7A0909" : (env == "staging" ? "#78350F" : "#134E2A")),
            CornerRadius = new CornerRadius(10),
            Padding = new Thickness(7, 2, 7, 2),
            VerticalAlignment = VerticalAlignment.Top,
            Child = new TextBlock { Text = env.ToUpperInvariant(), Foreground = Solid("#F5F5F5"), FontSize = 9.5, FontWeight = Microsoft.UI.Text.FontWeights.Bold }
        };
        Grid.SetColumn(envBadge, 1);
        top.Children.Add(envBadge);

        var bottom = new Grid();
        bottom.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        bottom.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        bottom.Children.Add(new TextBlock { Text = proto.ToUpperInvariant(), Foreground = Solid("#8E8E8E"), FontFamily = new FontFamily("Consolas"), FontSize = 10.5, VerticalAlignment = VerticalAlignment.Center });

        var actions = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 5 };
        var detBtn = MakeIconActionButton("\uE946", $"View Details ({label})");
        detBtn.Click += async (_, _) => await ShowHostDetailsDialogAsync(h);
        actions.Children.Add(detBtn);

        var editBtn = MakeIconActionButton("\uE70F", $"Edit {label}");
        editBtn.Click += async (_, _) => await ShowHostEditorDialogAsync(h);
        actions.Children.Add(editBtn);

        var dupBtn = MakeIconActionButton("\uE8C8", $"Duplicate {label}");
        dupBtn.Click += (_, _) => DuplicateHost(hid, null, useSourceGroup: true);
        actions.Children.Add(dupBtn);

        var delBtn = MakeIconActionButton("\uE74D", $"Delete {label}", "#E5484D");
        delBtn.Click += (_, _) => DeleteHostById(hid);
        actions.Children.Add(delBtn);

        var btn = MakeIconActionButton(
            "\uE768",
            $"Connect to {label}",
            env == "production" ? "#FFFFFF" : "#0D0D0D",
            env == "production" ? "#E5484D" : "#22C55E",
            accent: true);
        btn.Click += (_, _) => { _rdpLastHostId = hid; LaunchHostStatus(label, proto, addr, port, user); };
        actions.Children.Add(btn);
        Grid.SetColumn(actions, 1);
        bottom.Children.Add(actions);

        outer.Children.Add(top);
        outer.Children.Add(new Border { Height = 1, Background = Solid("#333333") });
        outer.Children.Add(bottom);
        card.Child = outer;
        return card;
    }

    private static StackPanel MakeCardRows(List<FrameworkElement> items, int columns)
    {
        var stack = new StackPanel { Spacing = 10 };
        var cols = Math.Max(1, columns);
        for (int i = 0; i < items.Count; i += cols)
        {
            var row = new Grid { ColumnSpacing = 10 };
            for (int c = 0; c < cols; c++)
            {
                row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            }
            for (int c = 0; c < cols && i + c < items.Count; c++)
            {
                var el = items[i + c];
                Grid.SetColumn(el, c);
                row.Children.Add(el);
            }
            stack.Children.Add(row);
        }
        return stack;
    }

    private void OnToggleViewModeClick(object sender, RoutedEventArgs e)
    {
        _cardGridMode = !_cardGridMode;
        ViewModeToggleIcon.Glyph = _cardGridMode ? "\uF0E2" : "\uE8FD";
        ToolTipService.SetToolTip(ViewModeToggleBtn, _cardGridMode ? "Card Grid View (click for List)" : "List View (click for Cards)");
        RenderSection();
    }

    private async void OnNewGroupClick(object sender, RoutedEventArgs e)
    {
        var nameBox = new TextBox { Header = "Group Name", PlaceholderText = "e.g. Production, Homelab, Windows Servers" };
        var panel = new StackPanel { Spacing = 10, MinWidth = 380 };
        panel.Children.Add(MakeMutedText("Organize hosts and nested subgroups cleanly inside your vault."));
        panel.Children.Add(nameBox);

        var dialog = new ContentDialog
        {
            Title = "New Host Group",
            Content = panel,
            PrimaryButtonText = "Create Group",
            CloseButtonText = "Cancel",
            DefaultButton = ContentDialogButton.Primary,
            XamlRoot = RootGrid.XamlRoot
        };
        if (await dialog.ShowAsync() != ContentDialogResult.Primary) return;
        var gname = nameBox.Text?.Trim();
        if (string.IsNullOrWhiteSpace(gname)) return;

        try
        {
            var existingRaw = NativeBridge.ConsumeString(NativeBridge.StorageLoadJson(null));
            var vaultObj = (!string.IsNullOrWhiteSpace(existingRaw) ? JsonNode.Parse(existingRaw)?.AsObject() : null)
                ?? new JsonObject
                {
                    ["schema_version"] = 1,
                    ["core_version"] = AppVersion,
                    ["vaults"] = new JsonArray(),
                    ["groups"] = new JsonArray(),
                    ["hosts"] = new JsonArray(),
                    ["keychain_items"] = new JsonArray(),
                    ["tunnels"] = new JsonArray(),
                    ["snippets"] = new JsonArray(),
                    ["workspaces"] = new JsonArray()
                };
            var groupsArr = vaultObj["groups"] as JsonArray ?? new JsonArray();
            vaultObj["groups"] = groupsArr;
            var grpNode = new JsonObject
            {
                ["id"] = $"grp-{Guid.NewGuid():N}",
                ["vault_id"] = EffectiveWriteVaultScope,
                ["name"] = gname,
                ["jump_chain"] = new JsonArray(),
                ["tags"] = new JsonArray()
            };
            if (!string.IsNullOrEmpty(_activeGroupId)) grpNode["parent_group_id"] = _activeGroupId;
            groupsArr.Add(grpNode);
            _ = NativeBridge.ConsumeString(NativeBridge.StorageSaveJson(null, vaultObj.ToJsonString()));
            LoadVaultHosts();
            _currentSection = "Hosts";
            RenderSection();
            TerminalStatusText.Text = $"Created group \"{gname}\".";
        }
        catch (Exception ex)
        {
            TerminalStatusText.Text = $"Failed to create group: {ex.Message}";
        }
    }

    private void OnSearchChanged(object sender, TextChangedEventArgs e) => RenderSection();

    private async Task ShowHostDetailsDialogAsync(JsonElement h)
    {
        var hid = h.TryGetProperty("id", out var ie) ? ie.GetString() ?? "" : "";
        var label = h.TryGetProperty("label", out var le) ? le.GetString() ?? "Host" : "Host";
        var proto = h.TryGetProperty("protocol", out var pe) ? pe.GetString() ?? "ssh" : "ssh";
        var addr = h.TryGetProperty("address", out var ae) ? ae.GetString() ?? "" : "";
        var user = h.TryGetProperty("username", out var ue) ? ue.GetString() ?? Environment.UserName : Environment.UserName;
        var port = h.TryGetProperty("port", out var pte) && pte.TryGetInt32(out var pv) ? (ushort)pv : (proto == "rdp" ? (ushort)3389 : (ushort)22);
        var env = h.TryGetProperty("environment", out var ee) ? ee.GetString() ?? "local" : "local";
        var hasCreds = !string.IsNullOrEmpty(ResolveHostPassword(hid)) || !string.IsNullOrEmpty(ResolveHostKeyPem(hid));

        var panel = new StackPanel { Spacing = 6, MinWidth = 420 };
        panel.Children.Add(MakeMutedText($"Protocol: {proto.ToUpperInvariant()}"));
        panel.Children.Add(MakeMutedText($"Endpoint: {user}@{addr}:{port}"));
        panel.Children.Add(MakeMutedText($"Environment: {env.ToUpperInvariant()}"));
        panel.Children.Add(MakeMutedText($"Credentials: {(hasCreds ? "Saved in TermBase AES-256-GCM Keychain" : "None / Agent")}"));
        var dlg = new ContentDialog
        {
            Title = label,
            Content = panel,
            PrimaryButtonText = "Connect",
            SecondaryButtonText = "Edit",
            CloseButtonText = "Close",
            DefaultButton = ContentDialogButton.Close,
            XamlRoot = RootGrid.XamlRoot
        };
        var res = await dlg.ShowAsync();
        if (res == ContentDialogResult.Primary)
        {
            _rdpLastHostId = hid;
            LaunchHostStatus(label, proto, addr, port, user);
        }
        else if (res == ContentDialogResult.Secondary)
        {
            await ShowHostEditorDialogAsync(h);
        }
    }

    private async void OnNewHostClick(object sender, RoutedEventArgs e)
    {
        await ShowHostEditorDialogAsync(null);
    }

    private async Task ShowHostEditorDialogAsync(JsonElement? existing)
    {
        var labelBox = new TextBox { Header = "Label", PlaceholderText = "e.g. prod-api-01" };
        var protoCombo = new ComboBox { Header = "Protocol", HorizontalAlignment = HorizontalAlignment.Stretch };
        var protos = new[] { ("ssh", "SSH", 22), ("rdp", "RDP (Windows Desktop)", 3389), ("mosh", "Mosh", 22), ("telnet", "Telnet", 23), ("local_pty", "Local Shell", 0) };
        foreach (var (_, title, _) in protos) protoCombo.Items.Add(title);
        protoCombo.SelectedIndex = 0;

        var addrBox = new TextBox { Header = "Host / IP Address", PlaceholderText = "10.0.1.25 or server.example.com" };
        var portBox = new TextBox { Header = "Port", Text = "22" };
        var userBox = new TextBox { Header = "Username", PlaceholderText = "root or Administrator" };
        var passBox = new PasswordBox { Header = "Password (TermBase AES-256-GCM Keychain)", PlaceholderText = "Optional" };
        var initialGroup = string.IsNullOrEmpty(_activeGroupId) ? "General" : _activeGroupId;
        var groupBox = new TextBox { Header = "Group", Text = initialGroup };

        var envCombo = new ComboBox { Header = "Environment", HorizontalAlignment = HorizontalAlignment.Stretch };
        var envs = new[] { ("local", "Local"), ("development", "Development"), ("staging", "Staging"), ("production", "Production (Safe Mode Guarded)") };
        foreach (var (_, title) in envs) envCombo.Items.Add(title);
        envCombo.SelectedIndex = 0;

        string? editingId = null;
        string? existingKcId = null;
        if (existing is JsonElement ex)
        {
            editingId = ex.TryGetProperty("id", out var ie) ? ie.GetString() : null;
            existingKcId = ex.TryGetProperty("keychain_item_id", out var kce) ? kce.GetString() : null;
            labelBox.Text = ex.TryGetProperty("label", out var le) ? le.GetString() ?? "" : "";
            addrBox.Text = ex.TryGetProperty("address", out var ae) ? ae.GetString() ?? "" : "";
            portBox.Text = ex.TryGetProperty("port", out var pte) && pte.TryGetInt32(out var pv) ? pv.ToString() : "22";
            userBox.Text = ex.TryGetProperty("username", out var ue) ? ue.GetString() ?? "" : "";
            groupBox.Text = ex.TryGetProperty("group_id", out var ge) ? ge.GetString() ?? "General" : "General";
            var ep = ex.TryGetProperty("protocol", out var pe) ? pe.GetString() ?? "ssh" : "ssh";
            for (int i = 0; i < protos.Length; i++) if (protos[i].Item1 == ep) protoCombo.SelectedIndex = i;
            var ee = ex.TryGetProperty("environment", out var en) ? en.GetString() ?? "local" : "local";
            for (int i = 0; i < envs.Length; i++) if (envs[i].Item1 == ee) envCombo.SelectedIndex = i;
            if (!string.IsNullOrEmpty(editingId))
            {
                var curPw = ResolveHostPassword(editingId);
                if (!string.IsNullOrEmpty(curPw)) passBox.Password = curPw;
            }
        }

        protoCombo.SelectionChanged += (_, _) =>
        {
            var idx = protoCombo.SelectedIndex;
            if (idx >= 0 && idx < protos.Length)
            {
                portBox.Text = protos[idx].Item3.ToString();
                if (protos[idx].Item1 == "local_pty" && string.IsNullOrWhiteSpace(addrBox.Text))
                {
                    addrBox.Text = "localhost";
                }
            }
        };

        var preHookBox = new TextBox { Header = "Pre-Connect Hook (optional)", PlaceholderText = "e.g. tailscale up" };
        var postHookBox = new TextBox { Header = "Post-Disconnect Hook (optional)", PlaceholderText = "e.g. pkill -f bastion-tunnel" };

        var panel = new StackPanel { Spacing = 10, MinWidth = 440 };
        panel.Children.Add(labelBox);
        panel.Children.Add(protoCombo);
        panel.Children.Add(addrBox);
        panel.Children.Add(portBox);
        panel.Children.Add(userBox);
        panel.Children.Add(passBox);
        panel.Children.Add(groupBox);
        panel.Children.Add(envCombo);
        panel.Children.Add(preHookBox);
        panel.Children.Add(postHookBox);

        var scroll = new ScrollViewer { Content = panel, MaxHeight = 460 };
        var dialog = new ContentDialog
        {
            Title = editingId is null ? "New Host Connection" : "Edit Host Connection",
            Content = scroll,
            PrimaryButtonText = "Save Host",
            CloseButtonText = "Cancel",
            DefaultButton = ContentDialogButton.Primary,
            XamlRoot = RootGrid.XamlRoot
        };

        if (await dialog.ShowAsync() != ContentDialogResult.Primary) return;

        var pIdx = Math.Clamp(protoCombo.SelectedIndex, 0, protos.Length - 1);
        var eIdx = Math.Clamp(envCombo.SelectedIndex, 0, envs.Length - 1);
        var protoWire = protos[pIdx].Item1;
        var envWire = envs[eIdx].Item1;
        var address = string.IsNullOrWhiteSpace(addrBox.Text) ? "localhost" : addrBox.Text.Trim();
        var label = string.IsNullOrWhiteSpace(labelBox.Text) ? address : labelBox.Text.Trim();
        var port = ushort.TryParse(portBox.Text?.Trim(), out var parsedPort) ? parsedPort : (ushort)protos[pIdx].Item3;

        try
        {
            var existingRaw = NativeBridge.ConsumeString(NativeBridge.StorageLoadJson(null));
            var vaultObj = (!string.IsNullOrWhiteSpace(existingRaw) ? JsonNode.Parse(existingRaw)?.AsObject() : null)
                ?? new JsonObject
                {
                    ["schema_version"] = 1,
                    ["core_version"] = AppVersion,
                    ["vaults"] = new JsonArray(),
                    ["groups"] = new JsonArray(),
                    ["hosts"] = new JsonArray(),
                    ["keychain_items"] = new JsonArray(),
                    ["tunnels"] = new JsonArray(),
                    ["snippets"] = new JsonArray(),
                    ["workspaces"] = new JsonArray()
                };
            var hostsArr = vaultObj["hosts"] as JsonArray ?? new JsonArray();
            vaultObj["hosts"] = hostsArr;

            var newHostId = editingId ?? $"host-{Guid.NewGuid():N}";
            for (int i = hostsArr.Count - 1; i >= 0; i--)
                if (string.Equals(hostsArr[i]?["id"]?.GetValue<string>(), newHostId, StringComparison.Ordinal)) hostsArr.RemoveAt(i);
            var hostNode = new JsonObject
            {
                ["id"] = newHostId,
                ["vault_id"] = EffectiveWriteVaultScope,
                ["group_id"] = string.IsNullOrWhiteSpace(groupBox.Text) ? "General" : groupBox.Text.Trim(),
                ["label"] = label,
                ["protocol"] = protoWire,
                ["address"] = address,
                ["port"] = port,
                ["username"] = string.IsNullOrWhiteSpace(userBox.Text) ? Environment.UserName : userBox.Text.Trim(),
                ["environment"] = envWire,
                ["safe_mode"] = envWire == "production" ? "guarded" : "off",
                ["jump_chain"] = new JsonArray(),
                ["agent_forwarding"] = false,
                ["tags"] = new JsonArray()
            };
            if (!string.IsNullOrEmpty(existingKcId)) hostNode["keychain_item_id"] = existingKcId;
            if (!string.IsNullOrEmpty(passBox.Password))
            {
                SetVaultSecret("host-secrets", $"host:{newHostId}:password", passBox.Password);
                hostNode.Remove("keychain_item_id");
            }
            if (!string.IsNullOrWhiteSpace(preHookBox.Text)) hostNode["pre_connect_hook"] = preHookBox.Text.Trim();
            if (!string.IsNullOrWhiteSpace(postHookBox.Text)) hostNode["post_disconnect_hook"] = postHookBox.Text.Trim();
            if (protoWire == "rdp")
            {
                hostNode["rdp"] = new JsonObject
                {
                    ["domain"] = "",
                    ["width"] = 1280,
                    ["height"] = 800,
                    ["enable_tls"] = true,
                    ["enable_nla"] = true
                };
            }

            hostsArr.Add(hostNode);
            _ = NativeBridge.ConsumeString(NativeBridge.StorageSaveJson(null, vaultObj.ToJsonString()));
            PromoteDirectHostSecretsIntoKeychain();
            LoadVaultHosts();
            _currentSection = "Hosts";
            RenderSection();
            TerminalStatusText.Text = $"Saved host \"{label}\" ({protoWire.ToUpperInvariant()} · {address}:{port}).";
        }
        catch (Exception saveEx)
        {
            TerminalStatusText.Text = $"Failed to save host: {saveEx.Message}";
        }
    }

    private async void OnImportHostsClick(object sender, RoutedEventArgs e)
    {
        var formatCombo = new ComboBox
        {
            HorizontalAlignment = HorizontalAlignment.Stretch,
            SelectedIndex = 0
        };
        var formatIds = new List<string>();
        var rawFormats = NativeBridge.ConsumeString(NativeBridge.ImportFormatsJson());
        if (!string.IsNullOrWhiteSpace(rawFormats))
        {
            try
            {
                using var doc = JsonDocument.Parse(rawFormats);
                if (doc.RootElement.TryGetProperty("formats", out var arr) && arr.ValueKind == JsonValueKind.Array)
                {
                    foreach (var item in arr.EnumerateArray())
                    {
                        var id = item.TryGetProperty("id", out var idEl) ? idEl.GetString() : null;
                        var name = item.TryGetProperty("name", out var nEl) ? nEl.GetString() : null;
                        if (!string.IsNullOrEmpty(id) && !string.IsNullOrEmpty(name))
                        {
                            formatIds.Add(id);
                            formatCombo.Items.Add(name);
                        }
                    }
                }
            }
            catch (JsonException)
            {
                // Fall back to default Auto-Detect option below
            }
        }
        if (formatIds.Count == 0)
        {
            formatIds.Add("auto");
            formatCombo.Items.Add("Auto-Detect");
        }
        formatCombo.SelectedIndex = 0;

        var pathBox = new TextBox
        {
            Header = "Export File Path (optional)",
            PlaceholderText = @"C:\path\to\putty.reg, sessions.mxtsessions, confCons.xml, config.yaml, or .rdp"
        };
        var pasteBox = new TextBox
        {
            Header = "Or Paste Export Contents",
            PlaceholderText = "Paste OpenSSH config, PuTTY .reg, MobaXterm .mxtsessions, Tabby config.yaml, SecureCRT XML, Royal TSX, mRemoteNG, Electerm, iTerm2, .rdp, or CSV/JSON…",
            AcceptsReturn = true,
            TextWrapping = TextWrapping.Wrap,
            Height = 140
        };

        var panel = new StackPanel { Spacing = 10, MinWidth = 460 };
        panel.Children.Add(new TextBlock
        {
            Text = "Import hosts, groups, and tunnels from clients with verified native exports: OpenSSH, PuTTY, MobaXterm, Tabby, SecureCRT, Royal TSX, mRemoteNG, Electerm, iTerm2, Microsoft .rdp, or CSV/JSON.",
            TextWrapping = TextWrapping.Wrap,
            Foreground = Solid("#8E8E8E"),
            FontSize = 12
        });
        panel.Children.Add(formatCombo);
        panel.Children.Add(pathBox);
        panel.Children.Add(pasteBox);

        var dialog = new ContentDialog
        {
            Title = "Import Connections",
            Content = panel,
            PrimaryButtonText = "Import",
            CloseButtonText = "Cancel",
            DefaultButton = ContentDialogButton.Primary,
            XamlRoot = RootGrid.XamlRoot
        };

        if (await dialog.ShowAsync() != ContentDialogResult.Primary) return;

        var fmtId = formatCombo.SelectedIndex >= 0 && formatCombo.SelectedIndex < formatIds.Count
            ? formatIds[formatCombo.SelectedIndex]
            : "auto";
        string payload;
        string? filename = null;
        var filePath = pathBox.Text?.Trim();
        if (!string.IsNullOrEmpty(filePath) && File.Exists(filePath))
        {
            payload = await File.ReadAllTextAsync(filePath);
            filename = Path.GetFileName(filePath);
        }
        else
        {
            payload = pasteBox.Text ?? string.Empty;
        }
        if (string.IsNullOrWhiteSpace(payload))
        {
            TerminalStatusText.Text = "Import skipped: provide a file path or paste export text.";
            return;
        }

        var parsedRaw = NativeBridge.ConsumeString(NativeBridge.ImportParseJson(fmtId, payload, filename, "personal"));
        if (string.IsNullOrWhiteSpace(parsedRaw))
        {
            TerminalStatusText.Text = "Import failed: empty parser response.";
            return;
        }

        try
        {
            var parsedNode = JsonNode.Parse(parsedRaw)?.AsObject();
            if (parsedNode is null || parsedNode["ok"]?.GetValue<bool>() != true)
            {
                var err = parsedNode?["error"]?.GetValue<string>() ?? "invalid export payload";
                TerminalStatusText.Text = $"Import failed: {err}";
                return;
            }
            var detectedName = parsedNode["detected_format_name"]?.GetValue<string>() ?? fmtId;
            var newHosts = parsedNode["hosts"] as JsonArray ?? new JsonArray();
            var newTunnels = parsedNode["tunnels"] as JsonArray ?? new JsonArray();

            var existingRaw = NativeBridge.ConsumeString(NativeBridge.StorageLoadJson(null));
            var vaultObj = (!string.IsNullOrWhiteSpace(existingRaw) ? JsonNode.Parse(existingRaw)?.AsObject() : null)
                ?? new JsonObject
                {
                    ["schema_version"] = 1,
                    ["core_version"] = AppVersion,
                    ["vaults"] = new JsonArray(),
                    ["groups"] = new JsonArray(),
                    ["hosts"] = new JsonArray(),
                    ["keychain_items"] = new JsonArray(),
                    ["tunnels"] = new JsonArray(),
                    ["snippets"] = new JsonArray(),
                    ["workspaces"] = new JsonArray()
                };

            var hostsArr = vaultObj["hosts"] as JsonArray ?? new JsonArray();
            vaultObj["hosts"] = hostsArr;
            var tunnelsArr = vaultObj["tunnels"] as JsonArray ?? new JsonArray();
            vaultObj["tunnels"] = tunnelsArr;

            var existingIds = new HashSet<string>(StringComparer.Ordinal);
            foreach (var h in hostsArr)
            {
                var id = h?["id"]?.GetValue<string>();
                if (!string.IsNullOrEmpty(id)) existingIds.Add(id);
            }
            var hostsAdded = 0;
            foreach (var h in newHosts)
            {
                var id = h?["id"]?.GetValue<string>() ?? "";
                if (!string.IsNullOrEmpty(id) && existingIds.Add(id))
                {
                    hostsArr.Add(h!.DeepClone());
                    hostsAdded++;
                }
            }

            var existingTunIds = new HashSet<string>(StringComparer.Ordinal);
            foreach (var t in tunnelsArr)
            {
                var id = t?["id"]?.GetValue<string>();
                if (!string.IsNullOrEmpty(id)) existingTunIds.Add(id);
            }
            var tunnelsAdded = 0;
            foreach (var t in newTunnels)
            {
                var id = t?["id"]?.GetValue<string>() ?? "";
                if (!string.IsNullOrEmpty(id) && existingTunIds.Add(id))
                {
                    tunnelsArr.Add(t!.DeepClone());
                    tunnelsAdded++;
                }
            }

            _ = NativeBridge.ConsumeString(NativeBridge.StorageSaveJson(null, vaultObj.ToJsonString()));
            LoadVaultHosts();
            _currentSection = "Hosts";
            RenderSection();
            TerminalStatusText.Text = $"Imported {hostsAdded} host(s) & {tunnelsAdded} tunnel(s) from {detectedName}.";
        }
        catch (Exception ex)
        {
            TerminalStatusText.Text = $"Import error: {ex.Message}";
        }
    }

    private void OnRunCommandClick(object sender, RoutedEventArgs e)
    {
        var cmd = CommandInputBox.Text?.Trim();
        if (string.IsNullOrEmpty(cmd)) return;
        var verdict = NativeBridge.ConsumeString(NativeBridge.SafeModeEvaluateJson(cmd, 3, 2, 1));
        if (verdict is not null && verdict.Contains("Challenge", StringComparison.Ordinal))
        {
            TerminalStatusText.Text = $"SAFE MODE INTERCEPTED: {cmd} (Windows Hello confirmation required)";
            TerminalStatusText.Foreground = Solid("#E5484D");
            return;
        }
        TerminalStatusText.Text = $"Safe Mode allowed: {cmd}";
        TerminalStatusText.Foreground = Solid("#22C55E");
        CommandInputBox.Text = string.Empty;
    }

    private void OnOpenPaletteClick(object sender, RoutedEventArgs e)
    {
        SearchBox.Focus(FocusState.Programmatic);
    }

    private void OnOpenAiClick(object sender, RoutedEventArgs e)
    {
        var prompt = CommandInputBox.Text?.Trim();
        if (string.IsNullOrEmpty(prompt))
        {
            TerminalStatusText.Text = "Type a natural-language task in the command bar, then click AI (Ctrl+Shift+K).";
            return;
        }
        var raw = NativeBridge.ConsumeString(NativeBridge.AiCompleteJson("cloudflare", _accessToken, null, prompt, 3));
        TerminalStatusText.Text = raw ?? "AI request failed";
    }

    private async void OnOpenAccountClick(object sender, RoutedEventArgs e)
    {
        var panel = new StackPanel { Spacing = 12, MinWidth = 380 };
        panel.Children.Add(new TextBlock
        {
            Text = string.IsNullOrEmpty(_cachedAccountEmail)
                ? "Sync encrypted hosts, SSH keys, and team vaults across all your devices."
                : $"Signed in as {_cachedAccountEmail} · Synced & end-to-end encrypted.",
            TextWrapping = TextWrapping.Wrap,
            Foreground = Solid("#8E8E8E"),
            FontSize = 12.5
        });

        var googleBtn = new Button
        {
            Content = "Continue with Google",
            HorizontalAlignment = HorizontalAlignment.Stretch,
            Height = 38,
            Background = Solid("#F5F5F5"),
            Foreground = Solid("#111111"),
            FontWeight = Microsoft.UI.Text.FontWeights.SemiBold,
            CornerRadius = new CornerRadius(8)
        };
        googleBtn.Click += async (_, _) =>
        {
            var url = $"{_serverOrigin.TrimEnd('/')}/oauth/authorize?response_type=code&client_id=termbase-windows&redirect_uri=app.termbase%3A%2F%2Foauth%2Fcallback&scope=openid+email+offline_access+app&provider=google";
            if (Uri.TryCreate(url, UriKind.Absolute, out var uri))
                await Windows.System.Launcher.LaunchUriAsync(uri);
        };

        var emailBtn = new Button
        {
            Content = "Continue with Email or Passkey  →",
            HorizontalAlignment = HorizontalAlignment.Stretch,
            Height = 38,
            Background = Solid("#1E1E1E"),
            BorderBrush = Solid("#333333"),
            Foreground = Solid("#F5F5F5"),
            FontWeight = Microsoft.UI.Text.FontWeights.SemiBold,
            CornerRadius = new CornerRadius(8)
        };
        emailBtn.Click += async (_, _) =>
        {
            var portal = _serverOrigin.Contains("api.termbase.app", StringComparison.OrdinalIgnoreCase)
                ? "https://account.termbase.app"
                : _serverOrigin.TrimEnd('/');
            if (Uri.TryCreate(portal, UriKind.Absolute, out var uri))
                await Windows.System.Launcher.LaunchUriAsync(uri);
        };

        var signUpLink = new HyperlinkButton
        {
            Content = "New to TermBase? Create a free account",
            NavigateUri = new Uri("https://account.termbase.app/?mode=register"),
            HorizontalAlignment = HorizontalAlignment.Center,
            FontSize = 12
        };

        var tokenBox = new PasswordBox { PlaceholderText = "Paste desktop token from account.termbase.app…" };
        var tokenBtn = new Button
        {
            Content = "Connect Token & Sync Orgs",
            Background = Solid("#22C55E"),
            Foreground = Solid("#0D0D0D"),
            FontWeight = Microsoft.UI.Text.FontWeights.SemiBold
        };
        var tokenPanel = new StackPanel { Spacing = 8 };
        tokenPanel.Children.Add(tokenBox);
        tokenPanel.Children.Add(tokenBtn);
        var tokenExpander = new Expander
        {
            Header = "Paste desktop token from web portal",
            HorizontalAlignment = HorizontalAlignment.Stretch,
            Content = tokenPanel
        };

        var originBox = new TextBox
        {
            PlaceholderText = "https://termbase.company.internal",
            Text = _serverOrigin
        };
        var applyOriginBtn = new Button
        {
            Content = "Connect",
            Background = Solid("#22C55E"),
            Foreground = Solid("#0D0D0D"),
            FontWeight = Microsoft.UI.Text.FontWeights.SemiBold
        };
        applyOriginBtn.Click += (_, _) =>
        {
            var candidate = originBox.Text?.Trim().TrimEnd('/') ?? "";
            if (candidate.StartsWith("https://", StringComparison.OrdinalIgnoreCase) || candidate.StartsWith("http://127.0.0.1", StringComparison.OrdinalIgnoreCase))
            {
                _serverOrigin = candidate;
                TerminalStatusText.Text = $"Connected server: {_serverOrigin}";
            }
        };
        var shPanel = new StackPanel { Spacing = 8 };
        shPanel.Children.Add(originBox);
        shPanel.Children.Add(applyOriginBtn);
        var selfHostExpander = new Expander
        {
            Header = "Self-hosted server",
            HorizontalAlignment = HorizontalAlignment.Stretch,
            Content = shPanel
        };

        panel.Children.Add(googleBtn);
        panel.Children.Add(emailBtn);
        panel.Children.Add(signUpLink);
        panel.Children.Add(tokenExpander);
        panel.Children.Add(selfHostExpander);
        panel.Children.Add(MakeMutedText("End-to-end encrypted · Built by Pixel Haven"));

        var dialog = new ContentDialog
        {
            Title = string.IsNullOrEmpty(_cachedAccountEmail) ? "Sign in to TermBase" : "TermBase Account",
            Content = panel,
            CloseButtonText = "Done",
            XamlRoot = RootGrid.XamlRoot
        };
        tokenBtn.Click += async (_, _) =>
        {
            var pasted = tokenBox.Password?.Trim() ?? "";
            if (string.IsNullOrEmpty(pasted)) return;
            _accessToken = pasted;
            SetVaultSecret("cloud", "oauth-access-token", pasted);
            dialog.Hide();
            await RefreshCloudWorkspaceAsync();
        };
        await dialog.ShowAsync();
    }

    private async void OnCheckUpdatesClick(object sender, RoutedEventArgs e)
    {
        await CheckForUpdatesAsync(interactive: true);
    }

    private async Task CheckForUpdatesAsync(bool interactive)
    {
        if (interactive)
        {
            OtaStatusText.Text = "Checking for updates…";
        }
        try
        {
            var arch = System.Runtime.InteropServices.RuntimeInformation.ProcessArchitecture == System.Runtime.InteropServices.Architecture.Arm64
                ? "arm64"
                : "x64";
            var url = $"{_serverOrigin.TrimEnd('/')}/v2/updates/latest?platform=windows&arch={arch}&current_version={Uri.EscapeDataString(AppVersion)}&current_build={AppBuildNumber}";
            using var req = new HttpRequestMessage(HttpMethod.Get, url);
            req.Headers.Add("Accept", "application/json");
            req.Headers.Add("User-Agent", $"TermBase-Windows/{AppVersion}");
            using var resp = await UpdateHttp.SendAsync(req);
            var body = await resp.Content.ReadAsStringAsync();
            if (!resp.IsSuccessStatusCode)
            {
                if (interactive)
                {
                    OtaStatusText.Text = "Update check failed";
                    await ShowUpdateDialogAsync("Update Check Failed", $"Update server returned HTTP {(int)resp.StatusCode}.", null);
                }
                return;
            }
            using var doc = JsonDocument.Parse(body);
            var root = doc.RootElement;
            var available = root.TryGetProperty("update_available", out var av) && av.GetBoolean();
            var latestVer = root.TryGetProperty("latest_version", out var lv) ? lv.GetString() ?? AppVersion : AppVersion;
            var latestBuild = root.TryGetProperty("build_number", out var bn) && bn.TryGetInt32(out var b) ? b : AppBuildNumber;
            var notes = root.TryGetProperty("release_notes", out var rn) ? rn.GetString() ?? "" : "";
            var kid = root.TryGetProperty("signing_kid", out var sk) ? sk.GetString() ?? "" : "";

            string? downloadUrl = null;
            string? shaPreview = null;
            if (root.TryGetProperty("artifact", out var art) && art.ValueKind == JsonValueKind.Object)
            {
                downloadUrl = art.TryGetProperty("download_url", out var du) ? du.GetString() : null;
                var sha = art.TryGetProperty("sha256", out var sh) ? sh.GetString() : null;
                if (!string.IsNullOrEmpty(sha) && sha.Length >= 16)
                {
                    shaPreview = sha[..16] + "…";
                }
            }

            if (available && !string.IsNullOrWhiteSpace(downloadUrl))
            {
                OtaStatusText.Text = $"Update v{latestVer} (b{latestBuild}) ready";
                OtaStatusText.Foreground = Solid("#22C55E");
                if (interactive)
                {
                    var detail = $"TermBase v{latestVer} (build {latestBuild}) is available."
                        + (string.IsNullOrWhiteSpace(notes) ? "" : $"\n\n{notes}")
                        + (string.IsNullOrWhiteSpace(shaPreview) ? "" : $"\n\nSHA-256: {shaPreview}")
                        + (string.IsNullOrWhiteSpace(kid) ? "" : $" · Signed ({kid[..Math.Min(12, kid.Length)]})");
                    await ShowUpdateDialogAsync("Software Update Available", detail, downloadUrl);
                }
            }
            else
            {
                OtaStatusText.Text = $"Up to date · v{AppVersion} (b{AppBuildNumber})";
                OtaStatusText.Foreground = Solid("#22C55E");
                if (interactive)
                {
                    await ShowUpdateDialogAsync(
                        "TermBase is Up to Date",
                        $"You are running the latest verified release (v{AppVersion}, build {AppBuildNumber}).",
                        null);
                }
            }
        }
        catch (Exception ex)
        {
            if (interactive)
            {
                OtaStatusText.Text = "Update check failed";
                await ShowUpdateDialogAsync("Update Check Failed", ex.Message, null);
            }
        }
    }

    private async Task ShowUpdateDialogAsync(string title, string message, string? downloadUrl)
    {
        if (RootGrid.XamlRoot is null) return;
        var panel = new StackPanel { Spacing = 10, MinWidth = 400 };
        panel.Children.Add(new TextBlock
        {
            Text = message,
            TextWrapping = TextWrapping.Wrap,
            Foreground = Solid("#E5E5E5"),
            FontSize = 12.5
        });
        panel.Children.Add(MakeMutedText($"Installed v{AppVersion} (build {AppBuildNumber}) · {_serverOrigin}"));
        var dialog = new ContentDialog
        {
            Title = title,
            Content = panel,
            PrimaryButtonText = string.IsNullOrWhiteSpace(downloadUrl) ? null : "Download Update",
            CloseButtonText = string.IsNullOrWhiteSpace(downloadUrl) ? "Done" : "Later",
            DefaultButton = string.IsNullOrWhiteSpace(downloadUrl) ? ContentDialogButton.Close : ContentDialogButton.Primary,
            XamlRoot = RootGrid.XamlRoot
        };
        if (await dialog.ShowAsync() == ContentDialogResult.Primary
            && !string.IsNullOrWhiteSpace(downloadUrl)
            && Uri.TryCreate(downloadUrl, UriKind.Absolute, out var uri))
        {
            await Windows.System.Launcher.LaunchUriAsync(uri);
        }
    }

    private static TextBlock MakeMutedText(string text) => new()
    {
        Text = text,
        Foreground = Solid("#8E8E8E"),
        TextWrapping = TextWrapping.Wrap,
        FontSize = 12
    };

    private static SolidColorBrush Solid(string hex)
    {
        var h = hex.TrimStart('#');
        return new SolidColorBrush(Color.FromArgb(
            255,
            Convert.ToByte(h[0..2], 16),
            Convert.ToByte(h[2..4], 16),
            Convert.ToByte(h[4..6], 16)
        ));
    }
}
