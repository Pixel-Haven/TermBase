using System.Text.Json;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using TermBase.WinUI.Controls;
using TermBase.WinUI.Interop;
using TermBase.WinUI.Models;
using TermBase.WinUI.Theme;
using Windows.System;

namespace TermBase.WinUI;

public sealed partial class MainWindow
{
    private readonly List<OpenWorkspaceTab> _openTabs = new();
    private string? _activeTabId; // null == Vaults Launcher tab
    private int _localShellCounter = 0;
    private bool _broadcastEnabled = false;

    // Persistent live session controls keyed by tabId (and tabId + ":split" for secondary split pane)
    private readonly Dictionary<string, NativeTerminalCanvas> _termCanvases = new();
    private readonly Dictionary<string, NativeRdpCanvas> _rdpCanvases = new();
    private readonly Dictionary<string, string> _tabErrors = new();
    private readonly Dictionary<string, (ushort cols, ushort rows)> _tabDims = new();
    private readonly Dictionary<string, TextBlock> _tabFingerprintBlocks = new();

    private void RebuildTopTabStrip()
    {
        var p = CurrentPalette;
        // Style Vaults pinned tab
        var vaultsActive = _activeTabId is null;
        VaultsTabBtn.Background = PureNeutralTokens.Brush(vaultsActive ? p.ActiveTab : p.Toolbar);
        VaultsTabBtn.BorderBrush = PureNeutralTokens.Brush(vaultsActive ? p.BrandEmerald : p.Border);
        VaultsTabBtn.Foreground = PureNeutralTokens.Brush(p.Text);

        SessionTabsStrip.Children.Clear();
        foreach (var tab in _openTabs)
        {
            var isActive = string.Equals(_activeTabId, tab.Id, StringComparison.Ordinal);
            var envAccent = PureNeutralTokens.EnvAccentHex(tab.Environment, p);

            var pillGrid = new Grid
            {
                Height = 26,
                MinWidth = 110,
                MaxWidth = 210,
                CornerRadius = new CornerRadius(7),
                Background = PureNeutralTokens.Brush(isActive ? p.ActiveTab : p.Toolbar),
                BorderBrush = PureNeutralTokens.Brush(p.Border),
                BorderThickness = new Thickness(1),
            };
            pillGrid.RowDefinitions.Add(new RowDefinition { Height = new GridLength(1, GridUnitType.Star) });
            pillGrid.RowDefinitions.Add(new RowDefinition { Height = new GridLength(2) });

            var rowContent = new Grid { Padding = new Thickness(8, 0, 4, 0) };
            rowContent.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            rowContent.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            rowContent.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

            var iconGlyph = tab.Kind switch
            {
                WorkspaceTabKind.Rdp => "\uE7F4",
                WorkspaceTabKind.Sftp => "\uE8B7",
                WorkspaceTabKind.PortForwarding => "\uE968",
                _ => tab.Protocol == "local_pty" ? "\uE756" : "\uE756",
            };
            var icon = new FontIcon
            {
                Glyph = iconGlyph,
                FontSize = 11,
                Foreground = PureNeutralTokens.Brush(envAccent),
                Margin = new Thickness(0, 0, 6, 0),
                VerticalAlignment = VerticalAlignment.Center,
            };
            Grid.SetColumn(icon, 0);

            var title = new TextBlock
            {
                Text = tab.Title,
                Foreground = PureNeutralTokens.Brush(isActive ? p.Text : p.Muted),
                FontSize = 11.5,
                FontWeight = isActive ? Microsoft.UI.Text.FontWeights.SemiBold : Microsoft.UI.Text.FontWeights.Normal,
                TextTrimming = TextTrimming.CharacterEllipsis,
                VerticalAlignment = VerticalAlignment.Center,
            };
            Grid.SetColumn(title, 1);

            var closeBtn = new Button
            {
                Content = "×",
                Background = new SolidColorBrush(Microsoft.UI.Colors.Transparent),
                BorderThickness = new Thickness(0),
                Foreground = PureNeutralTokens.Brush(p.Muted),
                FontSize = 12,
                Padding = new Thickness(4, 0, 4, 0),
                Height = 20,
                MinWidth = 20,
                VerticalAlignment = VerticalAlignment.Center,
            };
            var capturedId = tab.Id;
            closeBtn.Click += (_, _) => CloseTab(capturedId);
            Grid.SetColumn(closeBtn, 2);

            rowContent.Children.Add(icon);
            rowContent.Children.Add(title);
            rowContent.Children.Add(closeBtn);
            Grid.SetRow(rowContent, 0);
            pillGrid.Children.Add(rowContent);

            // 2px bottom environment accent strip when active
            var accentStrip = new Border
            {
                Height = 2,
                Background = PureNeutralTokens.Brush(isActive ? envAccent : "00000000"),
            };
            Grid.SetRow(accentStrip, 1);
            pillGrid.Children.Add(accentStrip);

            pillGrid.PointerPressed += (_, e) =>
            {
                var pt = e.GetCurrentPoint(pillGrid);
                if (pt.Properties.IsMiddleButtonPressed)
                {
                    CloseTab(capturedId);
                }
                else
                {
                    SelectTab(capturedId);
                }
            };
            SessionTabsStrip.Children.Add(pillGrid);
        }
    }

    private void SelectTab(string? tabId)
    {
        _activeTabId = tabId;
        RebuildTopTabStrip();
        RenderActiveWorkspace();
        RebuildSidebarHostList();
    }

