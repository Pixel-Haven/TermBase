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
using Windows.Security.Credentials;
using Windows.UI;

namespace TermBase.WinUI;

public sealed partial class MainWindow : Window
{
    private const string AppVersion = "0.1.0";
    private const int AppBuildNumber = 5;
    private const string VaultResourceName = "app.termbase.cloud";
    private static readonly HttpClient UpdateHttp = new() { Timeout = TimeSpan.FromSeconds(12) };
    private string _serverOrigin = "https://api.termbase.app";
    private string _currentSection = "Hosts";
    private string? _accessToken = null;
    private string _cachedAccountEmail = "";
    private nint _rdpHandle = nint.Zero;
    private ulong _lastRdpGen = ulong.MaxValue;
    private WriteableBitmap? _rdpBitmap;
    private readonly DispatcherTimer _rdpTimer;
    private readonly List<JsonElement> _hosts = new();

    private sealed record CloudUiCache(string Origin, string Email);

    public MainWindow()
    {
        LoadPersistedCloudSession();
        InitializeComponent();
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
        LoadVaultHosts();
        RenderSection();
        _ = CheckForUpdatesAsync(interactive: false);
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
                }
            }
            var vault = new PasswordVault();
            var cred = vault.Retrieve(VaultResourceName, _serverOrigin);
            cred.RetrievePassword();
            if (!string.IsNullOrWhiteSpace(cred.Password)) _accessToken = cred.Password;
        }
        catch
        {
            // No persisted session yet
        }
    }

    private void LoadVaultHosts()
    {
        _hosts.Clear();
        var raw = NativeBridge.ConsumeString(NativeBridge.StorageLoadJson(null));
        if (string.IsNullOrWhiteSpace(raw)) return;
        try
        {
            using var doc = JsonDocument.Parse(raw);
            if (doc.RootElement.TryGetProperty("hosts", out var arr) && arr.ValueKind == JsonValueKind.Array)
            {
                foreach (var item in arr.EnumerateArray())
                {
                    _hosts.Add(item.Clone());
                }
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
            var query = SearchBox.Text?.Trim().ToLowerInvariant() ?? string.Empty;
            if (_hosts.Count == 0)
            {
                MainContentPanel.Children.Add(MakeMutedText("No saved hosts yet. Click + New Host to persist an SSH, RDP, Mosh, Serial, or Local PTY connection via tb-storage."));
                return;
            }
            foreach (var h in _hosts)
            {
                var label = h.TryGetProperty("label", out var l) ? l.GetString() ?? "host" : "host";
                var addr = h.TryGetProperty("address", out var a) ? a.GetString() ?? "" : "";
                var proto = h.TryGetProperty("protocol", out var p) ? p.GetString() ?? "ssh" : "ssh";
                var env = h.TryGetProperty("environment", out var e) ? e.GetString() ?? "default" : "default";
                var user = h.TryGetProperty("username", out var u) ? u.GetString() ?? "Administrator" : "Administrator";
                var port = h.TryGetProperty("port", out var pt) && pt.TryGetInt32(out var pv) ? (ushort)pv : (proto == "rdp" ? (ushort)3389 : (ushort)22);
                if (!string.IsNullOrEmpty(query) && !label.ToLowerInvariant().Contains(query) && !addr.ToLowerInvariant().Contains(query))
                    continue;

                var card = new Border
                {
                    Background = Solid("#232323"),
                    BorderBrush = Solid("#333333"),
                    BorderThickness = new Thickness(1),
                    CornerRadius = new CornerRadius(6),
                    Padding = new Thickness(12, 10, 12, 10)
                };
                var grid = new Grid();
                grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
                grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

                var meta = new StackPanel { Spacing = 2 };
                meta.Children.Add(new TextBlock { Text = label, Foreground = Solid("#E5E5E5"), FontWeight = Microsoft.UI.Text.FontWeights.SemiBold });
                meta.Children.Add(new TextBlock { Text = $"{proto.ToUpperInvariant()} · {addr}:{port} · {env.ToUpperInvariant()}", Foreground = Solid("#8E8E8E"), FontFamily = new FontFamily("Consolas"), FontSize = 11 });
                grid.Children.Add(meta);

                var btn = new Button { Content = "Connect", Background = Solid(env == "production" ? "#E5484D" : "#22C55E"), Foreground = Solid("#FFFFFF") };
                Grid.SetColumn(btn, 1);
                btn.Click += (_, _) => LaunchHostStatus(label, proto, addr, port, user);
                grid.Children.Add(btn);
                card.Child = grid;
                MainContentPanel.Children.Add(card);
            }
            return;
        }

        var message = _currentSection switch
        {
            "SFTP" => "Dual-pane SFTP file browser for browsing, uploading, and managing files on your SSH servers.",
            "Port Forwarding" => "Create Local (-L), Remote (-R), and Dynamic SOCKS5 (-D) tunnels to reach private services securely.",
            "Keychain" => "Reusable SSH keys and credentials encrypted locally in Windows Credential Manager.",
            "Snippets" => "Reusable command templates ready to run in a single terminal or broadcast across panes.",
            "Workspaces" => "Saved split-pane terminal layouts restored in one click.",
            "Known Hosts" => "Verified SSH server key fingerprints pinned automatically on first connection.",
            "Org & Team Vaults" => !string.IsNullOrEmpty(_cachedAccountEmail)
                ? $"Signed in as {_cachedAccountEmail} ({_serverOrigin}) · Encrypted Organization & Team vaults active."
                : (_accessToken is not null
                    ? $"Signed in ({_serverOrigin}) · Encrypted Organization & Team vaults active."
                    : "Sign in with Google or Email/Passkey to share end-to-end encrypted vaults across your organizations and teams."),
            _ => ""
        };
        MainContentPanel.Children.Add(new TextBlock { Text = _currentSection, Foreground = Solid("#E5E5E5"), FontSize = 16, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold });
        MainContentPanel.Children.Add(MakeMutedText(message));
    }

    private void LaunchHostStatus(string label, string proto, string addr, ushort port, string user)
    {
        ActiveTabTitle.Text = label;
        if (string.Equals(proto, "rdp", StringComparison.OrdinalIgnoreCase))
        {
            CloseActiveRdp();
            MainScrollViewer.Visibility = Visibility.Collapsed;
            RdpHostPanel.Visibility = Visibility.Visible;
            RdpBannerText.Text = $"RDP · {user}@{addr}:{port} · TLS + NLA · Connecting…";
            _rdpHandle = NativeBridge.RdpSessionOpen(addr, port, null, user, null, 1280, 800, 1, 1);
            if (_rdpHandle != nint.Zero)
            {
                _rdpTimer.Start();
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
        _lastRdpGen = ulong.MaxValue;
    }

    private unsafe void OnRdpFrameTick(object? sender, object e)
    {
        if (_rdpHandle == nint.Zero) return;
        var status = NativeBridge.ConsumeString(NativeBridge.RdpSessionStatusJson(_rdpHandle));
        if (!string.IsNullOrEmpty(status))
        {
            RdpBannerText.Text = $"RDP · {status}";
        }
        var lease = NativeBridge.RdpSessionLockFrame(_rdpHandle);
        try
        {
            if (lease.Pixels == nint.Zero || lease.Width == 0 || lease.Height == 0 || lease.DirtyGen == _lastRdpGen)
                return;
            _lastRdpGen = lease.DirtyGen;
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
        if (_rdpHandle == nint.Zero) return;
        var pt = e.GetCurrentPoint(RdpImage).Position;
        NativeBridge.RdpSessionSendMouse(_rdpHandle, 0, (ushort)Math.Clamp(pt.X, 0, 65535), (ushort)Math.Clamp(pt.Y, 0, 65535), 0, 0);
    }

    private void OnRdpPointerPressed(object sender, PointerRoutedEventArgs e)
    {
        if (_rdpHandle == nint.Zero) return;
        var cp = e.GetCurrentPoint(RdpImage);
        byte btn = cp.Properties.IsRightButtonPressed ? (byte)2 : (cp.Properties.IsMiddleButtonPressed ? (byte)1 : (byte)0);
        NativeBridge.RdpSessionSendMouse(_rdpHandle, 1, (ushort)Math.Clamp(cp.Position.X, 0, 65535), (ushort)Math.Clamp(cp.Position.Y, 0, 65535), btn, 0);
    }

    private void OnRdpPointerReleased(object sender, PointerRoutedEventArgs e)
    {
        if (_rdpHandle == nint.Zero) return;
        var pt = e.GetCurrentPoint(RdpImage).Position;
        NativeBridge.RdpSessionSendMouse(_rdpHandle, 2, (ushort)Math.Clamp(pt.X, 0, 65535), (ushort)Math.Clamp(pt.Y, 0, 65535), 0, 0);
    }

    private void OnRdpPointerWheelChanged(object sender, PointerRoutedEventArgs e)
    {
        if (_rdpHandle == nint.Zero) return;
        var cp = e.GetCurrentPoint(RdpImage);
        NativeBridge.RdpSessionSendMouse(_rdpHandle, 3, (ushort)Math.Clamp(cp.Position.X, 0, 65535), (ushort)Math.Clamp(cp.Position.Y, 0, 65535), 0, (short)Math.Clamp(cp.Properties.MouseWheelDelta, short.MinValue, short.MaxValue));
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
        if (VaultScopeSelector?.SelectedItem is ComboBoxItem item && item.Tag as string == "manage")
        {
            _currentSection = "Org & Team Vaults";
            RenderSection();
        }
    }

    private void OnVaultsTabClick(object sender, RoutedEventArgs e)
    {
        _currentSection = "Hosts";
        RenderSection();
    }

    private void OnSearchChanged(object sender, TextChangedEventArgs e) => RenderSection();

    private async void OnNewHostClick(object sender, RoutedEventArgs e)
    {
        var labelBox = new TextBox { Header = "Label", PlaceholderText = "e.g. prod-api-01" };
        var protoCombo = new ComboBox { Header = "Protocol", HorizontalAlignment = HorizontalAlignment.Stretch };
        var protos = new[] { ("ssh", "SSH", 22), ("rdp", "RDP (Windows Desktop)", 3389), ("mosh", "Mosh", 22), ("telnet", "Telnet", 23), ("local_pty", "Local Shell", 0) };
        foreach (var (_, title, _) in protos) protoCombo.Items.Add(title);
        protoCombo.SelectedIndex = 0;

        var addrBox = new TextBox { Header = "Host / IP Address", PlaceholderText = "10.0.1.25 or server.example.com" };
        var portBox = new TextBox { Header = "Port", Text = "22" };
        var userBox = new TextBox { Header = "Username", PlaceholderText = "root or Administrator" };
        var groupBox = new TextBox { Header = "Group", Text = "General" };

        var envCombo = new ComboBox { Header = "Environment", HorizontalAlignment = HorizontalAlignment.Stretch };
        var envs = new[] { ("local", "Local"), ("development", "Development"), ("staging", "Staging"), ("production", "Production (Safe Mode Guarded)") };
        foreach (var (_, title) in envs) envCombo.Items.Add(title);
        envCombo.SelectedIndex = 0;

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
        panel.Children.Add(groupBox);
        panel.Children.Add(envCombo);
        panel.Children.Add(preHookBox);
        panel.Children.Add(postHookBox);

        var scroll = new ScrollViewer { Content = panel, MaxHeight = 460 };
        var dialog = new ContentDialog
        {
            Title = "New Host Connection",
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

            var hostNode = new JsonObject
            {
                ["id"] = $"host-{Guid.NewGuid():N}",
                ["vault_id"] = "personal",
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
            LoadVaultHosts();
            _currentSection = "Hosts";
            RenderSection();
            TerminalStatusText.Text = $"Saved host \"{label}\" ({protoWire.ToUpperInvariant()} · {address}:{port}).";
        }
        catch (Exception ex)
        {
            TerminalStatusText.Text = $"Failed to save host: {ex.Message}";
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
        panel.Children.Add(selfHostExpander);
        panel.Children.Add(MakeMutedText("End-to-end encrypted · Built by Pixel Haven"));

        var dialog = new ContentDialog
        {
            Title = string.IsNullOrEmpty(_cachedAccountEmail) ? "Sign in to TermBase" : "TermBase Account",
            Content = panel,
            CloseButtonText = "Done",
            XamlRoot = RootGrid.XamlRoot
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
                : "amd64";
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