    private void OpenLocalShellTab()
    {
        _localShellCounter++;
        var title = _localShellCounter == 1 ? "Local Shell" : $"Local Shell {_localShellCounter}";
        var tab = new OpenWorkspaceTab
        {
            Id = $"local-{Guid.NewGuid():N}",
            Kind = WorkspaceTabKind.Terminal,
            Title = title,
            Protocol = "local_pty",
            Environment = "local",
            Address = "localhost",
            Port = 0,
            Username = Environment.UserName,
            SafeModeLevel = "off",
        };
        _openTabs.Add(tab);
        EnsureTerminalCanvas(tab.Id, tab.Protocol, tab.Address, tab.Port, tab.Username, null, null, tab.Id, isSplitPane: false);
        SelectTab(tab.Id);
    }

    private void OpenHostTab(JsonElement host)
    {
        try
        {
            var hid = GetStr(host, "id");
            var label = GetStr(host, "label", "Host");
            var proto = GetStr(host, "protocol", "ssh").ToLowerInvariant();
            var addr = GetStr(host, "address", "localhost");
            var port = (ushort)Math.Clamp(GetInt(host, "port", proto == "rdp" ? 3389 : 22), 0, 65535);
            var user = GetStr(host, "username", Environment.UserName);
            var env = GetStr(host, "environment", "default").ToLowerInvariant();
            var domain = GetStr(host, "domain", "");
            var enableTls = !host.TryGetProperty("rdp_enable_tls", out var tlsEl) || tlsEl.ValueKind != JsonValueKind.False;
            var enableNla = !host.TryGetProperty("rdp_enable_nla", out var nlaEl) || nlaEl.ValueKind != JsonValueKind.False;
            if (host.TryGetProperty("rdp", out var rdpObj) && rdpObj.ValueKind == JsonValueKind.Object)
            {
                if (string.IsNullOrEmpty(domain)) domain = GetStr(rdpObj, "domain", "");
                if (rdpObj.TryGetProperty("enable_tls", out var rtEl)) enableTls = rtEl.ValueKind != JsonValueKind.False;
                if (rdpObj.TryGetProperty("enable_nla", out var rnEl)) enableNla = rnEl.ValueKind != JsonValueKind.False;
            }
            var safeLevel = GetStr(host, "safe_mode", env == "production" ? "guarded" : "alert").ToLowerInvariant();
            var preHook = ExtractHookCommand(host, "pre_connect_hook");
            var postHook = ExtractHookCommand(host, "post_disconnect_hook");

            // If already open, focus existing tab
            var existing = _openTabs.FirstOrDefault(t => string.Equals(t.HostId, hid, StringComparison.Ordinal) && (t.Kind == WorkspaceTabKind.Terminal || t.Kind == WorkspaceTabKind.Rdp));
            if (existing is not null)
            {
                SelectTab(existing.Id);
                return;
            }

            var tabKind = proto == "rdp" ? WorkspaceTabKind.Rdp : WorkspaceTabKind.Terminal;
            var tab = new OpenWorkspaceTab
            {
                Id = $"host-{Guid.NewGuid():N}",
                Kind = tabKind,
                Title = label,
                HostId = hid,
                Protocol = proto,
                Environment = env,
                Address = addr,
                Port = port,
                Username = user,
                Domain = domain,
                SafeModeLevel = safeLevel,
                RdpEnableTls = enableTls,
                RdpEnableNla = enableNla,
                PreConnectHook = preHook,
                PostDisconnectHook = postHook,
            };
            _openTabs.Add(tab);
            _ = _hookRunner.RunPreConnectAsync(tab.Id, preHook, postHook);

            var pw = ResolveHostPassword(hid);
            var pem = ResolveHostKeyPem(hid);
            if (tabKind == WorkspaceTabKind.Rdp)
            {
                EnsureRdpCanvas(tab, pw);
            }
            else
            {
                EnsureTerminalCanvas(tab.Id, proto, addr, port, user, pw, pem, tab.Id, isSplitPane: false);
            }
            SelectTab(tab.Id);
        }
        catch (Exception ex)
        {
            ShowToast($"Failed to open connection: {ex.Message}");
        }
    }

    private void OpenSftpTab(string? hostId)
    {
        var host = hostId is not null ? _hosts.FirstOrDefault(h => string.Equals(GetStr(h, "id"), hostId, StringComparison.Ordinal)) : default;
        var hasHost = host.ValueKind == JsonValueKind.Object;
        var label = hasHost ? $"SFTP: {GetStr(host, "label", "Host")}" : "SFTP";
        var env = hasHost ? GetStr(host, "environment", "local") : "local";
        var existing = _openTabs.FirstOrDefault(t => t.Kind == WorkspaceTabKind.Sftp && string.Equals(t.HostId, hostId, StringComparison.Ordinal));
        if (existing is not null)
        {
            SelectTab(existing.Id);
            return;
        }
        var tab = new OpenWorkspaceTab
        {
            Id = $"sftp-{Guid.NewGuid():N}",
            Kind = WorkspaceTabKind.Sftp,
            Title = label,
            HostId = hostId,
            Protocol = "sftp",
            Environment = env,
        };
        _openTabs.Add(tab);
        SelectTab(tab.Id);
    }

    private void OpenWorkspaceTab(JsonElement ws)
    {
        var wsid = GetStr(ws, "id");
        var wsName = GetStr(ws, "name", "Workspace");
        var existing = _openTabs.FirstOrDefault(t => t.Id == $"ws-{wsid}");
        if (existing is not null)
        {
            SelectTab(existing.Id);
            return;
        }

        string? primaryId = null;
        string? secondaryId = null;
        if (ws.TryGetProperty("root", out var rootEl))
        {
            ExtractWorkspaceHostIds(rootEl, ref primaryId, ref secondaryId);
        }
        else if (ws.TryGetProperty("layout", out var layoutEl))
        {
            ExtractWorkspaceHostIds(layoutEl, ref primaryId, ref secondaryId);
        }
        var primaryHost = primaryId is not null ? _hosts.FirstOrDefault(h => GetStr(h, "id") == primaryId) : default;
        var hasPrimary = primaryHost.ValueKind == JsonValueKind.Object;

        var tab = new OpenWorkspaceTab
        {
            Id = $"ws-{wsid}",
            Kind = WorkspaceTabKind.Terminal,
            Title = wsName,
            HostId = hasPrimary ? primaryId : null,
            SplitHostId = secondaryId,
            Protocol = hasPrimary ? GetStr(primaryHost, "protocol", "ssh") : "local_pty",
            Environment = hasPrimary ? GetStr(primaryHost, "environment", "local") : "local",
            Address = hasPrimary ? GetStr(primaryHost, "address", "localhost") : "localhost",
            Port = (ushort)(hasPrimary ? GetInt(primaryHost, "port", 22) : 0),
            Username = hasPrimary ? GetStr(primaryHost, "username", Environment.UserName) : Environment.UserName,
            SafeModeLevel = hasPrimary ? GetStr(primaryHost, "safe_mode", "guarded") : "off",
        };
        _openTabs.Add(tab);

        var pw1 = hasPrimary ? ResolveHostPassword(primaryId!) : null;
        var pem1 = hasPrimary ? ResolveHostKeyPem(primaryId!) : null;
        EnsureTerminalCanvas(tab.Id, tab.Protocol, tab.Address, tab.Port, tab.Username, pw1, pem1, tab.Id, isSplitPane: false);

        if (!string.IsNullOrWhiteSpace(secondaryId))
        {
            StartSplitPaneForTab(tab, secondaryId);
        }
        SelectTab(tab.Id);
    }

    private static string ExtractHookCommand(JsonElement host, string prop)
    {
        if (!host.TryGetProperty(prop, out var el)) return "";
        if (el.ValueKind == JsonValueKind.String) return el.GetString() ?? "";
        if (el.ValueKind == JsonValueKind.Object) return GetStr(el, "command", "");
        return "";
    }

    private static void ExtractWorkspaceHostIds(JsonElement node, ref string? first, ref string? second)
    {
        if (node.ValueKind != JsonValueKind.Object) return;
        // Canonical tb-core PaneNode (#[serde(tag = "node", rename_all = "snake_case")])
        if (node.TryGetProperty("node", out var kindEl) && kindEl.ValueKind == JsonValueKind.String)
        {
            var kind = kindEl.GetString();
            if (kind == "leaf")
            {
                var hid = node.TryGetProperty("host_id", out var hEl) && hEl.ValueKind == JsonValueKind.String ? hEl.GetString() : null;
                if (!string.IsNullOrWhiteSpace(hid))
                {
                    if (first is null) first = hid;
                    else if (second is null) second = hid;
                }
                return;
            }
            if (kind == "split")
            {
                if (node.TryGetProperty("first", out var f)) ExtractWorkspaceHostIds(f, ref first, ref second);
                if (node.TryGetProperty("second", out var s)) ExtractWorkspaceHostIds(s, ref first, ref second);
                return;
            }
        }
        // Legacy fallback
        if (node.TryGetProperty("Leaf", out var leaf) && leaf.ValueKind == JsonValueKind.Object)
        {
            var hid = leaf.TryGetProperty("host_id", out var hEl) ? hEl.GetString() : null;
            if (!string.IsNullOrWhiteSpace(hid))
            {
                if (first is null) first = hid;
                else if (second is null) second = hid;
            }
        }
        else if (node.TryGetProperty("Split", out var split) && split.ValueKind == JsonValueKind.Object)
        {
            if (split.TryGetProperty("first", out var f)) ExtractWorkspaceHostIds(f, ref first, ref second);
            if (split.TryGetProperty("second", out var s)) ExtractWorkspaceHostIds(s, ref first, ref second);
        }
    }

    private void ToggleSplitOnActiveTab()
    {
        var tab = _openTabs.FirstOrDefault(t => t.Id == _activeTabId);
        if (tab is null || tab.Kind != WorkspaceTabKind.Terminal) return;
        var splitKey = tab.Id + ":split";
        if (!string.IsNullOrEmpty(tab.SplitHostId) || _termCanvases.ContainsKey(splitKey))
        {
            if (_termCanvases.Remove(splitKey, out var oldSplit)) oldSplit.Dispose();
            tab.SplitHostId = null;
            RenderActiveWorkspace();
            ShowToast("Closed split pane");
            return;
        }
        tab.SplitHostId = "__local_pty__";
        StartSplitPaneForTab(tab, tab.SplitHostId);
        RenderActiveWorkspace();
        ShowToast("Split terminal pane (Ctrl+D to close)");
    }

    private void StartSplitPaneForTab(OpenWorkspaceTab tab, string splitHostId)
    {
        var splitKey = tab.Id + ":split";
        if (_termCanvases.Remove(splitKey, out var old)) old.Dispose();

        if (splitHostId == "__local_pty__")
        {
            EnsureTerminalCanvas(splitKey, "local_pty", "localhost", 0, Environment.UserName, null, null, tab.Id, isSplitPane: true);
            return;
        }
        var h = _hosts.FirstOrDefault(x => GetStr(x, "id") == splitHostId);
        if (h.ValueKind == JsonValueKind.Object)
        {
            var proto = GetStr(h, "protocol", "ssh");
            var addr = GetStr(h, "address", "localhost");
            var port = (ushort)GetInt(h, "port", 22);
            var user = GetStr(h, "username", Environment.UserName);
            EnsureTerminalCanvas(splitKey, proto, addr, port, user, ResolveHostPassword(splitHostId), ResolveHostKeyPem(splitHostId), tab.Id, isSplitPane: true);
        }
        else
        {
            EnsureTerminalCanvas(splitKey, "local_pty", "localhost", 0, Environment.UserName, null, null, tab.Id, isSplitPane: true);
        }
    }

    private NativeTerminalCanvas EnsureTerminalCanvas(string canvasKey, string proto, string addr, ushort port, string user, string? pw, string? pem, string tabId, bool isSplitPane)
    {
        if (_termCanvases.TryGetValue(canvasKey, out var existing))
        {
            existing.UpdateTheme(CurrentPalette);
            return existing;
        }
        var backend = new LiveTerminalBackend(proto, addr, port, user, pw, pem, 100, 32);
        var canvas = new NativeTerminalCanvas(backend, CurrentPalette);
        canvas.FingerprintReceived += fp =>
        {
            var t = _openTabs.FirstOrDefault(x => x.Id == tabId);
            if (t is not null && t.Fingerprint != fp)
            {
                t.Fingerprint = fp;
                // Update fingerprint label in-place — NEVER tear down / reparent live NativeTerminalCanvas mid-tick!
                if (_tabFingerprintBlocks.TryGetValue(tabId, out var fpBlock))
                {
                    fpBlock.Text = fp[..Math.Min(22, fp.Length)];
                    fpBlock.Visibility = Visibility.Visible;
                }
            }
        };
        canvas.DimensionsChanged += (c, r) =>
        {
            _tabDims[canvasKey] = (c, r);
        };
        canvas.SessionClosed += err =>
        {
            if (string.IsNullOrWhiteSpace(err))
            {
                if (isSplitPane)
                {
                    if (_termCanvases.Remove(canvasKey, out var sp)) sp.Dispose();
                    var t = _openTabs.FirstOrDefault(x => x.Id == tabId);
                    if (t is not null) t.SplitHostId = null;
                    if (_activeTabId == tabId) RenderActiveWorkspace();
                }
                else
                {
                    CloseTab(tabId);
                }
            }
            else
            {
                _tabErrors[canvasKey] = err;
                if (_activeTabId == tabId) RenderActiveWorkspace();
            }
        };
        _termCanvases[canvasKey] = canvas;
        return canvas;
    }

    private NativeRdpCanvas EnsureRdpCanvas(OpenWorkspaceTab tab, string? password)
    {
        if (_rdpCanvases.TryGetValue(tab.Id, out var existing)) return existing;
        var canvas = new NativeRdpCanvas(tab.Address, tab.Port, tab.Domain, tab.Username, password, tab.RdpEnableTls, tab.RdpEnableNla);
        canvas.EditCredentialsRequested += async () =>
        {
            if (!string.IsNullOrEmpty(tab.HostId))
            {
                var h = _hosts.FirstOrDefault(x => GetStr(x, "id") == tab.HostId);
                if (h.ValueKind == JsonValueKind.Object)
                    await ShowHostEditorDialogAsync(h);
            }
        };
        _rdpCanvases[tab.Id] = canvas;
        return canvas;
    }

    private void CloseTab(string tabId)
    {
        var idx = _openTabs.FindIndex(t => t.Id == tabId);
        if (idx < 0) return;
        _openTabs.RemoveAt(idx);
        _hookRunner.TeardownSession(tabId);
        if (_termCanvases.Remove(tabId, out var c1)) c1.Dispose();
        if (_termCanvases.Remove(tabId + ":split", out var c2)) c2.Dispose();
        if (_rdpCanvases.Remove(tabId, out var rdp)) rdp.Dispose();
        _tabErrors.Remove(tabId);
        _tabErrors.Remove(tabId + ":split");
        _tabFingerprintBlocks.Remove(tabId);

        if (_activeTabId == tabId)
        {
            _activeTabId = _openTabs.Count > 0 ? _openTabs[Math.Clamp(idx - 1, 0, _openTabs.Count - 1)].Id : null;
        }
        RebuildTopTabStrip();
        RenderActiveWorkspace();
        RebuildSidebarHostList();
    }

    private void RenderActiveWorkspace()
    {
        if (!_uiReady || ActiveSessionContainer is null || VaultsArea is null) return;
        var p = CurrentPalette;
        if (_activeTabId is null)
        {
            ActiveSessionContainer.Visibility = Visibility.Collapsed;
            ActiveSessionContainer.Children.Clear();
            VaultsArea.Visibility = Visibility.Visible;
            RenderSection();
            return;
        }

        var tab = _openTabs.FirstOrDefault(t => t.Id == _activeTabId);
        if (tab is null)
        {
            _activeTabId = null;
            RenderActiveWorkspace();
            return;
        }

        VaultsArea.Visibility = Visibility.Collapsed;
        ActiveSessionContainer.Visibility = Visibility.Visible;
        ActiveSessionContainer.Children.Clear();

        if (tab.Kind == WorkspaceTabKind.Sftp)
        {
            ActiveSessionContainer.Children.Add(BuildDualPaneSftpView(tab.HostId));
            return;
        }

        if (tab.Kind == WorkspaceTabKind.Rdp)
        {
            ActiveSessionContainer.Children.Add(BuildRdpTabView(tab));
            return;
        }

        // Terminal (Single or 2-Pane Split) with 34px Session Header + Optional MultiExec/Safe-Mode Command Bar + 24px Status Bar
        var root = new Grid { Background = PureNeutralTokens.Brush(p.Canvas) };
        root.RowDefinitions.Add(new RowDefinition { Height = new GridLength(34) });
        root.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        root.RowDefinitions.Add(new RowDefinition { Height = new GridLength(1, GridUnitType.Star) });
        root.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        root.RowDefinitions.Add(new RowDefinition { Height = new GridLength(24) });

        // 34px Env Session Header
        var isProdOrStaging = tab.Environment is "production" or "staging";
        var hdrBg = isProdOrStaging ? PureNeutralTokens.EnvBannerHex(tab.Environment, p) : p.Toolbar;
        var hdrFg = isProdOrStaging ? "#FFFFFF" : p.Text;
        var envAccent = PureNeutralTokens.EnvAccentHex(tab.Environment, p);

        var hdr = new Border
        {
            Background = PureNeutralTokens.Brush(hdrBg),
            BorderBrush = PureNeutralTokens.Brush(p.Border),
            BorderThickness = new Thickness(0, 0, 0, 1),
            Padding = new Thickness(12, 0, 10, 0),
        };
        var hdrGrid = new Grid();
        hdrGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        hdrGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

        var leftInfo = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, VerticalAlignment = VerticalAlignment.Center };
        leftInfo.Children.Add(new Border { Width = 8, Height = 8, CornerRadius = new CornerRadius(4), Background = PureNeutralTokens.Brush(envAccent), VerticalAlignment = VerticalAlignment.Center });
        leftInfo.Children.Add(new Border
        {
            Background = PureNeutralTokens.Brush(isProdOrStaging ? "#33000000" : p.Panel),
            BorderBrush = PureNeutralTokens.Brush(envAccent),
            BorderThickness = new Thickness(1),
            CornerRadius = new CornerRadius(4),
            Padding = new Thickness(5, 1, 5, 1),
            Child = new TextBlock { Text = PureNeutralTokens.EnvBadgeLabel(tab.Environment), Foreground = PureNeutralTokens.Brush(isProdOrStaging ? "#FFFFFF" : envAccent), FontSize = 9.5, FontWeight = Microsoft.UI.Text.FontWeights.Bold },
        });
        var endpointText = tab.Protocol == "local_pty"
            ? $"LOCAL PTY · {Environment.UserName}@localhost"
            : $"{tab.Protocol.ToUpperInvariant()} · {tab.Username}@{tab.Address}:{tab.Port}";
        leftInfo.Children.Add(new TextBlock { Text = endpointText, Foreground = PureNeutralTokens.Brush(hdrFg), FontFamily = new FontFamily("Cascadia Mono, Consolas"), FontSize = 11.5, VerticalAlignment = VerticalAlignment.Center });
        var fpTxt = new TextBlock
        {
            Text = string.IsNullOrWhiteSpace(tab.Fingerprint) ? "" : tab.Fingerprint[..Math.Min(22, tab.Fingerprint.Length)],
            Foreground = PureNeutralTokens.Brush(isProdOrStaging ? "#DDDDDD" : p.Muted),
            FontFamily = new FontFamily("Cascadia Mono, Consolas"),
            FontSize = 10,
            VerticalAlignment = VerticalAlignment.Center,
            Visibility = string.IsNullOrWhiteSpace(tab.Fingerprint) ? Visibility.Collapsed : Visibility.Visible,
        };
        _tabFingerprintBlocks[tab.Id] = fpTxt;
        leftInfo.Children.Add(fpTxt);
        Grid.SetColumn(leftInfo, 0);

        var rightBtns = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 5, VerticalAlignment = VerticalAlignment.Center };
        if (tab.Protocol == "ssh" && !string.IsNullOrEmpty(tab.HostId))
        {
            var sftpBtn = MakeHeaderMiniBtn("SFTP", "\uE8B7", p, null);
            sftpBtn.Click += (_, _) => OpenSftpTab(tab.HostId);
            rightBtns.Children.Add(sftpBtn);
        }
        var splitBtn = MakeHeaderMiniBtn(string.IsNullOrEmpty(tab.SplitHostId) ? "Split" : "Unsplit", "\uE8A1", p, null);
        splitBtn.Click += (_, _) => ToggleSplitOnActiveTab();
        rightBtns.Children.Add(splitBtn);

        var bcastBtn = MakeHeaderMiniBtn("MultiExec", "\uE968", p, _broadcastEnabled ? "#D97706" : null);
        bcastBtn.Click += (_, _) =>
        {
            _broadcastEnabled = !_broadcastEnabled;
            if (_broadcastEnabled) tab.ShowCommandBar = true;
            RenderActiveWorkspace();
        };
        rightBtns.Children.Add(bcastBtn);

        var aiBtn = MakeHeaderMiniBtn("AI", "\uE945", p, p.AiButtonBorder);
        aiBtn.Click += async (_, _) => await ShowAiComposerDialogAsync(tab);
        rightBtns.Children.Add(aiBtn);

        if (tab.Protocol == "ssh")
        {
            var reconBtn = MakeHeaderMiniBtn("Reconnect", "\uE72C", p, null);
            reconBtn.Click += (_, _) =>
            {
                if (_termCanvases.Remove(tab.Id, out var old)) old.Dispose();
                _tabErrors.Remove(tab.Id);
                var pw = string.IsNullOrEmpty(tab.HostId) ? null : ResolveHostPassword(tab.HostId);
                var pem = string.IsNullOrEmpty(tab.HostId) ? null : ResolveHostKeyPem(tab.HostId);
                EnsureTerminalCanvas(tab.Id, tab.Protocol, tab.Address, tab.Port, tab.Username, pw, pem, tab.Id, isSplitPane: false);
                RenderActiveWorkspace();
            };
            rightBtns.Children.Add(reconBtn);
        }
        Grid.SetColumn(rightBtns, 1);

        hdrGrid.Children.Add(leftInfo);
        hdrGrid.Children.Add(rightBtns);
        hdr.Child = hdrGrid;
        Grid.SetRow(hdr, 0);
        root.Children.Add(hdr);

        // Non-blocking error recovery bar if SSH failed
        if (_tabErrors.TryGetValue(tab.Id, out var errMsg) && !string.IsNullOrWhiteSpace(errMsg))
        {
            var errBar = new Border
            {
                Background = PureNeutralTokens.Brush("#7A0909"),
                Padding = new Thickness(12, 6, 12, 6),
            };
            var eg = new Grid();
            eg.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            eg.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            eg.Children.Add(new TextBlock { Text = $"Connection error: {errMsg}", Foreground = PureNeutralTokens.Brush("#FFFFFF"), FontSize = 11.5, TextWrapping = TextWrapping.Wrap, VerticalAlignment = VerticalAlignment.Center });
            var eBtns = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 6 };
            var retryB = new Button { Content = "Reconnect", Padding = new Thickness(8, 3, 8, 3), FontSize = 11, Background = PureNeutralTokens.Brush("#232323"), Foreground = PureNeutralTokens.Brush("#FFFFFF") };
            retryB.Click += (_, _) =>
            {
                if (_termCanvases.Remove(tab.Id, out var old)) old.Dispose();
                _tabErrors.Remove(tab.Id);
                var pw = string.IsNullOrEmpty(tab.HostId) ? null : ResolveHostPassword(tab.HostId);
                var pem = string.IsNullOrEmpty(tab.HostId) ? null : ResolveHostKeyPem(tab.HostId);
                EnsureTerminalCanvas(tab.Id, tab.Protocol, tab.Address, tab.Port, tab.Username, pw, pem, tab.Id, isSplitPane: false);
                RenderActiveWorkspace();
            };
            var closeB = new Button { Content = "Close Tab", Padding = new Thickness(8, 3, 8, 3), FontSize = 11, Background = PureNeutralTokens.Brush("#232323"), Foreground = PureNeutralTokens.Brush("#FFFFFF") };
            closeB.Click += (_, _) => CloseTab(tab.Id);
            eBtns.Children.Add(retryB);
            eBtns.Children.Add(closeB);
            Grid.SetColumn(eBtns, 1);
            eg.Children.Add(eBtns);
            errBar.Child = eg;
            Grid.SetRow(errBar, 1);
            root.Children.Add(errBar);
        }

        // Terminal Pane Area (1-pane or 2-pane Horizontal Split)
        var paneGrid = new Grid { Background = PureNeutralTokens.Brush(p.Canvas) };
        var primaryCanvas = EnsureTerminalCanvas(tab.Id, tab.Protocol, tab.Address, tab.Port, tab.Username,
            string.IsNullOrEmpty(tab.HostId) ? null : ResolveHostPassword(tab.HostId),
            string.IsNullOrEmpty(tab.HostId) ? null : ResolveHostKeyPem(tab.HostId),
            tab.Id, isSplitPane: false);

        // Detach from any previous parent safely before attaching
        DetachElement(primaryCanvas);

        var splitKey = tab.Id + ":split";
        if (!string.IsNullOrEmpty(tab.SplitHostId) && _termCanvases.TryGetValue(splitKey, out var splitCanvas))
        {
            splitCanvas.UpdateTheme(p);
            DetachElement(splitCanvas);
            paneGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            paneGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(2) });
            paneGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            Grid.SetColumn(primaryCanvas, 0);
            var div = new Border { Background = PureNeutralTokens.Brush(p.Border) };
            Grid.SetColumn(div, 1);
            Grid.SetColumn(splitCanvas, 2);
            paneGrid.Children.Add(primaryCanvas);
            paneGrid.Children.Add(div);
            paneGrid.Children.Add(splitCanvas);
        }
        else
        {
            paneGrid.Children.Add(primaryCanvas);
        }
        Grid.SetRow(paneGrid, 2);
        root.Children.Add(paneGrid);

        // Optional Safe-Mode / MultiExec Broadcast Command Bar
        if (_broadcastEnabled || tab.ShowCommandBar)
        {
            var cmdBar = new Border
            {
                Background = PureNeutralTokens.Brush(_broadcastEnabled ? "#2A1F0A" : p.Toolbar),
                BorderBrush = PureNeutralTokens.Brush(_broadcastEnabled ? "#D97706" : p.Border),
                BorderThickness = new Thickness(0, 1, 0, 0),
                Padding = new Thickness(10, 6, 10, 6),
            };
            var cg = new Grid { ColumnSpacing = 8 };
            cg.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            cg.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            cg.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

            var tag = new TextBlock
            {
                Text = _broadcastEnabled ? $"MULTIEXEC ({_termCanvases.Count} PANES)" : "SAFE MODE CMD",
                Foreground = PureNeutralTokens.Brush(_broadcastEnabled ? "#D97706" : p.BrandEmerald),
                FontSize = 10.5,
                FontWeight = Microsoft.UI.Text.FontWeights.Bold,
                VerticalAlignment = VerticalAlignment.Center,
            };
            var box = new TextBox
            {
                PlaceholderText = _broadcastEnabled
                    ? "Broadcast command to ALL open terminal panes (evaluated by Safe Mode)…"
                    : "Run command through Production Safe Mode guard…",
                Background = PureNeutralTokens.Brush(p.Canvas),
                Foreground = PureNeutralTokens.Brush(p.Text),
                BorderBrush = PureNeutralTokens.Brush(p.Border),
                FontFamily = new FontFamily("Cascadia Mono, Consolas"),
                FontSize = 12,
            };
            var runBtn = new Button
            {
                Content = _broadcastEnabled ? "Broadcast" : "Send",
                Background = PureNeutralTokens.Brush(_broadcastEnabled ? "#D97706" : p.BrandEmerald),
                Foreground = PureNeutralTokens.Brush("#0D0D0D"),
                FontWeight = Microsoft.UI.Text.FontWeights.SemiBold,
                Padding = new Thickness(12, 4, 12, 4),
            };
            async Task SubmitCmd()
            {
                var cmd = box.Text?.Trim();
                if (string.IsNullOrEmpty(cmd)) return;
                if (await DispatchCommandWithSafeModeAsync(cmd, tab))
                {
                    box.Text = "";
                }
            }
            box.KeyDown += async (_, ke) => { if (ke.Key == VirtualKey.Enter) { ke.Handled = true; await SubmitCmd(); } };
            runBtn.Click += async (_, _) => await SubmitCmd();

            Grid.SetColumn(tag, 0);
            Grid.SetColumn(box, 1);
            Grid.SetColumn(runBtn, 2);
            cg.Children.Add(tag);
            cg.Children.Add(box);
            cg.Children.Add(runBtn);
            cmdBar.Child = cg;
            Grid.SetRow(cmdBar, 3);
            root.Children.Add(cmdBar);
        }

        // 24px Bottom Terminal Status Bar (Connected, cols×rows, Safe Mode, Snippets Dropdown, Cmd Bar toggle)
        var statusBar = new Border
        {
            Background = PureNeutralTokens.Brush(p.Rail),
            BorderBrush = PureNeutralTokens.Brush(p.Border),
            BorderThickness = new Thickness(0, 1, 0, 0),
            Padding = new Thickness(10, 0, 10, 0),
        };
        var sg = new Grid();
        sg.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        sg.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

        var dims = _tabDims.TryGetValue(tab.Id, out var d) ? $"{d.cols}×{d.rows}" : "100×32";
        var leftStatus = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 12, VerticalAlignment = VerticalAlignment.Center };
        leftStatus.Children.Add(new TextBlock { Text = _tabErrors.ContainsKey(tab.Id) ? "● Disconnected" : "● Connected", Foreground = PureNeutralTokens.Brush(_tabErrors.ContainsKey(tab.Id) ? "#E5484D" : p.BrandEmerald), FontSize = 10.5 });
        leftStatus.Children.Add(new TextBlock { Text = dims, Foreground = PureNeutralTokens.Brush(p.Muted), FontFamily = new FontFamily("Cascadia Mono, Consolas"), FontSize = 10.5 });
        leftStatus.Children.Add(new TextBlock { Text = $"Safe Mode: {tab.SafeModeLevel.ToUpperInvariant()}", Foreground = PureNeutralTokens.Brush(p.Muted), FontSize = 10.5 });
        Grid.SetColumn(leftStatus, 0);

        var rightStatus = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, VerticalAlignment = VerticalAlignment.Center };
        // Snippets Quick-Run Flyout
        var snipBtn = new Button
        {
            Content = "Snippets ▾",
            Background = new SolidColorBrush(Microsoft.UI.Colors.Transparent),
            BorderThickness = new Thickness(0),
            Foreground = PureNeutralTokens.Brush(p.Muted),
            FontSize = 10.5,
            Padding = new Thickness(4, 0, 4, 0),
            Height = 20,
        };
        var snipMenu = new MenuFlyout();
        if (_snippets.Count == 0)
        {
            snipMenu.Items.Add(new MenuFlyoutItem { Text = "No saved snippets yet", IsEnabled = false });
        }
        else
        {
            foreach (var sn in _snippets)
            {
                var snName = GetStr(sn, "name", "Snippet");
                var snBody = GetStr(sn, "body", "");
                var mi = new MenuFlyoutItem { Text = snName };
                mi.Click += async (_, _) => await DispatchCommandWithSafeModeAsync(snBody, tab);
                snipMenu.Items.Add(mi);
            }
        }
        snipBtn.Flyout = snipMenu;
        rightStatus.Children.Add(snipBtn);

        var cmdToggle = new Button
        {
            Content = tab.ShowCommandBar ? "Hide Cmd Bar" : "Cmd Bar",
            Background = new SolidColorBrush(Microsoft.UI.Colors.Transparent),
            BorderThickness = new Thickness(0),
            Foreground = PureNeutralTokens.Brush(tab.ShowCommandBar ? p.BrandEmerald : p.Muted),
            FontSize = 10.5,
            Padding = new Thickness(4, 0, 4, 0),
            Height = 20,
        };
        cmdToggle.Click += (_, _) => { tab.ShowCommandBar = !tab.ShowCommandBar; RenderActiveWorkspace(); };
        rightStatus.Children.Add(cmdToggle);
        Grid.SetColumn(rightStatus, 1);

        sg.Children.Add(leftStatus);
        sg.Children.Add(rightStatus);
        statusBar.Child = sg;
        Grid.SetRow(statusBar, 4);
        root.Children.Add(statusBar);

        ActiveSessionContainer.Children.Add(root);
        primaryCanvas.FocusTerminal();
    }

    private UIElement BuildRdpTabView(OpenWorkspaceTab tab)
    {
        var p = CurrentPalette;
        var grid = new Grid { Background = PureNeutralTokens.Brush("#161616") };
        grid.RowDefinitions.Add(new RowDefinition { Height = new GridLength(28) });
        grid.RowDefinitions.Add(new RowDefinition { Height = new GridLength(1, GridUnitType.Star) });

        var bannerText = new TextBlock
        {
            Text = $"{PureNeutralTokens.EnvBadgeLabel(tab.Environment)} · RDP · {tab.Username}@{tab.Address}:{tab.Port}",
            Foreground = PureNeutralTokens.Brush("#FFFFFF"),
            FontFamily = new FontFamily("Cascadia Mono, Consolas"),
            FontSize = 11,
            VerticalAlignment = VerticalAlignment.Center,
            TextTrimming = TextTrimming.CharacterEllipsis,
        };

        var rdpCanvas = EnsureRdpCanvas(tab, string.IsNullOrEmpty(tab.HostId) ? null : ResolveHostPassword(tab.HostId));
        DetachElement(rdpCanvas);
        rdpCanvas.BannerUpdated += txt => DispatcherQueue.TryEnqueue(() => bannerText.Text = $"{PureNeutralTokens.EnvBadgeLabel(tab.Environment)} · {txt}");

        var hdr = new Border
        {
            Background = PureNeutralTokens.Brush(PureNeutralTokens.EnvBannerHex(tab.Environment, p)),
            Padding = new Thickness(10, 0, 8, 0),
        };
        var hg = new Grid();
        hg.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        hg.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        hg.Children.Add(bannerText);

        var btns = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 6, VerticalAlignment = VerticalAlignment.Center };
        if (!string.IsNullOrEmpty(tab.HostId))
        {
            var editBtn = new Button { Content = "Settings", Padding = new Thickness(8, 2, 8, 2), FontSize = 10.5, Background = PureNeutralTokens.Brush("#232323"), Foreground = PureNeutralTokens.Brush("#E5E5E5") };
            editBtn.Click += async (_, _) =>
            {
                var h = _hosts.FirstOrDefault(x => GetStr(x, "id") == tab.HostId);
                if (h.ValueKind == JsonValueKind.Object) await ShowHostEditorDialogAsync(h);
            };
            btns.Children.Add(editBtn);
        }
        var reconBtn = new Button { Content = "Reconnect", Padding = new Thickness(8, 2, 8, 2), FontSize = 10.5, Background = PureNeutralTokens.Brush("#232323"), Foreground = PureNeutralTokens.Brush("#E5E5E5") };
        reconBtn.Click += (_, _) => rdpCanvas.Connect();
        btns.Children.Add(reconBtn);
        Grid.SetColumn(btns, 1);
        hg.Children.Add(btns);
        hdr.Child = hg;

        Grid.SetRow(hdr, 0);
        Grid.SetRow(rdpCanvas, 1);
        grid.Children.Add(hdr);
        grid.Children.Add(rdpCanvas);
        return grid;
    }

    private async Task<bool> DispatchCommandWithSafeModeAsync(string command, OpenWorkspaceTab tab)
    {
        var envCode = PureNeutralTokens.EnvFfiCode(tab.Environment);
        var lvlCode = PureNeutralTokens.SafeModeFfiCode(tab.SafeModeLevel);
        var verdictRaw = NativeBridge.ConsumeString(NativeBridge.SafeModeEvaluateJson(command, envCode, lvlCode, 1));
        if (!string.IsNullOrWhiteSpace(verdictRaw))
        {
            try
            {
                using var doc = JsonDocument.Parse(verdictRaw);
                if (doc.RootElement.TryGetProperty("Challenge", out var ch) && ch.ValueKind == JsonValueKind.Object)
                {
                    var ruleName = ch.TryGetProperty("rule_name", out var rn) ? rn.GetString() ?? "Destructive Command" : "Destructive Command";
                    var reqBio = ch.TryGetProperty("requires_biometric", out var rb) && rb.ValueKind == JsonValueKind.True;
                    var approved = await ShowSafeModeConfirmationAsync(new SafeModeChallengeInfo(ruleName, command, reqBio), tab.Environment);
                    if (!approved) return false;
                }
            }
            catch { }
        }

        var payload = command.EndsWith('\n') ? command : command + "\r";
        if (_broadcastEnabled)
        {
            foreach (var c in _termCanvases.Values)
            {
                c.Backend.WriteText(payload);
            }
            ShowToast($"Broadcast to {_termCanvases.Count} pane(s)");
        }
        else if (_termCanvases.TryGetValue(tab.Id, out var activeCanvas))
        {
            activeCanvas.Backend.WriteText(payload);
        }
        return true;
    }

    private static Button MakeHeaderMiniBtn(string label, string glyph, ThemePalette p, string? accentHex)
    {
        var sp = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 4, VerticalAlignment = VerticalAlignment.Center };
        sp.Children.Add(new FontIcon { Glyph = glyph, FontSize = 10.5 });
        sp.Children.Add(new TextBlock { Text = label, FontSize = 10.5, VerticalAlignment = VerticalAlignment.Center });
        return new Button
        {
            Content = sp,
            Background = PureNeutralTokens.Brush(accentHex is not null ? accentHex : p.Panel),
            BorderBrush = PureNeutralTokens.Brush(accentHex is not null ? accentHex : p.Border),
            BorderThickness = new Thickness(1),
            Foreground = PureNeutralTokens.Brush(accentHex is not null ? "#FFFFFF" : p.Text),
            Padding = new Thickness(7, 2, 7, 2),
            Height = 24,
            CornerRadius = new CornerRadius(5),
        };
    }

    private static void DetachElement(FrameworkElement element)
    {
        if (element.Parent is Panel parentPanel)
        {
            parentPanel.Children.Remove(element);
            return;
        }
        if (VisualTreeHelper.GetParent(element) is Panel visualParent)
        {
            visualParent.Children.Remove(element);
        }
    }

    private void TeardownAllRuntimeResources()
    {
        _tunnelPollTimer.Stop();
        foreach (var rt in _activeTunnels.Values.ToList())
        {
            if (rt.Handle != nint.Zero) NativeBridge.TunnelFree(rt.Handle);
        }
        _activeTunnels.Clear();
        foreach (var c in _termCanvases.Values.ToList()) c.Dispose();
        _termCanvases.Clear();
        foreach (var r in _rdpCanvases.Values.ToList()) r.Dispose();
        _rdpCanvases.Clear();
        _hookRunner.TeardownAll();
    }
}
