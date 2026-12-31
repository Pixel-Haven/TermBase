using System.Net.Http;
using System.Reflection;
using System.Text.Json;
using System.Text.Json.Nodes;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using TermBase.WinUI.Interop;
using TermBase.WinUI.Models;
using TermBase.WinUI.Services;
using TermBase.WinUI.Theme;
using Windows.ApplicationModel.DataTransfer;
using Windows.ApplicationModel.DataTransfer.DragDrop;
using Windows.Security.Credentials;

namespace TermBase.WinUI;

public sealed partial class MainWindow : Window
{
    private const string AppVersion = "0.1.0";
    private const int DefaultBuildNumber = 16;
    private static readonly int AppBuildNumber = ResolveAppBuildNumber();
    private const string VaultResourceName = "app.termbase.cloud";

    private static int ResolveAppBuildNumber()
    {
        var raw = typeof(MainWindow).Assembly
            .GetCustomAttributes<AssemblyMetadataAttribute>()
            .FirstOrDefault(a => a.Key == "TermBaseBuildNumber")?.Value;
        return int.TryParse(raw, out var parsed) && parsed > 0 ? parsed : DefaultBuildNumber;
    }

    private readonly HookRunner _hookRunner = new();
    private readonly DispatcherTimer _tunnelPollTimer;
    private readonly DispatcherTimer _cloudSyncTimer;
    private readonly DispatcherTimer _toastTimer;
    private readonly Dictionary<string, ActiveTunnelRuntime> _activeTunnels = new();

    private bool _isDarkTheme = true;
    private bool _autoCheckUpdates = true;
    private string _serverOrigin = "https://api.termbase.app";
    private string _currentSection = "Hosts";
    private string? _activeGroupId = null;
    private string _activeVaultScope = "personal";
    private string? _selectedHostId = null;
    private int _lastHostGridCols = 3;
    private bool _cardGridMode = true;
    private string? _accessToken = null;
    private string? _refreshToken = null;
    private string _cachedAccountEmail = "";
    private string _cachedAccountDisplayName = "";
    private string? _selectedOrgId = null;
    private bool _closingConfirmed = false;
    private bool _isInstallingUpdate = false;
    private bool _syncInFlight = false;
    private string _syncState = "idle"; // idle | syncing | synced | expired | error
    private string _syncErrorMessage = "";
    private string _lastSyncSummary = "";
    private Action? _activeOverlayDismiss = null;

    // Signed Ed25519 OTA Updater state (1:1 parity with macOS TermBaseUpdater)
    private OtaUpdatePhase _otaPhase = OtaUpdatePhase.Idle;
    private OtaCheckResult? _otaCheckResult = null;
    private string? _otaStagedPath = null;
    private double _otaDownloadProgress = 0.0;
    private long _otaBytesReceived = 0;
    private long _otaTotalBytes = 0;
    private string _otaVerifyStage = "";
    private string _otaErrorMessage = "";
    private bool _otaCheckInFlight = false;
    private bool _otaModalVisible = false;
    private Border? _otaModalStatusHost = null;
    private StackPanel? _otaModalFooterHost = null;
    private ProgressBar? _otaDownloadBar = null;
    private TextBlock? _otaDownloadPctText = null;
    private TextBlock? _otaDownloadBytesText = null;

    private readonly List<JsonElement> _groups = new();
    private readonly List<JsonElement> _hosts = new();
    private readonly List<JsonElement> _keychainItems = new();
    private readonly List<JsonElement> _tunnels = new();
    private readonly List<JsonElement> _snippets = new();
    private readonly List<JsonElement> _workspaces = new();
    private readonly List<CloudOrgRecord> _orgs = new();
    private readonly List<CloudTeamRecord> _teams = new();
    private readonly List<CloudScopeRecord> _syncScopes = new();
    private readonly List<CloudInvitationRecord> _invitations = new();
    private readonly List<LinkedServerRecord> _linkedServers = new();
    private readonly Dictionary<string, long> _dirtySyncKeys = new(StringComparer.Ordinal);
    private readonly Dictionary<string, (long Gen, string Scope)> _pendingDeleteKeys = new(StringComparer.Ordinal);
    private long _localEditGen = 0;

    private string PrimaryServerDisplayName
    {
        get
        {
            if (string.Equals(_serverOrigin.TrimEnd('/'), "https://api.termbase.app", StringComparison.OrdinalIgnoreCase))
                return "TermBase Cloud";
            return Uri.TryCreate(_serverOrigin, UriKind.Absolute, out var u) ? u.Host : _serverOrigin;
        }
    }

    private bool _uiReady;
    private ThemePalette CurrentPalette => ThemePalette.ForMode(_isDarkTheme);

    public MainWindow()
    {
        LoadThemePreference();
        LoadPersistedCloudSession();
        LoadSyncDirtyState();
        InitializeComponent();
        _uiReady = true;
        try
        {
            ExtendsContentIntoTitleBar = true;
            SetTitleBar(TopDragRegion);
        }
        catch { }

        try
        {
            AppWindow.Resize(new Windows.Graphics.SizeInt32(1280, 820));
            var icoPath = Path.Combine(AppContext.BaseDirectory, "TermBase.ico");
            if (File.Exists(icoPath)) AppWindow.SetIcon(icoPath);
            AppWindow.Closing += OnAppWindowClosing;
        }
        catch { }

        _tunnelPollTimer = new DispatcherTimer { Interval = TimeSpan.FromSeconds(1) };
        _tunnelPollTimer.Tick += OnTunnelPollTick;
        _tunnelPollTimer.Start();

        _cloudSyncTimer = new DispatcherTimer { Interval = TimeSpan.FromSeconds(45) };
        _cloudSyncTimer.Tick += (_, _) =>
        {
            if (!string.IsNullOrWhiteSpace(_accessToken) && !_syncInFlight && _syncState != "expired")
            {
                _ = RefreshCloudWorkspaceAsync(interactive: false);
            }
        };
        _cloudSyncTimer.Start();

        _toastTimer = new DispatcherTimer { Interval = TimeSpan.FromSeconds(3) };
        _toastTimer.Tick += (_, _) => { ToastBanner.Visibility = Visibility.Collapsed; _toastTimer.Stop(); };

        Closed += (_, _) => TeardownAllRuntimeResources();
        MainWorkspaceGrid.SizeChanged += (_, _) =>
        {
            if (!_uiReady || _activeTabId is not null || _currentSection != "Hosts" || !_cardGridMode) return;
            var avail = MainWorkspaceGrid.ActualWidth > 0 ? MainWorkspaceGrid.ActualWidth : 1032;
            var cols = Math.Clamp((int)Math.Floor((avail + 10) / 315.0), 1, 4);
            if (cols != _lastHostGridCols)
            {
                _lastHostGridCols = cols;
                RenderSection();
            }
        };

        try { _ = NativeBridge.AbiVersion(); } catch { }

        ApplyThemeToChrome();
        RefreshAccountCardChrome();
        RefreshOtaCompactIndicator();
        RebuildVaultSelector();
        MigrateAllLegacyWindowsVaultSecrets();
        PromoteDirectHostSecretsIntoKeychain();
        LoadVaultHosts();
        RebuildTopTabStrip();
        RebuildSidebarNavigation();
        RebuildSidebarHostList();
        RenderActiveWorkspace();

        if (_autoCheckUpdates)
        {
            _ = CheckForUpdatesAsync(interactive: false);
        }
        if (!string.IsNullOrWhiteSpace(_accessToken))
        {
            _ = RefreshCloudWorkspaceAsync();
        }
    }

    // ─── Keyboard Accelerators (1:1 macOS shortcuts) ───────────────────────────
    private void OnAccelToggleSidebar(KeyboardAccelerator s, KeyboardAcceleratorInvokedEventArgs e) { e.Handled = true; ToggleSidebar(); }
    private void OnAccelNewLocalShell(KeyboardAccelerator s, KeyboardAcceleratorInvokedEventArgs e) { e.Handled = true; OpenLocalShellTab(); }
    private async void OnAccelNewHost(KeyboardAccelerator s, KeyboardAcceleratorInvokedEventArgs e) { e.Handled = true; await ShowHostEditorDialogAsync(null); }
    private async void OnAccelImport(KeyboardAccelerator s, KeyboardAcceleratorInvokedEventArgs e) { e.Handled = true; await ShowImportWizardDialogAsync(); }
    private async void OnAccelPalette(KeyboardAccelerator s, KeyboardAcceleratorInvokedEventArgs e) { e.Handled = true; await ShowCommandPaletteAsync(); }
    private async void OnAccelAiComposer(KeyboardAccelerator s, KeyboardAcceleratorInvokedEventArgs e) { e.Handled = true; await ShowAiComposerDialogAsync(_openTabs.FirstOrDefault(t => t.Id == _activeTabId)); }
    private async void OnAccelSyncNow(KeyboardAccelerator s, KeyboardAcceleratorInvokedEventArgs e) { e.Handled = true; await TriggerManualSyncAsync(); }
    private void OnAccelSplitTab(KeyboardAccelerator s, KeyboardAcceleratorInvokedEventArgs e) { e.Handled = true; ToggleSplitOnActiveTab(); }
    private void OnAccelVaultsTab(KeyboardAccelerator s, KeyboardAcceleratorInvokedEventArgs e) { e.Handled = true; SelectTab(null); }
    private void OnAccelCloseTab(KeyboardAccelerator s, KeyboardAcceleratorInvokedEventArgs e)
    {
        e.Handled = true;
        if (ModalOverlayBackdrop.Visibility == Visibility.Visible)
        {
            CloseFloatingOverlay();
            return;
        }
        if (_activeTabId is not null) CloseTab(_activeTabId);
    }

    private void OnAccelEscape(KeyboardAccelerator s, KeyboardAcceleratorInvokedEventArgs e)
    {
        if (ModalOverlayBackdrop.Visibility == Visibility.Visible)
        {
            e.Handled = true;
            CloseFloatingOverlay();
        }
    }

    private void OnModalBackdropPressed(object sender, PointerRoutedEventArgs e)
    {
        CloseFloatingOverlay();
    }

    private void OnModalHostPointerPressed(object sender, PointerRoutedEventArgs e)
    {
        e.Handled = true;
    }

    private void ShowFloatingOverlay(UIElement card, Action? onDismiss = null, VerticalAlignment vAlign = VerticalAlignment.Center, Thickness? margin = null)
    {
        CloseFloatingOverlay();
        _activeOverlayDismiss = onDismiss;
        ModalOverlayHost.VerticalAlignment = vAlign;
        ModalOverlayHost.Margin = margin ?? new Thickness(0);
        ModalOverlayHost.Child = card;
        ModalOverlayBackdrop.Visibility = Visibility.Visible;
    }

    private void CloseFloatingOverlay()
    {
        var dismiss = _activeOverlayDismiss;
        _activeOverlayDismiss = null;
        if (ModalOverlayBackdrop is not null)
        {
            ModalOverlayBackdrop.Visibility = Visibility.Collapsed;
            ModalOverlayHost.Child = null;
        }
        dismiss?.Invoke();
    }

    private async void OnAppWindowClosing(AppWindow sender, AppWindowClosingEventArgs args)
    {
        if (_closingConfirmed || _isInstallingUpdate) return;
        var hasRemote = _openTabs.Any(t => t.Protocol != "local_pty") || _activeTunnels.Count > 0;
        if (!hasRemote)
        {
            TeardownAllRuntimeResources();
            return;
        }
        args.Cancel = true;
        var closeBody = new TextBlock
        {
            Text = $"You have {_openTabs.Count} active tab(s) and {_activeTunnels.Count} running tunnel(s). Closing will disconnect sessions and run post-disconnect teardown hooks.",
            Foreground = PureNeutralTokens.Brush(CurrentPalette.Muted),
            FontSize = 12.5,
            TextWrapping = TextWrapping.Wrap,
        };
        if (await ShowOverlayModalAsync(
            title: "Close Active Remote Sessions?",
            content: closeBody,
            primaryText: "Disconnect & Close",
            closeText: "Cancel",
            width: 460,
            primaryDestructive: true) == ContentDialogResult.Primary)
        {
            _closingConfirmed = true;
            TeardownAllRuntimeResources();
            Close();
        }
    }

    // ─── Pure-Neutral Dark / Light Theme Switching ─────────────────────────────
    private static string AppDataDir()
    {
        var dir = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "TermBase");
        Directory.CreateDirectory(dir);
        return dir;
    }

    private void LoadThemePreference()
    {
        try
        {
            var path = Path.Combine(AppDataDir(), "theme.txt");
            if (File.Exists(path))
                _isDarkTheme = !File.ReadAllText(path).Trim().Equals("light", StringComparison.OrdinalIgnoreCase);
        }
        catch { }
    }

    private void ToggleTheme()
    {
        _isDarkTheme = !_isDarkTheme;
        try { File.WriteAllText(Path.Combine(AppDataDir(), "theme.txt"), _isDarkTheme ? "dark" : "light"); } catch { }
        ApplyThemeToChrome();
        foreach (var c in _termCanvases.Values) c.UpdateTheme(CurrentPalette);
        RebuildTopTabStrip();
        RebuildSidebarNavigation();
        RebuildSidebarHostList();
        RenderActiveWorkspace();
        ShowToast(_isDarkTheme ? "Switched to Pure-Neutral Dark Mode" : "Switched to Pure-Neutral Light Mode");
    }

    private void OnToggleThemeClick(object sender, RoutedEventArgs e) => ToggleTheme();

    private void ApplyThemeToChrome()
    {
        var p = CurrentPalette;
        RootGrid.RequestedTheme = _isDarkTheme ? ElementTheme.Dark : ElementTheme.Light;
        RootGrid.Background = PureNeutralTokens.Brush(p.Canvas);
        TopTabBarBorder.Background = PureNeutralTokens.Brush(p.Rail);
        TopTabBarBorder.BorderBrush = PureNeutralTokens.Brush(p.Border);
        TabBarDivider.Background = PureNeutralTokens.Brush(p.Border);
        SidebarPane.Background = PureNeutralTokens.Brush(p.Panel);
        SidebarPane.BorderBrush = PureNeutralTokens.Brush(p.Border);
        BrandTitleText.Foreground = PureNeutralTokens.Brush(p.Text);
        SidebarTopDivider.Background = PureNeutralTokens.Brush(p.Border);
        SidebarMidDivider.Background = PureNeutralTokens.Brush(p.Border);
        SidebarBottomDivider.Background = PureNeutralTokens.Brush(p.Border);
        SidebarAccountCard.Background = PureNeutralTokens.Brush(p.Canvas);
        SidebarAccountCard.BorderBrush = PureNeutralTokens.Brush(p.Border);
        SidebarAccountTitle.Foreground = PureNeutralTokens.Brush(p.Text);
        SignedOutTitleText.Foreground = PureNeutralTokens.Brush(p.Text);
        SignedOutSubText.Foreground = PureNeutralTokens.Brush(p.Muted);
        SyncBadgeText.Foreground = PureNeutralTokens.Brush(p.Muted);
        VaultSwitcherBtn.Background = PureNeutralTokens.Brush(p.Canvas);
        VaultSwitcherBtn.BorderBrush = PureNeutralTokens.Brush(p.Border);
        VaultSwitcherTitle.Foreground = PureNeutralTokens.Brush(p.Text);
        VaultSwitcherSubtitle.Foreground = PureNeutralTokens.Brush(p.Muted);
        MainWorkspaceGrid.Background = PureNeutralTokens.Brush(p.Canvas);
        SectionToolbarBorder.Background = PureNeutralTokens.Brush(p.Toolbar);
        SectionToolbarBorder.BorderBrush = PureNeutralTokens.Brush(p.Border);
        SearchBoxWrap.Background = PureNeutralTokens.Brush(p.Canvas);
        SearchBoxWrap.BorderBrush = PureNeutralTokens.Brush(p.Border);
        SearchBox.Foreground = PureNeutralTokens.Brush(p.Text);
        SidebarAddHostBtn.Background = PureNeutralTokens.Brush(p.Toolbar);
        SidebarAddHostBtn.BorderBrush = PureNeutralTokens.Brush(p.Border);
        SidebarAddHostBtn.Foreground = PureNeutralTokens.Brush(p.Text);
        SyncViewModeSegmentChrome();
        ThemeToggleIcon.Glyph = _isDarkTheme ? "\uE706" : "\uE708"; // Sun / Moon
        AiToolbarBtn.Background = PureNeutralTokens.Brush(p.AiButtonBg);
        AiToolbarBtn.BorderBrush = PureNeutralTokens.Brush(p.AiButtonBorder);
        AiToolbarBtn.Foreground = PureNeutralTokens.Brush(p.AiButtonFg);
        McpToolbarBtn.Background = PureNeutralTokens.Brush(p.Toolbar);
        McpToolbarBtn.BorderBrush = PureNeutralTokens.Brush(p.Border);
        McpToolbarBtn.Foreground = PureNeutralTokens.Brush(p.Text);
        PaletteToolbarBtn.Background = PureNeutralTokens.Brush(p.Toolbar);
        PaletteToolbarBtn.BorderBrush = PureNeutralTokens.Brush(p.Border);
        PaletteToolbarBtn.Foreground = PureNeutralTokens.Brush(p.Text);
        ThemeToggleBtn.Background = PureNeutralTokens.Brush(p.Toolbar);
        ThemeToggleBtn.BorderBrush = PureNeutralTokens.Brush(p.Border);
        ThemeToggleBtn.Foreground = PureNeutralTokens.Brush(p.Text);
        NewLocalShellTabBtn.BorderBrush = PureNeutralTokens.Brush(p.Border);
        NewLocalShellTabBtn.Foreground = PureNeutralTokens.Brush(p.Text);
        SidebarToggleBtn.Background = PureNeutralTokens.Brush(p.ActiveTab);
        SidebarToggleBtn.BorderBrush = PureNeutralTokens.Brush(p.Border);
        SidebarToggleBtn.Foreground = PureNeutralTokens.Brush(p.Text);
    }

    private void ShowToast(string message)
    {
        ToastText.Text = message;
        ToastBanner.Visibility = Visibility.Visible;
        _toastTimer.Stop();
        _toastTimer.Start();
    }

    // ─── Sidebar Navigation + Quick Saved Hosts List ───────────────────────────
    private void RebuildSidebarNavigation()
    {
        var p = CurrentPalette;
        SidebarNavPanel.Children.Clear();
        var scopedHostsCount = _hosts.Count(MatchesActiveVault);
        var scopedKeychainCount = _keychainItems.Count(MatchesActiveVault);
        var items = new (string name, string glyph, string? badge, bool emeraldDot)[]
        {
            ("Hosts", "\uE977", scopedHostsCount > 0 ? scopedHostsCount.ToString() : null, false),
            ("SFTP", "\uE8B7", null, false),
            ("Port Forwarding", "\uE968", _activeTunnels.Count > 0 ? _activeTunnels.Count.ToString() : null, _activeTunnels.Count > 0),
            ("Keychain", "\uE8D7", scopedKeychainCount > 0 ? scopedKeychainCount.ToString() : null, false),
            ("Snippets", "\uE943", null, false),
            ("Workspaces", "\uF0E2", null, false),
            ("Known Hosts", "\uEA18", null, false),
            ("Org & Team Vaults", "\uE716", _invitations.Count > 0 ? _invitations.Count.ToString() : null, _invitations.Count > 0),
        };

        foreach (var it in items)
        {
            var isActive = _activeTabId is null && _currentSection == it.name;
            var btn = new Button
            {
                HorizontalAlignment = HorizontalAlignment.Stretch,
                HorizontalContentAlignment = HorizontalAlignment.Stretch,
                Background = PureNeutralTokens.Brush(isActive ? p.ActiveTab : "00000000"),
                BorderThickness = new Thickness(0),
                Padding = new Thickness(8, 5, 8, 5),
                CornerRadius = new CornerRadius(6),
            };
            var g = new Grid { ColumnSpacing = 8 };
            g.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            g.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            g.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

            g.Children.Add(new FontIcon { Glyph = it.glyph, FontSize = 12, Foreground = PureNeutralTokens.Brush(isActive ? p.BrandEmerald : p.Muted) });
            var lbl = new TextBlock { Text = it.name, Foreground = PureNeutralTokens.Brush(isActive ? p.Text : p.Muted), FontSize = 12, FontWeight = isActive ? Microsoft.UI.Text.FontWeights.SemiBold : Microsoft.UI.Text.FontWeights.Normal, VerticalAlignment = VerticalAlignment.Center };
            Grid.SetColumn(lbl, 1);
            g.Children.Add(lbl);

            if (!string.IsNullOrEmpty(it.badge))
            {
                FrameworkElement badgeEl = it.emeraldDot
                    ? new Border
                    {
                        Background = PureNeutralTokens.Brush(p.BrandEmerald),
                        CornerRadius = new CornerRadius(8),
                        Padding = new Thickness(5, 1, 5, 1),
                        VerticalAlignment = VerticalAlignment.Center,
                        Child = new TextBlock { Text = it.badge, Foreground = PureNeutralTokens.Brush("#0D0D0D"), FontSize = 9.5, FontWeight = Microsoft.UI.Text.FontWeights.Bold },
                    }
                    : new TextBlock
                    {
                        Text = it.badge,
                        Foreground = PureNeutralTokens.Brush(p.Subtle),
                        FontFamily = new FontFamily("Cascadia Mono, Consolas"),
                        FontSize = 10,
                        VerticalAlignment = VerticalAlignment.Center,
                    };
                Grid.SetColumn(badgeEl, 2);
                g.Children.Add(badgeEl);
            }

            btn.Content = g;
            var secName = it.name;
            btn.Click += (_, _) =>
            {
                _currentSection = secName;
                _activeTabId = null;
                RebuildTopTabStrip();
                RebuildSidebarNavigation();
                RenderActiveWorkspace();
            };
            SidebarNavPanel.Children.Add(btn);
        }
    }

    private void RebuildSidebarHostList()
    {
        var p = CurrentPalette;
        SidebarHostsPanel.Children.Clear();
        var list = _hosts.Where(MatchesActiveVault).Take(12).ToList();
        if (list.Count == 0)
        {
            SidebarHostsPanel.Children.Add(new TextBlock { Text = "No hosts yet", Foreground = PureNeutralTokens.Brush(p.Subtle), FontSize = 11, Margin = new Thickness(6, 2, 0, 2) });
            return;
        }
        foreach (var h in list)
        {
            var captured = h;
            var hid = GetStr(h, "id");
            var lbl = GetStr(h, "label", "Host");
            var proto = GetStr(h, "protocol", "ssh");
            var env = GetStr(h, "environment", "default");
            var isConnected = _openTabs.Any(t => t.HostId == hid);

            var isSelected = _selectedHostId == hid;
            var protoCode = proto switch
            {
                "rdp" => "RD",
                "mosh" => "MS",
                "telnet" => "TL",
                "serial" => "SR",
                "local_pty" => "PT",
                "aws_ssm" => "SM",
                "kubectl_exec" => "K8",
                _ => "SH",
            };

            FrameworkElement rowContainer;
            if (isSelected)
            {
                var selStack = new StackPanel { Spacing = 6 };
                var topLine = new Grid { ColumnSpacing = 7 };
                topLine.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
                topLine.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
                topLine.Children.Add(new Border
                {
                    Width = 6,
                    Height = 6,
                    CornerRadius = new CornerRadius(3),
                    Background = PureNeutralTokens.Brush(isConnected ? p.BrandEmerald : PureNeutralTokens.EnvAccentHex(env, p)),
                    VerticalAlignment = VerticalAlignment.Center,
                });
                var nameTxt = new TextBlock
                {
                    Text = lbl,
                    Foreground = PureNeutralTokens.Brush(p.Text),
                    FontSize = 12,
                    FontWeight = Microsoft.UI.Text.FontWeights.SemiBold,
                    TextWrapping = TextWrapping.Wrap,
                    VerticalAlignment = VerticalAlignment.Center,
                };
                Grid.SetColumn(nameTxt, 1);
                topLine.Children.Add(nameTxt);
                selStack.Children.Add(topLine);

                var rowBtns = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 4, HorizontalAlignment = HorizontalAlignment.Right, VerticalAlignment = VerticalAlignment.Center };
                Button MiniBtn(string glyph, string tip, string fg, string? bg = null, double w = 22, double h = 20)
                {
                    var b = new Button
                    {
                        Content = new FontIcon { Glyph = glyph, FontSize = 10.5, Foreground = PureNeutralTokens.Brush(fg) },
                        Background = PureNeutralTokens.Brush(bg ?? "00000000"),
                        BorderThickness = new Thickness(0),
                        Width = w,
                        Height = h,
                        Padding = new Thickness(0),
                        CornerRadius = new CornerRadius(5),
                    };
                    ToolTipService.SetToolTip(b, tip);
                    return b;
                }
                var bDet = MiniBtn("\uE946", "Details", p.Muted);
                bDet.Click += async (_, _) => await ShowHostDetailsDialogAsync(captured);
                var bEd = MiniBtn("\uE70F", "Edit", p.Muted);
                bEd.Click += async (_, _) => await ShowHostEditorDialogAsync(captured);
                var bDel = MiniBtn("\uE74D", "Delete", "#E5484D");
                bDel.Click += (_, _) => DeleteHostById(hid);
                var bConn = MiniBtn(isConnected ? "\uE769" : "\uE768", isConnected ? "Focus" : "Connect", env == "production" ? "#FFFFFF" : p.PrimaryButtonFg, env == "production" ? "#E5484D" : p.BrandEmerald, w: 24, h: 20);
                bConn.Click += (_, _) => OpenHostTab(captured);
                rowBtns.Children.Add(bDet);
                rowBtns.Children.Add(bEd);
                rowBtns.Children.Add(bDel);
                rowBtns.Children.Add(bConn);
                selStack.Children.Add(rowBtns);

                rowContainer = new Border
                {
                    Background = PureNeutralTokens.Brush(p.ActiveTab),
                    CornerRadius = new CornerRadius(7),
                    Padding = new Thickness(8, 7, 8, 7),
                    Child = selStack,
                };
            }
            else
            {
                var row = new Grid
                {
                    ColumnSpacing = 7,
                    Padding = new Thickness(8, 5, 6, 5),
                    CornerRadius = new CornerRadius(6),
                    Background = PureNeutralTokens.Brush("00000000"),
                };
                row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
                row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
                row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
                row.Children.Add(new Border
                {
                    Width = 6,
                    Height = 6,
                    CornerRadius = new CornerRadius(3),
                    Background = PureNeutralTokens.Brush(isConnected ? p.BrandEmerald : PureNeutralTokens.EnvAccentHex(env, p)),
                    VerticalAlignment = VerticalAlignment.Center,
                });
                var nameTxt = new TextBlock
                {
                    Text = lbl,
                    Foreground = PureNeutralTokens.Brush(p.Muted),
                    FontSize = 11.5,
                    TextWrapping = TextWrapping.Wrap,
                    VerticalAlignment = VerticalAlignment.Center,
                };
                Grid.SetColumn(nameTxt, 1);
                row.Children.Add(nameTxt);
                var codeLbl = new TextBlock
                {
                    Text = protoCode,
                    Foreground = PureNeutralTokens.Brush(p.Subtle),
                    FontFamily = new FontFamily("Cascadia Mono, Consolas"),
                    FontSize = 10,
                    FontWeight = Microsoft.UI.Text.FontWeights.SemiBold,
                    VerticalAlignment = VerticalAlignment.Center,
                    Margin = new Thickness(2, 0, 2, 0),
                };
                Grid.SetColumn(codeLbl, 2);
                row.Children.Add(codeLbl);
                rowContainer = row;
            }

            rowContainer.Tapped += (_, _) =>
            {
                _selectedHostId = hid;
                _currentSection = "Hosts";
                _activeTabId = null;
                var hgid = GetStr(captured, "group_id");
                _activeGroupId = string.IsNullOrEmpty(hgid) ? null : _groups.FirstOrDefault(g => MatchesActiveVault(g) && (GetStr(g, "id") == hgid || string.Equals(GetStr(g, "name"), hgid, StringComparison.OrdinalIgnoreCase))).ValueKind == JsonValueKind.Object
                    ? GetStr(_groups.First(g => MatchesActiveVault(g) && (GetStr(g, "id") == hgid || string.Equals(GetStr(g, "name"), hgid, StringComparison.OrdinalIgnoreCase))), "id")
                    : null;
                RebuildSidebarHostList();
                RenderActiveWorkspace();
            };
            rowContainer.DoubleTapped += (_, _) => OpenHostTab(captured);

            var fly = new MenuFlyout();
            var mConn = new MenuFlyoutItem { Text = isConnected ? "Focus Session" : "Connect" };
            mConn.Click += (_, _) => OpenHostTab(captured);
            var mDet = new MenuFlyoutItem { Text = "View Details" };
            mDet.Click += async (_, _) => await ShowHostDetailsDialogAsync(captured);
            var mEdit = new MenuFlyoutItem { Text = "Edit" };
            mEdit.Click += async (_, _) => await ShowHostEditorDialogAsync(captured);
            var mDup = new MenuFlyoutItem { Text = "Duplicate" };
            mDup.Click += (_, _) => DuplicateHost(hid, null, useSourceGroup: true);
            var mDel = new MenuFlyoutItem { Text = "Delete" };
            mDel.Click += (_, _) => DeleteHostById(hid);
            fly.Items.Add(mConn);
            fly.Items.Add(mDet);
            fly.Items.Add(mEdit);
            fly.Items.Add(mDup);
            fly.Items.Add(new MenuFlyoutSeparator());
            fly.Items.Add(mDel);
            rowContainer.ContextFlyout = fly;

            SidebarHostsPanel.Children.Add(rowContainer);
        }
    }

    // ─── Vault Persistence & Self-Contained AES-256-GCM Secrets ────────────────
    private string EffectiveWriteVaultScope => _activeVaultScope == "all" ? "personal" : _activeVaultScope;

    private bool MatchesActiveVault(JsonElement item)
    {
        if (_activeVaultScope == "all") return true;
        var vid = GetStr(item, "vault_id", "personal");
        return string.Equals(string.IsNullOrWhiteSpace(vid) ? "personal" : vid, _activeVaultScope, StringComparison.Ordinal);
    }

    private static string? GetVaultSecret(string ns, string account)
    {
        try
        {
            var raw = NativeBridge.ConsumeString(NativeBridge.SecretGetJson(null, ns, account));
            if (string.IsNullOrWhiteSpace(raw)) return null;
            using var doc = JsonDocument.Parse(raw);
            if (doc.RootElement.TryGetProperty("ok", out var ok) && ok.ValueKind == JsonValueKind.True
                && doc.RootElement.TryGetProperty("value", out var v) && v.ValueKind == JsonValueKind.String)
                return v.GetString();
        }
        catch { }
        return null;
    }

    private static bool SetVaultSecret(string ns, string account, string value)
    {
        try
        {
            var raw = NativeBridge.ConsumeString(NativeBridge.SecretSetJson(null, ns, account, value));
            if (string.IsNullOrWhiteSpace(raw)) return false;
            using var doc = JsonDocument.Parse(raw);
            return doc.RootElement.TryGetProperty("ok", out var ok) && ok.ValueKind == JsonValueKind.True;
        }
        catch { return false; }
    }

    private static void DeleteVaultSecret(string ns, string account)
    {
        try { _ = NativeBridge.ConsumeString(NativeBridge.SecretDeleteJson(null, ns, account)); } catch { }
    }

    private static string? GetKeychainSecret(string kid)
    {
        var primary = GetVaultSecret("host-secrets", $"keychain:{kid}:secret");
        if (!string.IsNullOrEmpty(primary)) return primary;
        return GetVaultSecret("host-secrets", $"key:{kid}");
    }

    private string? ResolveHostPassword(string hostId)
    {
        var direct = GetVaultSecret("host-secrets", $"host:{hostId}:password");
        if (!string.IsNullOrEmpty(direct)) return direct;
        var h = _hosts.FirstOrDefault(x => GetStr(x, "id") == hostId);
        if (h.ValueKind == JsonValueKind.Object)
        {
            var kcId = GetStr(h, "keychain_item_id");
            if (!string.IsNullOrEmpty(kcId))
            {
                var kc = _keychainItems.FirstOrDefault(k => GetStr(k, "id") == kcId);
                if (kc.ValueKind == JsonValueKind.Object && GetStr(kc, "kind", "password") == "password")
                    return GetKeychainSecret(kcId);
            }
        }
        return null;
    }

    private string? ResolveHostKeyPem(string hostId)
    {
        var direct = GetVaultSecret("host-secrets", $"host:{hostId}:key");
        if (!string.IsNullOrEmpty(direct)) return direct;
        var h = _hosts.FirstOrDefault(x => GetStr(x, "id") == hostId);
        if (h.ValueKind == JsonValueKind.Object)
        {
            var kcId = GetStr(h, "keychain_item_id");
            if (!string.IsNullOrEmpty(kcId))
            {
                var kc = _keychainItems.FirstOrDefault(k => GetStr(k, "id") == kcId);
                if (kc.ValueKind == JsonValueKind.Object && GetStr(kc, "kind", "password") != "password")
                    return GetKeychainSecret(kcId);
            }
        }
        return null;
    }

    private JsonObject LoadOrCreateVaultObject()
    {
        try
        {
            var raw = NativeBridge.ConsumeString(NativeBridge.StorageLoadJson(null));
            if (!string.IsNullOrWhiteSpace(raw) && JsonNode.Parse(raw) is JsonObject obj)
                return NormalizeVaultDocument(obj);
        }
        catch { }
        return NormalizeVaultDocument(new JsonObject());
    }

    /// <summary>
    /// Ensures every required field of Rust's `LocalVaultDocument` (`tb-storage` / `tb-core`)
    /// is present so `tb_storage_save_json` always serializes cleanly across macOS, Linux & Windows.
    /// </summary>
    private static JsonObject NormalizeVaultDocument(JsonObject obj)
    {
        obj["schema_version"] ??= 1;
        obj["core_version"] ??= AppVersion;
        if (obj["vaults"] is not JsonArray) obj["vaults"] = new JsonArray();
        if (obj["groups"] is not JsonArray) obj["groups"] = new JsonArray();
        if (obj["hosts"] is not JsonArray) obj["hosts"] = new JsonArray();
        if (obj["keychain_items"] is not JsonArray) obj["keychain_items"] = new JsonArray();
        if (obj["tunnels"] is not JsonArray) obj["tunnels"] = new JsonArray();
        if (obj["snippets"] is not JsonArray) obj["snippets"] = new JsonArray();
        if (obj["workspaces"] is not JsonArray) obj["workspaces"] = new JsonArray();

        foreach (var gn in (JsonArray)obj["groups"]!)
        {
            if (gn is not JsonObject g) continue;
            g["id"] ??= Guid.NewGuid().ToString();
            g["vault_id"] ??= "personal";
            if (!g.ContainsKey("parent_group_id") && g.ContainsKey("parent_id"))
                g["parent_group_id"] = g["parent_id"]?.DeepClone();
            g.Remove("parent_id");
            g["name"] ??= "Group";
            if (g["jump_chain"] is not JsonArray) g["jump_chain"] = new JsonArray();
            if (g["tags"] is not JsonArray) g["tags"] = new JsonArray();
        }

        foreach (var hn in (JsonArray)obj["hosts"]!)
        {
            if (hn is not JsonObject h) continue;
            h["id"] ??= Guid.NewGuid().ToString();
            h["vault_id"] ??= "personal";
            h["label"] ??= h["address"]?.DeepClone() ?? "Host";
            h["protocol"] ??= "ssh";
            h["address"] ??= "localhost";
            h["environment"] ??= "default";
            if (h["jump_chain"] is not JsonArray) h["jump_chain"] = new JsonArray();
            h["agent_forwarding"] ??= false;
            if (h["tags"] is not JsonArray) h["tags"] = new JsonArray();
            h["favorite"] ??= false;
            // Convert legacy string hooks into canonical HookSpec objects
            foreach (var hk in new[] { "pre_connect_hook", "post_disconnect_hook" })
            {
                if (h[hk] is JsonValue jv && jv.TryGetValue<string>(out var cmdStr))
                {
                    h[hk] = string.IsNullOrWhiteSpace(cmdStr)
                        ? null
                        : new JsonObject { ["command"] = cmdStr.Trim(), ["timeout_seconds"] = 30, ["abort_on_failure"] = false };
                }
            }
            // Convert legacy flat RDP fields into nested RdpConfig when protocol == rdp
            if (string.Equals(h["protocol"]?.GetValue<string>(), "rdp", StringComparison.OrdinalIgnoreCase) && h["rdp"] is not JsonObject)
            {
                var tls = h["rdp_enable_tls"]?.GetValue<bool>() ?? true;
                var nla = h["rdp_enable_nla"]?.GetValue<bool>() ?? true;
                var dom = h["domain"]?.GetValue<string>();
                h["rdp"] = new JsonObject
                {
                    ["domain"] = string.IsNullOrWhiteSpace(dom) ? null : dom,
                    ["width"] = 1280,
                    ["height"] = 800,
                    ["color_depth"] = 32,
                    ["enable_tls"] = tls,
                    ["enable_nla"] = nla,
                    ["allow_standard_security"] = !nla,
                    ["clipboard_enabled"] = true,
                    ["dynamic_resize"] = true,
                };
            }
            h.Remove("rdp_enable_tls");
            h.Remove("rdp_enable_nla");
            h.Remove("domain");
            h.Remove("jump_route");
        }

        foreach (var kn in (JsonArray)obj["keychain_items"]!)
        {
            if (kn is not JsonObject k) continue;
            k["id"] ??= Guid.NewGuid().ToString();
            k["vault_id"] ??= "personal";
            k["label"] ??= "Identity";
            k["kind"] ??= "password";
            if (!k.ContainsKey("default_username") && k.ContainsKey("username"))
            {
                var u = k["username"]?.GetValue<string>();
                k["default_username"] = string.IsNullOrWhiteSpace(u) ? null : u;
            }
            k.Remove("username");
            k["hardware_backed"] ??= false;
        }

        foreach (var tn in (JsonArray)obj["tunnels"]!)
        {
            if (tn is not JsonObject t) continue;
            t["id"] ??= Guid.NewGuid().ToString();
            t["vault_id"] ??= "personal";
            t["host_id"] ??= "";
            t["label"] ??= "Tunnel";
            var d = t["direction"]?.GetValue<string>() ?? "local";
            if (string.Equals(d, "dynamic", StringComparison.OrdinalIgnoreCase)) t["direction"] = "dynamic_socks5";
            t["bind_address"] ??= "127.0.0.1";
            t["bind_port"] ??= 5433;
            t["auto_start"] ??= false;
        }

        foreach (var sn in (JsonArray)obj["snippets"]!)
        {
            if (sn is not JsonObject s) continue;
            s["id"] ??= Guid.NewGuid().ToString();
            s["vault_id"] ??= "personal";
            s["name"] ??= "Snippet";
            s["body"] ??= "";
            s["execute_immediately"] ??= false;
            if (s["tags"] is not JsonArray) s["tags"] = new JsonArray();
        }

        foreach (var wn in (JsonArray)obj["workspaces"]!)
        {
            if (wn is not JsonObject w) continue;
            w["id"] ??= Guid.NewGuid().ToString();
            w["vault_id"] ??= "personal";
            w["name"] ??= "Workspace";
            if (w["root"] is not JsonObject)
            {
                w["root"] = new JsonObject { ["node"] = "leaf", ["pane_id"] = "p0", ["host_id"] = null, ["initial_cwd"] = null };
            }
            w.Remove("layout");
            if (w["auto_start_tunnel_ids"] is not JsonArray) w["auto_start_tunnel_ids"] = new JsonArray();
        }

        return obj;
    }

    private void LoadSyncDirtyState()
    {
        try
        {
            var path = Path.Combine(AppDataDir(), "sync_dirty.json");
            if (!File.Exists(path)) return;
            using var doc = JsonDocument.Parse(File.ReadAllText(path));
            var root = doc.RootElement;
            if (root.TryGetProperty("gen", out var gEl) && gEl.ValueKind == JsonValueKind.Number && gEl.TryGetInt64(out var gVal))
                _localEditGen = Math.Max(_localEditGen, gVal);
            if (root.TryGetProperty("dirty", out var dEl) && dEl.ValueKind == JsonValueKind.Object)
            {
                foreach (var prop in dEl.EnumerateObject())
                {
                    if (prop.Value.ValueKind == JsonValueKind.Number && prop.Value.TryGetInt64(out var dg))
                        _dirtySyncKeys[prop.Name] = dg;
                }
            }
            if (root.TryGetProperty("deletes", out var delEl) && delEl.ValueKind == JsonValueKind.Object)
            {
                foreach (var prop in delEl.EnumerateObject())
                {
                    if (prop.Value.ValueKind == JsonValueKind.Object)
                    {
                        var dGen = prop.Value.TryGetProperty("gen", out var dgEl) && dgEl.ValueKind == JsonValueKind.Number && dgEl.TryGetInt64(out var v) ? v : ++_localEditGen;
                        var dScope = GetStr(prop.Value, "scope", "personal");
                        _pendingDeleteKeys[prop.Name] = (dGen, string.IsNullOrWhiteSpace(dScope) ? "personal" : dScope);
                    }
                }
            }
        }
        catch { }
    }

    private void SaveSyncDirtyState()
    {
        try
        {
            var dirtyObj = new JsonObject();
            foreach (var kv in _dirtySyncKeys) dirtyObj[kv.Key] = kv.Value;
            var delObj = new JsonObject();
            foreach (var kv in _pendingDeleteKeys)
                delObj[kv.Key] = new JsonObject { ["gen"] = kv.Value.Gen, ["scope"] = kv.Value.Scope };
            var payload = new JsonObject
            {
                ["gen"] = _localEditGen,
                ["dirty"] = dirtyObj,
                ["deletes"] = delObj,
            };
            File.WriteAllText(Path.Combine(AppDataDir(), "sync_dirty.json"), payload.ToJsonString());
        }
        catch { }
    }

    private void RecordVaultDiff(JsonObject nextVault)
    {
        var anyMarked = false;
        void DiffKind(string syncKind, List<JsonElement> prevList, JsonArray? nextArr)
        {
            var prevMap = new Dictionary<string, JsonElement>(StringComparer.Ordinal);
            foreach (var el in prevList)
            {
                var pid = GetStr(el, "id");
                if (!string.IsNullOrEmpty(pid)) prevMap[pid] = el;
            }
            var seenNext = new HashSet<string>(StringComparer.Ordinal);
            if (nextArr is not null)
            {
                foreach (var node in nextArr)
                {
                    if (node is not JsonObject nextObj) continue;
                    var nid = nextObj["id"]?.GetValue<string>() ?? "";
                    if (string.IsNullOrEmpty(nid)) continue;
                    if (syncKind == "host" && string.Equals(nextObj["protocol"]?.GetValue<string>(), "local_pty", StringComparison.OrdinalIgnoreCase))
                        continue;
                    seenNext.Add(nid);
                    var syncKey = $"{syncKind}|{nid}";
                    if (!prevMap.TryGetValue(nid, out var prevEl))
                    {
                        _dirtySyncKeys[syncKey] = ++_localEditGen;
                        _pendingDeleteKeys.Remove(syncKey);
                        anyMarked = true;
                    }
                    else
                    {
                        var prevNode = JsonNode.Parse(prevEl.GetRawText());
                        if (!JsonNode.DeepEquals(prevNode, nextObj))
                        {
                            _dirtySyncKeys[syncKey] = ++_localEditGen;
                            _pendingDeleteKeys.Remove(syncKey);
                            anyMarked = true;
                        }
                    }
                }
            }
            foreach (var prevKv in prevMap)
            {
                if (seenNext.Contains(prevKv.Key)) continue;
                if (syncKind == "host" && string.Equals(GetStr(prevKv.Value, "protocol"), "local_pty", StringComparison.OrdinalIgnoreCase))
                    continue;
                var syncKey = $"{syncKind}|{prevKv.Key}";
                var prevScope = GetStr(prevKv.Value, "vault_id", "personal");
                if (string.IsNullOrWhiteSpace(prevScope)) prevScope = "personal";
                _pendingDeleteKeys[syncKey] = (++_localEditGen, prevScope);
                _dirtySyncKeys.Remove(syncKey);
                anyMarked = true;
            }
        }

        DiffKind("group", _groups, nextVault["groups"] as JsonArray);
        DiffKind("host", _hosts, nextVault["hosts"] as JsonArray);
        DiffKind("keychain_item", _keychainItems, nextVault["keychain_items"] as JsonArray);
        DiffKind("tunnel_rule", _tunnels, nextVault["tunnels"] as JsonArray);
        DiffKind("snippet", _snippets, nextVault["snippets"] as JsonArray);
        DiffKind("workspace", _workspaces, nextVault["workspaces"] as JsonArray);

        if (anyMarked) SaveSyncDirtyState();
    }

    private void SaveVaultAndReload(JsonObject vaultObj, bool triggerCloudSync = true)
    {
        var normalized = NormalizeVaultDocument(vaultObj);
        if (triggerCloudSync) RecordVaultDiff(normalized);
        var saveRes = NativeBridge.ConsumeString(NativeBridge.StorageSaveJson(null, normalized.ToJsonString()));
        if (!string.IsNullOrWhiteSpace(saveRes) && saveRes.Contains("\"ok\":false", StringComparison.OrdinalIgnoreCase))
        {
            ShowToast("Vault save warning — check fields");
        }
        LoadVaultHosts();
        RebuildSidebarNavigation();
        RebuildSidebarHostList();
        if (_activeTabId is null) RenderActiveWorkspace();
        if (triggerCloudSync && !string.IsNullOrWhiteSpace(_accessToken))
        {
            _ = RefreshCloudWorkspaceAsync(waitIfInFlight: true);
        }
    }

    private void LoadVaultHosts()
    {
        _groups.Clear();
        _hosts.Clear();
        _keychainItems.Clear();
        _tunnels.Clear();
        _snippets.Clear();
        _workspaces.Clear();
        try
        {
            var raw = NativeBridge.ConsumeString(NativeBridge.StorageLoadJson(null));
            if (string.IsNullOrWhiteSpace(raw)) return;
            using var doc = JsonDocument.Parse(raw);
            var root = doc.RootElement;
            if (root.TryGetProperty("groups", out var ga) && ga.ValueKind == JsonValueKind.Array) foreach (var x in ga.EnumerateArray()) _groups.Add(x.Clone());
            if (root.TryGetProperty("hosts", out var ha) && ha.ValueKind == JsonValueKind.Array) foreach (var x in ha.EnumerateArray()) _hosts.Add(x.Clone());
            if (root.TryGetProperty("keychain_items", out var ka) && ka.ValueKind == JsonValueKind.Array) foreach (var x in ka.EnumerateArray()) _keychainItems.Add(x.Clone());
            if (root.TryGetProperty("tunnels", out var ta) && ta.ValueKind == JsonValueKind.Array) foreach (var x in ta.EnumerateArray()) _tunnels.Add(x.Clone());
            if (root.TryGetProperty("snippets", out var sa) && sa.ValueKind == JsonValueKind.Array) foreach (var x in sa.EnumerateArray()) _snippets.Add(x.Clone());
            if (root.TryGetProperty("workspaces", out var wa) && wa.ValueKind == JsonValueKind.Array) foreach (var x in wa.EnumerateArray()) _workspaces.Add(x.Clone());
        }
        catch { }
    }

    private void MigrateAllLegacyWindowsVaultSecrets()
    {
        try
        {
            var vault = new PasswordVault();
            foreach (var cred in vault.RetrieveAll())
            {
                if (!cred.Resource.StartsWith("app.termbase.", StringComparison.OrdinalIgnoreCase)) continue;
                try
                {
                    cred.RetrievePassword();
                    if (string.IsNullOrEmpty(cred.Password)) continue;
                    var ns = cred.Resource.Equals("app.termbase.cloud", StringComparison.OrdinalIgnoreCase) ? "cloud" : "host-secrets";
                    var acct = cred.Resource.Equals("app.termbase.cloud", StringComparison.OrdinalIgnoreCase) ? "oauth-access-token" : cred.UserName;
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

    private static string FindOrCreateKeychainIdentity(
        JsonObject vaultObj,
        string vaultScope,
        string kind,
        string username,
        string fallbackLabel,
        string secret,
        string? currentKcId = null)
    {
        var kcArr = vaultObj["keychain_items"] as JsonArray ?? new JsonArray();
        vaultObj["keychain_items"] = kcArr;
        var normScope = string.IsNullOrWhiteSpace(vaultScope) ? "personal" : vaultScope.Trim();
        var isPw = kind.Equals("password", StringComparison.OrdinalIgnoreCase);
        var normSecret = isPw ? secret : secret.Trim();

        // 1. If already linked to a Keychain entry with the exact same secret, reuse it directly
        if (!string.IsNullOrEmpty(currentKcId))
        {
            var cur = kcArr.FirstOrDefault(k => k?["id"]?.GetValue<string>() == currentKcId) as JsonObject;
            if (cur is not null)
            {
                var curKind = cur["kind"]?.GetValue<string>() ?? "password";
                var curIsPw = curKind.Equals("password", StringComparison.OrdinalIgnoreCase);
                var curSecret = GetKeychainSecret(currentKcId);
                if (curIsPw == isPw && curSecret is not null && (isPw ? curSecret == normSecret : curSecret.Trim() == normSecret))
                    return currentKcId;
            }
        }

        // 2. Deduplicate against any existing Keychain entry in the same vault scope
        foreach (var node in kcArr)
        {
            if (node is not JsonObject kObj) continue;
            var existingId = kObj["id"]?.GetValue<string>() ?? "";
            if (string.IsNullOrEmpty(existingId)) continue;
            var existingScope = kObj["vault_id"]?.GetValue<string>();
            if (string.IsNullOrWhiteSpace(existingScope)) existingScope = "personal";
            if (!existingScope.Equals(normScope, StringComparison.Ordinal)) continue;
            var existingKind = kObj["kind"]?.GetValue<string>() ?? "password";
            var existingIsPw = existingKind.Equals("password", StringComparison.OrdinalIgnoreCase);
            if (existingIsPw != isPw) continue;
            var existingSecret = GetKeychainSecret(existingId);
            if (string.IsNullOrEmpty(existingSecret)) continue;
            if (isPw)
            {
                var existingUser = kObj["default_username"]?.GetValue<string>() ?? "";
                if (existingSecret == normSecret && (string.IsNullOrEmpty(existingUser) || string.IsNullOrEmpty(username) || existingUser.Equals(username, StringComparison.OrdinalIgnoreCase)))
                    return existingId;
            }
            else if (existingSecret.Trim() == normSecret)
            {
                return existingId;
            }
        }

        // 3. Create a new Keychain identity only when no identical secret exists in this vault
        var kid = Guid.NewGuid().ToString();
        if (SetVaultSecret("host-secrets", $"keychain:{kid}:secret", normSecret))
        {
            var baseName = !string.IsNullOrWhiteSpace(username)
                ? $"{username} ({(isPw ? "Password" : kind.ToUpperInvariant())})"
                : $"{fallbackLabel} ({(isPw ? "Password" : kind.ToUpperInvariant())})";
            var candidate = baseName;
            var suffix = 2;
            while (kcArr.Any(k => (k?["label"]?.GetValue<string>() ?? "").Equals(candidate, StringComparison.OrdinalIgnoreCase)))
                candidate = $"{baseName} {suffix++}";
            kcArr.Add(new JsonObject
            {
                ["id"] = kid,
                ["vault_id"] = normScope,
                ["label"] = candidate,
                ["kind"] = kind,
                ["default_username"] = string.IsNullOrWhiteSpace(username) ? null : username,
                ["hardware_backed"] = false,
            });
            return kid;
        }
        return "";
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
            foreach (var node in hostsArr)
            {
                if (node is not JsonObject hObj) continue;
                var hid = hObj["id"]?.GetValue<string>() ?? "";
                if (string.IsNullOrEmpty(hid)) continue;
                var existingKc = hObj["keychain_item_id"]?.GetValue<string>();
                if (!string.IsNullOrEmpty(existingKc) && kcArr.Any(k => k?["id"]?.GetValue<string>() == existingKc)) continue;
                var pw = GetVaultSecret("host-secrets", $"host:{hid}:password");
                var key = string.IsNullOrEmpty(pw) ? GetVaultSecret("host-secrets", $"host:{hid}:key") : null;
                var secret = !string.IsNullOrEmpty(pw) ? pw : key;
                if (string.IsNullOrEmpty(secret)) continue;
                var isPw = !string.IsNullOrEmpty(pw);
                var kind = isPw ? "password" : (secret.Contains("RSA PRIVATE KEY") ? "rsa" : (secret.Contains("EC PRIVATE KEY") ? "ecdsa" : "ed25519"));
                var kid = FindOrCreateKeychainIdentity(
                    vaultObj,
                    hObj["vault_id"]?.GetValue<string>() ?? "personal",
                    kind,
                    hObj["username"]?.GetValue<string>() ?? "",
                    hObj["label"]?.GetValue<string>() ?? "Host",
                    secret,
                    existingKc);
                if (!string.IsNullOrEmpty(kid))
                {
                    hObj["keychain_item_id"] = kid;
                    DeleteVaultSecret("host-secrets", $"host:{hid}:password");
                    DeleteVaultSecret("host-secrets", $"host:{hid}:key");
                    changed = true;
                }
            }
            if (changed) SaveVaultAndReload(vaultObj);
        }
        catch { }
    }

    // ─── Cloud Account, Orgs, Nested Teams, Invitations & Sync ─────────────────
    private void LoadPersistedCloudSession()
    {
        try
        {
            var path = Path.Combine(AppDataDir(), "cloud_ui_cache.json");
            if (File.Exists(path))
            {
                var cache = JsonSerializer.Deserialize<CloudUiCache>(File.ReadAllText(path));
                if (cache is not null)
                {
                    if (!string.IsNullOrWhiteSpace(cache.Origin)) _serverOrigin = cache.Origin.Trim();
                    _cachedAccountEmail = cache.Email ?? "";
                    _cachedAccountDisplayName = cache.DisplayName ?? "";
                    _autoCheckUpdates = cache.AutoCheckUpdates;
                    if (cache.Orgs is not null) { _orgs.Clear(); _orgs.AddRange(cache.Orgs); }
                    if (cache.Teams is not null) { _teams.Clear(); _teams.AddRange(cache.Teams); }
                    if (cache.LinkedServers is not null) { _linkedServers.Clear(); _linkedServers.AddRange(cache.LinkedServers); }
                }
            }
            _accessToken = GetVaultSecret("cloud", "oauth-access-token");
            _refreshToken = GetVaultSecret("cloud", "oauth-refresh-token");
        }
        catch { }
    }

    private void SavePersistedCloudCache()
    {
        try
        {
            var cache = new CloudUiCache(_serverOrigin, _cachedAccountEmail, _orgs.ToList(), _teams.ToList(), string.IsNullOrWhiteSpace(_cachedAccountDisplayName) ? null : _cachedAccountDisplayName, _autoCheckUpdates, _linkedServers.ToList());
            File.WriteAllText(Path.Combine(AppDataDir(), "cloud_ui_cache.json"), JsonSerializer.Serialize(cache));
            PersistVaultNamesDirectory();
        }
        catch { }
    }

    /// <summary>
    /// Writes non-secret vault display names next to `vault.json` so `termbase mcp serve` resolves Org & Team names.
    /// </summary>
    private void PersistVaultNamesDirectory()
    {
        try
        {
            var cfgDir = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.UserProfile), ".config", "termbase");
            Directory.CreateDirectory(cfgDir);
            var map = new JsonObject
            {
                ["personal"] = new JsonObject { ["name"] = "Personal Vault", ["kind"] = "personal" },
            };
            foreach (var srv in _linkedServers.Where(s => s.IncludePersonalVault))
            {
                map[srv.ScopedVaultId("personal")] = new JsonObject
                {
                    ["name"] = $"Personal Vault ({srv.Label})",
                    ["kind"] = "personal",
                    ["server_label"] = srv.Label,
                };
            }
            foreach (var o in _orgs)
            {
                var entry = new JsonObject { ["name"] = o.Name, ["kind"] = "org", ["role"] = o.Role };
                if (!string.IsNullOrWhiteSpace(o.ServerLabel)) entry["server_label"] = o.ServerLabel;
                map[o.VaultScope] = entry;
            }
            foreach (var t in _teams)
            {
                var entry = new JsonObject { ["name"] = t.Name, ["kind"] = "team", ["role"] = t.Role };
                if (!string.IsNullOrWhiteSpace(t.ServerLabel)) entry["server_label"] = t.ServerLabel;
                map[t.VaultScope] = entry;
            }
            File.WriteAllText(Path.Combine(cfgDir, "vault_names.json"), map.ToJsonString(new JsonSerializerOptions { WriteIndented = true }));
        }
        catch { }
    }

    private static string UserInitialsFrom(string nameOrEmail)
    {
        var s = (nameOrEmail ?? "").Trim();
        if (string.IsNullOrEmpty(s)) return "TB";
        var atIdx = s.IndexOf('@');
        if (atIdx > 0) s = s[..atIdx];
        var parts = s.Split(new[] { ' ', '.', '_', '-' }, StringSplitOptions.RemoveEmptyEntries);
        if (parts.Length >= 2)
            return $"{char.ToUpperInvariant(parts[0][0])}{char.ToUpperInvariant(parts[1][0])}";
        return s.Length >= 2 ? s[..2].ToUpperInvariant() : s.ToUpperInvariant();
    }

    private void RefreshAccountCardChrome()
    {
        var p = CurrentPalette;
        var signedIn = !string.IsNullOrWhiteSpace(_accessToken);
        SignedOutAccountPanel.Visibility = signedIn ? Visibility.Collapsed : Visibility.Visible;
        SignedInAccountRow.Visibility = signedIn ? Visibility.Visible : Visibility.Collapsed;
        if (signedIn)
        {
            var email = string.IsNullOrEmpty(_cachedAccountEmail) ? "Signed In" : _cachedAccountEmail;
            var displayName = !string.IsNullOrWhiteSpace(_cachedAccountDisplayName)
                ? _cachedAccountDisplayName.Trim()
                : (email.Contains('@') ? email[..email.IndexOf('@')] : email);
            SidebarAvatarInitials.Text = UserInitialsFrom(displayName);
            SidebarAccountTitle.Text = displayName;
            var expiredOrError = _syncState is "expired" or "error";
            SidebarOnlineDot.Background = PureNeutralTokens.Brush(expiredOrError ? "#D97706" : p.BrandEmerald);
            SidebarSyncNowBtn.Foreground = PureNeutralTokens.Brush(expiredOrError ? "#D97706" : p.BrandEmerald);
            switch (_syncState)
            {
                case "syncing":
                    SyncBadgeText.Text = "Syncing vaults…";
                    SyncBadgeText.Foreground = PureNeutralTokens.Brush(p.BrandEmerald);
                    break;
                case "expired":
                    SyncBadgeText.Text = "Session expired · Sign in";
                    SyncBadgeText.Foreground = PureNeutralTokens.Brush("#D97706");
                    break;
                case "error":
                    SyncBadgeText.Text = "Sync offline · Retry";
                    SyncBadgeText.Foreground = PureNeutralTokens.Brush("#D97706");
                    break;
                default:
                    SyncBadgeText.Text = email;
                    SyncBadgeText.Foreground = PureNeutralTokens.Brush(p.Muted);
                    break;
            }

            // Build macOS-parity Account "..." MenuFlyout
            var acctMenu = new MenuFlyout();
            var mSettings = new MenuFlyoutItem { Text = "Account & Server Settings…", Icon = new FontIcon { Glyph = "\uE713" } };
            mSettings.Click += async (_, _) => await ShowAccountModalAsync();
            var mSync = new MenuFlyoutItem { Text = "Sync Vaults & Organizations", Icon = new FontIcon { Glyph = "\uE895" } };
            mSync.Click += async (_, _) => await TriggerManualSyncAsync();
            var mPortal = new MenuFlyoutItem { Text = "Open Web Account Portal ↗", Icon = new FontIcon { Glyph = "\uE774" } };
            mPortal.Click += async (_, _) =>
            {
                var portalUrl = string.Equals(_serverOrigin.TrimEnd('/'), "https://api.termbase.app", StringComparison.OrdinalIgnoreCase)
                    ? "https://account.termbase.app"
                    : _serverOrigin;
                if (Uri.TryCreate(portalUrl, UriKind.Absolute, out var u))
                    await Windows.System.Launcher.LaunchUriAsync(u);
            };
            var mSignOut = new MenuFlyoutItem { Text = "Sign Out", Icon = new FontIcon { Glyph = "\uF3B1", Foreground = PureNeutralTokens.Brush("#E5484D") }, Foreground = PureNeutralTokens.Brush("#E5484D") };
            mSignOut.Click += (_, _) => SignOutAccount();

            acctMenu.Items.Add(mSettings);
            acctMenu.Items.Add(mSync);
            acctMenu.Items.Add(mPortal);
            acctMenu.Items.Add(new MenuFlyoutSeparator());
            acctMenu.Items.Add(mSignOut);
            SidebarAccountMenuBtn.Flyout = acctMenu;
        }
        else
        {
            SignedOutTitleText.Text = "Not signed in";
            SignedOutSubText.Text = "Local Vault";
        }
    }

    private void SignOutAccount()
    {
        foreach (var ls in _linkedServers)
        {
            DeleteVaultSecret("cloud", $"linked:{ls.Id}:access-token");
            DeleteVaultSecret("cloud", $"linked:{ls.Id}:refresh-token");
        }
        _accessToken = null;
        _refreshToken = null;
        _cachedAccountEmail = "";
        _cachedAccountDisplayName = "";
        _syncState = "idle";
        _syncErrorMessage = "";
        _lastSyncSummary = "";
        _orgs.Clear();
        _teams.Clear();
        _invitations.Clear();
        _syncScopes.Clear();
        _linkedServers.Clear();
        _activeVaultScope = "personal";
        DeleteVaultSecret("cloud", "oauth-access-token");
        DeleteVaultSecret("cloud", "oauth-refresh-token");
        SavePersistedCloudCache();
        RefreshAccountCardChrome();
        RebuildVaultSelector();
        RebuildSidebarNavigation();
        RenderActiveWorkspace();
        ShowToast("Signed out");
    }

    private void SelectVaultScope(string tag)
    {
        if (tag == "connect-server")
        {
            _ = ShowConnectServerDialogAsync();
            return;
        }
        if (tag.StartsWith("signin:", StringComparison.Ordinal))
        {
            var sid = tag["signin:".Length..];
            _ = SignInLinkedServerAsync(sid);
            return;
        }
        if (tag == "manage")
        {
            _currentSection = "Org & Team Vaults";
            _activeTabId = null;
            RebuildTopTabStrip();
            RebuildSidebarNavigation();
            RenderActiveWorkspace();
            return;
        }
        if (tag == "account")
        {
            _ = ShowAccountModalAsync();
            return;
        }
        _activeVaultScope = tag;
        _activeGroupId = null;
        RebuildVaultSelector();
        RebuildSidebarNavigation();
        RebuildSidebarHostList();
        RenderActiveWorkspace();
    }

    private void RebuildVaultSelector()
    {
        if (VaultSwitcherBtn is null) return;
        var p = CurrentPalette;

        // 1. Update Vault Switcher Card title, subtitle & icon (1:1 macOS sidebarVaultSwitcher)
        VaultSwitcherTitle.Text = DisplayNameForVaultScope(_activeVaultScope);
        VaultSwitcherSubtitle.Text = _orgs.Count == 0
            ? "Owner · Vault Scope"
            : $"{_orgs.Count} org · {_teams.Count} team";
        VaultSwitcherIcon.Glyph = _activeVaultScope == "all"
            ? "\uF0E2"
            : ((_activeVaultScope.StartsWith("org:", StringComparison.Ordinal) || _activeVaultScope.Contains("::org:", StringComparison.Ordinal))
                ? "\uE731"
                : ((_activeVaultScope.StartsWith("team:", StringComparison.Ordinal) || _activeVaultScope.Contains("::team:", StringComparison.Ordinal))
                    ? "\uE716"
                    : "\uE72E"));

        // 2. Build macOS-parity grouped Vault Switcher MenuFlyout
        var fly = new MenuFlyout();

        void AddVaultRow(string title, string tag, string glyph)
        {
            var selected = string.Equals(_activeVaultScope, tag, StringComparison.Ordinal);
            var mi = new MenuFlyoutItem
            {
                Text = selected ? $"✓  {title}" : title,
                Icon = new FontIcon { Glyph = glyph, Foreground = PureNeutralTokens.Brush(selected ? p.BrandEmerald : p.Muted) },
                Foreground = PureNeutralTokens.Brush(selected ? p.BrandEmerald : p.Text),
            };
            mi.Click += (_, _) => SelectVaultScope(tag);
            fly.Items.Add(mi);
        }

        void AddHeaderRow(string label, string? fgHex = null)
        {
            fly.Items.Add(new MenuFlyoutItem
            {
                Text = label,
                IsEnabled = false,
                Foreground = PureNeutralTokens.Brush(fgHex ?? p.Subtle),
                FontSize = 11,
            });
        }

        AddVaultRow("All Vaults", "all", "\uF0E2");
        fly.Items.Add(new MenuFlyoutSeparator());
        AddHeaderRow($"{PrimaryServerDisplayName.ToUpperInvariant()} · PRIMARY", p.BrandEmerald);
        AddVaultRow("Personal Vault", "personal", "\uE77B");

        foreach (var o in _orgs.Where(x => string.IsNullOrEmpty(x.ServerId)))
        {
            AddVaultRow($"{o.Name} ({o.Role})", o.VaultScope, "\uE731");
            foreach (var t in _teams.Where(x => string.IsNullOrEmpty(x.ServerId) && x.OrgId == o.Id))
                AddVaultRow($"  ↳ {t.Name}", t.VaultScope, "\uE716");
        }

        foreach (var srv in _linkedServers)
        {
            fly.Items.Add(new MenuFlyoutSeparator());
            var st = srv.Reachable ? (srv.SignedIn ? "ONLINE" : "SIGN IN") : "PRIVATE";
            AddHeaderRow($"{srv.Label.ToUpperInvariant()} · {st}", srv.Reachable && srv.SignedIn ? p.BrandEmerald : "#D97706");
            if (!srv.Reachable)
            {
                AddHeaderRow($"  {srv.ReachabilityLabel} · VPN or LAN may be required", "#D97706");
            }
            else if (!srv.SignedIn)
            {
                AddVaultRow($"Sign in to {srv.Label}…", $"signin:{srv.Id}", "\uE8D7");
            }

            if (srv.IncludePersonalVault && srv.SignedIn)
                AddVaultRow($"Personal Vault ({srv.Label})", srv.ScopedVaultId("personal"), "\uE77B");

            foreach (var o in _orgs.Where(x => x.ServerId == srv.Id))
            {
                AddVaultRow($"{o.Name} ({o.Role})", o.VaultScope, "\uE731");
                foreach (var t in _teams.Where(x => x.ServerId == srv.Id && x.OrgId == o.Id))
                    AddVaultRow($"  ↳ {t.Name}", t.VaultScope, "\uE716");
            }
        }

        fly.Items.Add(new MenuFlyoutSeparator());
        AddVaultRow("Connect Self-Hosted Server…", "connect-server", "\uE968");
        AddVaultRow("Manage Orgs & Teams…", "manage", "\uE713");
        AddVaultRow(string.IsNullOrWhiteSpace(_accessToken) ? "Sign In for Team Vaults…" : "Account & Sync…", "account", "\uE77B");

        VaultSwitcherBtn.Flyout = fly;
    }

    private string DisplayNameForVaultScope(string scope)
    {
        if (string.IsNullOrWhiteSpace(scope) || scope == "personal") return "Personal Vault";
        if (scope == "all") return "All Vaults";
        var orgMatch = _orgs.FirstOrDefault(o => o.VaultScope == scope);
        if (orgMatch is not null)
            return string.IsNullOrWhiteSpace(orgMatch.ServerLabel) ? orgMatch.Name : $"{orgMatch.Name} ({orgMatch.ServerLabel})";
        var teamMatch = _teams.FirstOrDefault(t => t.VaultScope == scope);
        if (teamMatch is not null)
            return string.IsNullOrWhiteSpace(teamMatch.ServerLabel) ? $"Team: {teamMatch.Name}" : $"Team: {teamMatch.Name} ({teamMatch.ServerLabel})";
        var srvMatch = _linkedServers.FirstOrDefault(s => s.ScopedVaultId("personal") == scope);
        if (srvMatch is not null)
            return $"Personal Vault ({srvMatch.Label})";
        return scope;
    }

    private async Task TriggerManualSyncAsync()
    {
        if (string.IsNullOrWhiteSpace(_accessToken))
        {
            await ShowAccountModalAsync();
            return;
        }
        if (_syncState == "expired" && string.IsNullOrWhiteSpace(_refreshToken))
        {
            ShowToast("Session expired — sign in again to resume encrypted sync");
            await ShowAccountModalAsync();
            return;
        }
        await RefreshCloudWorkspaceAsync(interactive: true);
    }

    private async Task RefreshCloudWorkspaceAsync(bool interactive = false, bool waitIfInFlight = false)
    {
        var token = _accessToken;
        if (string.IsNullOrWhiteSpace(token))
        {
            if (interactive) await ShowAccountModalAsync();
            return;
        }
        if (_syncInFlight)
        {
            if (!waitIfInFlight)
            {
                if (interactive) ShowToast("Sync already in progress…");
                return;
            }
            for (var wait = 0; wait < 60 && _syncInFlight; wait++)
            {
                await Task.Delay(100);
            }
            if (_syncInFlight) return;
            token = _accessToken;
            if (string.IsNullOrWhiteSpace(token)) return;
        }
        _syncInFlight = true;
        var origin = _serverOrigin;
        var refreshTok = _refreshToken;
        _syncState = "syncing";
        RefreshAccountCardChrome();

        // Snapshot local vault & dirty/pending-delete state before entering worker thread
        var localVaultJson = LoadOrCreateVaultObject().ToJsonString();
        var dirtySnapshot = new Dictionary<string, long>(_dirtySyncKeys, StringComparer.Ordinal);
        var pendingDeletesSnapshot = new Dictionary<string, (long Gen, string Scope)>(_pendingDeleteKeys, StringComparer.Ordinal);
        var editGenSnapshot = _localEditGen;

        var result = await Task.Run(() =>
        {
            var orgs = new List<CloudOrgRecord>();
            var teams = new List<CloudTeamRecord>();
            var invites = new List<CloudInvitationRecord>();
            var scopes = new List<CloudScopeRecord>();
            var linkedServers = new List<LinkedServerRecord>();
            var pulledGroups = new List<JsonObject>();
            var pulledHosts = new List<JsonObject>();
            var pulledKeychain = new List<JsonObject>();
            var pulledTunnels = new List<JsonObject>();
            var pulledSnippets = new List<JsonObject>();
            var pulledWorkspaces = new List<JsonObject>();
            var deletedGroupIds = new HashSet<string>(StringComparer.Ordinal);
            var deletedHostIds = new HashSet<string>(StringComparer.Ordinal);
            var deletedKeychainIds = new HashSet<string>(StringComparer.Ordinal);
            var deletedTunnelIds = new HashSet<string>(StringComparer.Ordinal);
            var deletedSnippetIds = new HashSet<string>(StringComparer.Ordinal);
            var deletedWorkspaceIds = new HashSet<string>(StringComparer.Ordinal);
            var appliedPushKeys = new HashSet<string>(StringComparer.Ordinal);
            var appliedDeleteKeys = new HashSet<string>(StringComparer.Ordinal);
            var pulledCount = 0;
            var pushedCount = 0;
            var email = "";
            var displayName = "";
            string? rotatedAccess = null;
            string? rotatedRefresh = null;

            static (bool ok, bool authExpired, string email, string displayName, string err) ParseMe(string? raw)
            {
                if (string.IsNullOrWhiteSpace(raw)) return (false, false, "", "", "Empty response from server");
                try
                {
                    using var meDoc = JsonDocument.Parse(raw);
                    var r = meDoc.RootElement;
                    if (r.TryGetProperty("ok", out var okProp) && okProp.ValueKind == JsonValueKind.False)
                    {
                        var err = r.TryGetProperty("error", out var eProp) && eProp.ValueKind == JsonValueKind.String
                            ? eProp.GetString() ?? "Request failed"
                            : "Request failed";
                        var isAuth = err.Contains("401", StringComparison.OrdinalIgnoreCase)
                            || err.Contains("unauthorized", StringComparison.OrdinalIgnoreCase)
                            || err.Contains("expired", StringComparison.OrdinalIgnoreCase)
                            || err.Contains("invalid token", StringComparison.OrdinalIgnoreCase);
                        return (false, isAuth, "", "", err);
                    }
                    var em = r.TryGetProperty("email", out var emEl) && emEl.ValueKind == JsonValueKind.String
                        ? emEl.GetString() ?? ""
                        : "";
                    var dn = r.TryGetProperty("display_name", out var dnEl) && dnEl.ValueKind == JsonValueKind.String
                        ? dnEl.GetString() ?? ""
                        : "";
                    return (true, false, em, dn, "");
                }
                catch (Exception ex)
                {
                    return (false, false, "", "", ex.Message);
                }
            }

            // Parse local vault records for push across primary & all linked servers
            var localDoc = JsonNode.Parse(localVaultJson) as JsonObject ?? new JsonObject();
            var localGroups = localDoc["groups"] as JsonArray ?? new JsonArray();
            var localHosts = localDoc["hosts"] as JsonArray ?? new JsonArray();
            var localKeychain = localDoc["keychain_items"] as JsonArray ?? new JsonArray();
            var localTunnels = localDoc["tunnels"] as JsonArray ?? new JsonArray();
            var localSnippets = localDoc["snippets"] as JsonArray ?? new JsonArray();
            var localWorkspaces = localDoc["workspaces"] as JsonArray ?? new JsonArray();

            void SyncServerWorkspace(string srvOrigin, string srvToken, string? serverId, string? serverLabel, bool includePersonalVault)
            {
                // Orgs
                var serverOrgs = new List<CloudOrgRecord>();
                var orgsRaw = NativeBridge.ConsumeString(NativeBridge.CloudListOrgsJson(srvOrigin, srvToken));
                if (!string.IsNullOrWhiteSpace(orgsRaw))
                {
                    try
                    {
                        using var od = JsonDocument.Parse(orgsRaw);
                        if ((od.RootElement.TryGetProperty("organizations", out var arr) || od.RootElement.TryGetProperty("orgs", out arr)) && arr.ValueKind == JsonValueKind.Array)
                        {
                            foreach (var r in arr.EnumerateArray())
                            {
                                var oid = GetStr(r, "id");
                                var oname = GetStr(r, "name");
                                if (string.IsNullOrEmpty(oid) || string.IsNullOrEmpty(oname)) continue;
                                var orole = GetStr(r, "caller_role", GetStr(r, "role", "member"));
                                var rec = new CloudOrgRecord(oid, oname, GetStr(r, "slug"), orole, serverId, serverLabel, serverId is null ? null : srvOrigin);
                                serverOrgs.Add(rec);
                                orgs.Add(rec);
                            }
                        }
                    }
                    catch { }
                }

                // Teams per org
                foreach (var o in serverOrgs)
                {
                    var detRaw = NativeBridge.ConsumeString(NativeBridge.CloudGetOrgJson(srvOrigin, srvToken, o.Id));
                    if (string.IsNullOrWhiteSpace(detRaw)) continue;
                    try
                    {
                        using var dd = JsonDocument.Parse(detRaw);
                        if (dd.RootElement.TryGetProperty("teams", out var tArr) && tArr.ValueKind == JsonValueKind.Array)
                        {
                            foreach (var t in tArr.EnumerateArray())
                            {
                                var tid = GetStr(t, "id");
                                var tname = GetStr(t, "name");
                                if (string.IsNullOrEmpty(tid) || string.IsNullOrEmpty(tname)) continue;
                                var pid = t.TryGetProperty("parent_team_id", out var pEl) && pEl.ValueKind == JsonValueKind.String ? pEl.GetString() : null;
                                teams.Add(new CloudTeamRecord(tid, o.Id, pid, tname, GetStr(t, "caller_role", GetStr(t, "role", "member")), serverId, serverLabel, serverId is null ? null : srvOrigin));
                            }
                        }
                    }
                    catch { }
                }

                // Incoming Invitations
                var invRaw = NativeBridge.ConsumeString(NativeBridge.CloudListInvitationsJson(srvOrigin, srvToken));
                if (!string.IsNullOrWhiteSpace(invRaw))
                {
                    try
                    {
                        using var idoc = JsonDocument.Parse(invRaw);
                        if (idoc.RootElement.TryGetProperty("invitations", out var iArr) && iArr.ValueKind == JsonValueKind.Array)
                        {
                            foreach (var r in iArr.EnumerateArray())
                            {
                                var iid = GetStr(r, "id");
                                if (string.IsNullOrEmpty(iid)) continue;
                                var tName = GetStr(r, "team_name");
                                if (string.IsNullOrEmpty(tName)) tName = GetStr(r, "organization_name");
                                if (string.IsNullOrEmpty(tName)) tName = GetStr(r, "target_name", GetStr(r, "org_name", "Vault"));
                                invites.Add(new CloudInvitationRecord(
                                    iid,
                                    GetStr(r, "kind", "org"),
                                    tName,
                                    GetStr(r, "role", "member"),
                                    GetStr(r, "inviter_email", ""),
                                    serverId,
                                    serverLabel,
                                    serverId is null ? null : srvOrigin));
                            }
                        }
                    }
                    catch { }
                }

                // Device registration (origin-keyed, ensuring persistent X25519 DEK seed for Suite tb1 E2EE)
                var devKeyAccount = $"device-identity:{srvOrigin}";
                var existingDevJson = GetVaultSecret("cloud", devKeyAccount);
                var ensuredRaw = NativeBridge.ConsumeString(NativeBridge.CloudEnsureDeviceIdentityJson(existingDevJson));
                string? dskSeedB64 = null;
                var myKeyDeviceId = "";
                var myDskPub = "";
                var myDekSeed = "";
                var myDekPub = "";
                if (!string.IsNullOrWhiteSpace(ensuredRaw))
                {
                    try
                    {
                        using var edoc = JsonDocument.Parse(ensuredRaw);
                        var er = edoc.RootElement;
                        if (er.TryGetProperty("identity", out var dr) && dr.ValueKind == JsonValueKind.Object)
                        {
                            var upgraded = er.TryGetProperty("upgraded", out var upEl) && upEl.ValueKind == JsonValueKind.True;
                            if (upgraded || string.IsNullOrWhiteSpace(existingDevJson))
                            {
                                SetVaultSecret("cloud", devKeyAccount, dr.GetRawText());
                            }
                            dskSeedB64 = GetStr(dr, "dsk_seed_b64");
                            myKeyDeviceId = GetStr(dr, "key_device_id");
                            myDskPub = GetStr(dr, "dsk_public_key_b64", GetStr(dr, "dsk_pub_b64"));
                            myDekSeed = GetStr(dr, "dek_seed_b64");
                            myDekPub = GetStr(dr, "dek_public_key_b64", GetStr(dr, "dek_pub_b64"));
                            var reg = new JsonObject
                            {
                                ["machine_id_hash"] = GetStr(dr, "machine_id_hash"),
                                ["install_id"] = GetStr(dr, "install_id"),
                                ["platform"] = "windows",
                                ["name"] = Environment.MachineName,
                                ["app_version"] = AppVersion,
                                ["os_version"] = $"Windows {Environment.OSVersion.Version}",
                                ["key_device_id"] = myKeyDeviceId,
                                ["dsk_public_key_b64"] = myDskPub,
                                ["dek_public_key_b64"] = myDekPub,
                            };
                            _ = NativeBridge.ConsumeString(NativeBridge.CloudRegisterDeviceJson(srvOrigin, srvToken, reg.ToJsonString()));
                        }
                    }
                    catch { }
                }

                // Sync scopes pull + Suite tb1 E2EE Vault Key resolution + push (mapping wireScope <-> localScope cleanly)
                var scopesRaw = NativeBridge.ConsumeString(NativeBridge.CloudListSyncScopesJson(srvOrigin, srvToken));
                if (string.IsNullOrWhiteSpace(scopesRaw)) return;
                try
                {
                    using var sdoc = JsonDocument.Parse(scopesRaw);
                    if (!sdoc.RootElement.TryGetProperty("scopes", out var scArr) || scArr.ValueKind != JsonValueKind.Array) return;
                    foreach (var sRow in scArr.EnumerateArray())
                    {
                        var wireScope = GetStr(sRow, "scope");
                        if (string.IsNullOrEmpty(wireScope)) continue;
                        if (!string.IsNullOrEmpty(serverId) && !includePersonalVault && wireScope == "personal") continue;

                        var localScope = string.IsNullOrEmpty(serverId) ? wireScope : $"server:{serverId}::{wireScope}";
                        var role = GetStr(sRow, "role", "member");
                        var epoch = sRow.TryGetProperty("epoch", out var epEl) && epEl.ValueKind == JsonValueKind.Number && epEl.TryGetInt64(out var epVal) ? epVal : 1L;
                        var horizon = sRow.TryGetProperty("horizon", out var hEl) && hEl.ValueKind == JsonValueKind.Number && hEl.TryGetInt64(out var hVal) ? hVal : 0L;
                        var stopped = sRow.TryGetProperty("stopped", out var stEl) && stEl.ValueKind == JsonValueKind.True;
                        scopes.Add(new CloudScopeRecord(localScope, role, epoch, horizon, stopped, wireScope, serverId, serverId is null ? null : srvOrigin));
                        if (stopped) continue;

                        var serverVersions = new Dictionary<string, long>(StringComparer.Ordinal);
                        var serverKeychainHasEnvelope = new HashSet<string>(StringComparer.Ordinal);
                        var scopeWraps = new List<(string RecId, long Rev, long Ver, string FieldsRaw)>();
                        var scopeKeychainEnvelopes = new List<(string Id, string Kind, string EnvelopeRaw)>();
                        string? cursor = null;
                        for (var pageIdx = 0; pageIdx < 20; pageIdx++)
                        {
                            var pullRaw = NativeBridge.ConsumeString(NativeBridge.CloudSyncPullJson(srvOrigin, srvToken, wireScope, cursor));
                            if (string.IsNullOrWhiteSpace(pullRaw)) break;
                            try
                            {
                                using var pdoc = JsonDocument.Parse(pullRaw);
                                var pr = pdoc.RootElement;
                                if (pr.TryGetProperty("records", out var recs) && recs.ValueKind == JsonValueKind.Array)
                                {
                                    foreach (var rec in recs.EnumerateArray())
                                    {
                                        var kind = GetStr(rec, "kind");
                                        var rid = GetStr(rec, "record_id");
                                        if (string.IsNullOrEmpty(kind) || string.IsNullOrEmpty(rid)) continue;
                                        var ver = rec.TryGetProperty("version", out var vEl) && vEl.ValueKind == JsonValueKind.Number && vEl.TryGetInt64(out var vl) ? vl : 0L;
                                        var rev = rec.TryGetProperty("revision", out var revEl) && revEl.ValueKind == JsonValueKind.Number && revEl.TryGetInt64(out var revL) ? revL : 0L;
                                        var recSyncKey = $"{kind}|{rid}";
                                        serverVersions[recSyncKey] = ver;
                                        var isLocallyPending = dirtySnapshot.ContainsKey(recSyncKey) || pendingDeletesSnapshot.ContainsKey(recSyncKey);
                                        var deleted = rec.TryGetProperty("deleted", out var delEl) && delEl.ValueKind == JsonValueKind.True;
                                        if (deleted)
                                        {
                                            if (isLocallyPending) continue;
                                            if (kind == "group") deletedGroupIds.Add(rid);
                                            else if (kind == "host") deletedHostIds.Add(rid);
                                            else if (kind == "keychain_item") deletedKeychainIds.Add(rid);
                                            else if (kind == "tunnel_rule") deletedTunnelIds.Add(rid);
                                            else if (kind == "snippet") deletedSnippetIds.Add(rid);
                                            else if (kind == "workspace") deletedWorkspaceIds.Add(rid);
                                            continue;
                                        }
                                        if (!rec.TryGetProperty("fields", out var fieldsEl) || fieldsEl.ValueKind != JsonValueKind.Object) continue;
                                        if (kind == "vault_key_wrap")
                                        {
                                            scopeWraps.Add((rid, rev, ver, fieldsEl.GetRawText()));
                                            continue;
                                        }
                                        if (kind == "keychain_item" && fieldsEl.TryGetProperty("secret_envelope", out var seCheck) && seCheck.ValueKind == JsonValueKind.Object)
                                        {
                                            serverKeychainHasEnvelope.Add(rid);
                                            if (!isLocallyPending)
                                                scopeKeychainEnvelopes.Add((rid, GetStr(fieldsEl, "kind", "password"), seCheck.GetRawText()));
                                        }
                                        if (isLocallyPending) continue;
                                        if (JsonNode.Parse(fieldsEl.GetRawText()) is not JsonObject obj) continue;
                                        obj["id"] = rid;
                                        obj["vault_id"] = localScope;
                                        if (kind == "group")
                                        {
                                            pulledGroups.Add(obj);
                                            pulledCount++;
                                        }
                                        else if (kind == "host")
                                        {
                                            pulledHosts.Add(obj);
                                            pulledCount++;
                                        }
                                        else if (kind == "keychain_item")
                                        {
                                            obj.Remove("secret_envelope");
                                            pulledKeychain.Add(obj);
                                            pulledCount++;
                                        }
                                        else if (kind == "tunnel_rule")
                                        {
                                            pulledTunnels.Add(obj);
                                            pulledCount++;
                                        }
                                        else if (kind == "snippet")
                                        {
                                            pulledSnippets.Add(obj);
                                            pulledCount++;
                                        }
                                        else if (kind == "workspace")
                                        {
                                            pulledWorkspaces.Add(obj);
                                            pulledCount++;
                                        }
                                    }
                                }
                                var hasMore = pr.TryGetProperty("has_more", out var hmEl) && hmEl.ValueKind == JsonValueKind.True;
                                string? nextCur = null;
                                if (pr.TryGetProperty("cursor", out var curEl) && curEl.ValueKind == JsonValueKind.String) nextCur = curEl.GetString();
                                else if (pr.TryGetProperty("next_cursor", out var ncEl) && ncEl.ValueKind == JsonValueKind.String) nextCur = ncEl.GetString();
                                if (!hasMore || string.IsNullOrWhiteSpace(nextCur) || nextCur == cursor) break;
                                cursor = nextCur;
                            }
                            catch { break; }
                        }

                        // Resolve Suite tb1 Vault Key (VK) for this scope & decrypt pulled Keychain secret_envelopes
                        var scopeRecipients = new List<(string KeyDeviceId, string DskPub, string DekPub)>();
                        var authorizedDskPubs = new HashSet<string>(StringComparer.Ordinal);
                        if (!string.IsNullOrEmpty(myDskPub)) authorizedDskPubs.Add(myDskPub);
                        var recipsRaw = NativeBridge.ConsumeString(NativeBridge.CloudListScopeRecipientsJson(srvOrigin, srvToken, wireScope));
                        if (!string.IsNullOrWhiteSpace(recipsRaw))
                        {
                            try
                            {
                                using var recipsDoc = JsonDocument.Parse(recipsRaw);
                                var rRoot = recipsDoc.RootElement;
                                if ((rRoot.TryGetProperty("recipients", out var rArr) || rRoot.TryGetProperty("devices", out rArr)) && rArr.ValueKind == JsonValueKind.Array)
                                {
                                    foreach (var recipEl in rArr.EnumerateArray())
                                    {
                                        var rkdid = GetStr(recipEl, "key_device_id");
                                        var rdsk = GetStr(recipEl, "dsk_public_key_b64");
                                        var rdek = GetStr(recipEl, "dek_public_key_b64");
                                        if (!string.IsNullOrEmpty(rdsk)) authorizedDskPubs.Add(rdsk);
                                        if (!string.IsNullOrEmpty(rkdid) && !string.IsNullOrEmpty(rdek))
                                            scopeRecipients.Add((rkdid, rdsk, rdek));
                                    }
                                }
                            }
                            catch { }
                        }

                        var vkAccount = $"vault-key:{srvOrigin}:{wireScope}";
                        string? activeVkB64 = null;
                        uint activeKeyVer = 1;
                        var savedVkRaw = GetVaultSecret("cloud", vkAccount);
                        if (!string.IsNullOrWhiteSpace(savedVkRaw))
                        {
                            try
                            {
                                using var vkDoc = JsonDocument.Parse(savedVkRaw);
                                var vkEl = vkDoc.RootElement;
                                var loadedVk = GetStr(vkEl, "vk_b64");
                                if (!string.IsNullOrEmpty(loadedVk))
                                {
                                    activeVkB64 = loadedVk;
                                    if (vkEl.TryGetProperty("kv", out var kvEl) && kvEl.ValueKind == JsonValueKind.Number && kvEl.TryGetUInt32(out var parsedKv) && parsedKv > 0)
                                        activeKeyVer = parsedKv;
                                }
                            }
                            catch { }
                        }

                        // Earliest revision wrap for this device wins canonically so all devices converge on one VK
                        scopeWraps.Sort((wa, wb) => wa.Rev.CompareTo(wb.Rev));
                        if (!string.IsNullOrEmpty(myDekSeed) && !string.IsNullOrEmpty(myKeyDeviceId))
                        {
                            foreach (var wrapRec in scopeWraps)
                            {
                                try
                                {
                                    using var wfDoc = JsonDocument.Parse(wrapRec.FieldsRaw);
                                    var wf = wfDoc.RootElement;
                                    var rDev = GetStr(wf, "recipient_key_device_id");
                                    var rDek = GetStr(wf, "recipient_dek_public_key_b64");
                                    var sDsk = GetStr(wf, "sender_dsk_public_key_b64");
                                    if (rDev != myKeyDeviceId || rDek != myDekPub || !authorizedDskPubs.Contains(sDsk)) continue;
                                    if (!wf.TryGetProperty("wrap", out var wObj) || wObj.ValueKind != JsonValueKind.Object) continue;
                                    var unwrapRaw = NativeBridge.ConsumeString(NativeBridge.CryptoUnwrapVaultKeyJson(
                                        wObj.GetRawText(), myDekSeed, sDsk, wireScope, srvOrigin));
                                    if (string.IsNullOrWhiteSpace(unwrapRaw)) continue;
                                    using var uwDoc = JsonDocument.Parse(unwrapRaw);
                                    var uw = uwDoc.RootElement;
                                    if (!uw.TryGetProperty("ok", out var uwOk) || uwOk.ValueKind != JsonValueKind.True) continue;
                                    var nextVk = GetStr(uw, "vk_b64");
                                    var nextKv = uw.TryGetProperty("kv", out var uwKv) && uwKv.ValueKind == JsonValueKind.Number && uwKv.TryGetUInt32(out var parsedUwKv) && parsedUwKv > 0 ? parsedUwKv : 1u;
                                    if (!string.IsNullOrEmpty(nextVk))
                                    {
                                        if (activeVkB64 != nextVk || activeKeyVer != nextKv)
                                        {
                                            activeVkB64 = nextVk;
                                            activeKeyVer = nextKv;
                                            var vkPersist = new JsonObject { ["vk_b64"] = nextVk, ["kv"] = nextKv };
                                            SetVaultSecret("cloud", vkAccount, vkPersist.ToJsonString());
                                        }
                                        break;
                                    }
                                }
                                catch { }
                            }
                        }

                        var canWrite = !string.Equals(role, "readonly", StringComparison.OrdinalIgnoreCase);
                        if (string.IsNullOrEmpty(activeVkB64) && scopeWraps.Count == 0 && canWrite)
                        {
                            var genVkRaw = NativeBridge.ConsumeString(NativeBridge.CryptoGenerateVaultKeyJson());
                            if (!string.IsNullOrWhiteSpace(genVkRaw))
                            {
                                try
                                {
                                    using var genDoc = JsonDocument.Parse(genVkRaw);
                                    var gr = genDoc.RootElement;
                                    if (gr.TryGetProperty("ok", out var gOk) && gOk.ValueKind == JsonValueKind.True)
                                    {
                                        var genVk = GetStr(gr, "vk_b64");
                                        var genKv = gr.TryGetProperty("kv", out var gKv) && gKv.ValueKind == JsonValueKind.Number && gKv.TryGetUInt32(out var parsedGenKv) && parsedGenKv > 0 ? parsedGenKv : 1u;
                                        if (!string.IsNullOrEmpty(genVk))
                                        {
                                            activeVkB64 = genVk;
                                            activeKeyVer = genKv;
                                            var vkPersist = new JsonObject { ["vk_b64"] = genVk, ["kv"] = genKv };
                                            SetVaultSecret("cloud", vkAccount, vkPersist.ToJsonString());
                                        }
                                    }
                                }
                                catch { }
                            }
                        }

                        if (!string.IsNullOrEmpty(activeVkB64))
                        {
                            foreach (var kcEnv in scopeKeychainEnvelopes)
                            {
                                var openRaw = NativeBridge.ConsumeString(NativeBridge.CryptoOpenKeychainSecretJson(
                                    activeVkB64, srvOrigin, wireScope, kcEnv.Id, kcEnv.Kind, kcEnv.EnvelopeRaw));
                                if (string.IsNullOrWhiteSpace(openRaw)) continue;
                                try
                                {
                                    using var openDoc = JsonDocument.Parse(openRaw);
                                    var orEl = openDoc.RootElement;
                                    if (orEl.TryGetProperty("ok", out var oOk) && oOk.ValueKind == JsonValueKind.True)
                                    {
                                        var decryptedSec = GetStr(orEl, "secret");
                                        if (!string.IsNullOrEmpty(decryptedSec))
                                        {
                                            SetVaultSecret("host-secrets", $"keychain:{kcEnv.Id}:secret", decryptedSec);
                                        }
                                    }
                                }
                                catch { }
                            }
                        }

                        if (!canWrite || string.IsNullOrWhiteSpace(dskSeedB64))
                            continue;

                        var changes = new JsonArray();

                        // Wrap VK for this device and every authorized active recipient missing an up-to-date wrap
                        if (!string.IsNullOrEmpty(activeVkB64) && !string.IsNullOrEmpty(myDskPub))
                        {
                            var wrapTargets = new List<(string KeyDeviceId, string DekPub)>();
                            var seenTargetDevs = new HashSet<string>(StringComparer.Ordinal);
                            if (!string.IsNullOrEmpty(myKeyDeviceId) && !string.IsNullOrEmpty(myDekPub))
                            {
                                wrapTargets.Add((myKeyDeviceId, myDekPub));
                                seenTargetDevs.Add(myKeyDeviceId);
                            }
                            foreach (var sr in scopeRecipients)
                            {
                                if (!seenTargetDevs.Contains(sr.KeyDeviceId))
                                {
                                    wrapTargets.Add((sr.KeyDeviceId, sr.DekPub));
                                    seenTargetDevs.Add(sr.KeyDeviceId);
                                }
                            }
                            var wrapsById = new Dictionary<string, (long Ver, string DekPub)>(StringComparer.Ordinal);
                            foreach (var wrapRec in scopeWraps)
                            {
                                try
                                {
                                    using var wfDoc = JsonDocument.Parse(wrapRec.FieldsRaw);
                                    wrapsById[wrapRec.RecId] = (wrapRec.Ver, GetStr(wfDoc.RootElement, "recipient_dek_public_key_b64"));
                                }
                                catch { }
                            }
                            foreach (var wrapTarget in wrapTargets)
                            {
                                var wrapRecId = $"vkw:{wrapTarget.KeyDeviceId}:kv{activeKeyVer}";
                                if (wrapsById.TryGetValue(wrapRecId, out var existingWrap) && existingWrap.DekPub == wrapTarget.DekPub)
                                    continue;
                                var wrappedRaw = NativeBridge.ConsumeString(NativeBridge.CryptoWrapVaultKeyJson(
                                    activeVkB64, activeKeyVer, wrapTarget.DekPub, dskSeedB64, wireScope, srvOrigin));
                                if (string.IsNullOrWhiteSpace(wrappedRaw)) continue;
                                try
                                {
                                    if (JsonNode.Parse(wrappedRaw) is JsonObject wResp
                                        && wResp["ok"]?.GetValue<bool>() == true
                                        && wResp["wrap"] is JsonObject wrapNode)
                                    {
                                        var wrapBaseVer = wrapsById.TryGetValue(wrapRecId, out var ew)
                                            ? ew.Ver
                                            : (serverVersions.TryGetValue($"vault_key_wrap|{wrapRecId}", out var svVer) ? svVer : 0L);
                                        changes.Add(new JsonObject
                                        {
                                            ["kind"] = "vault_key_wrap",
                                            ["record_id"] = wrapRecId,
                                            ["base_version"] = wrapBaseVer,
                                            ["op"] = "merge_patch",
                                            ["patch"] = new JsonObject
                                            {
                                                ["recipient_key_device_id"] = wrapTarget.KeyDeviceId,
                                                ["recipient_dek_public_key_b64"] = wrapTarget.DekPub,
                                                ["sender_dsk_public_key_b64"] = myDskPub,
                                                ["wrap"] = wrapNode.DeepClone(),
                                            },
                                        });
                                    }
                                }
                                catch { }
                            }
                        }
                        // Push local deletions for this scope
                        foreach (var pd in pendingDeletesSnapshot)
                        {
                            if (pd.Value.Scope != localScope) continue;
                            var sepIdx = pd.Key.IndexOf('|');
                            if (sepIdx <= 0) continue;
                            var delKind = pd.Key[..sepIdx];
                            var delRid = pd.Key[(sepIdx + 1)..];
                            if (!serverVersions.TryGetValue(pd.Key, out var delBaseVer) || delBaseVer <= 0)
                            {
                                appliedDeleteKeys.Add(pd.Key);
                                continue;
                            }
                            changes.Add(new JsonObject
                            {
                                ["kind"] = delKind,
                                ["record_id"] = delRid,
                                ["base_version"] = delBaseVer,
                                ["op"] = "delete",
                            });
                        }

                        foreach (var gn in localGroups)
                        {
                            if (gn is not JsonObject g) continue;
                            var gv = g["vault_id"]?.GetValue<string>();
                            if ((string.IsNullOrWhiteSpace(gv) ? "personal" : gv) != localScope) continue;
                            var gid = g["id"]?.GetValue<string>() ?? "";
                            if (string.IsNullOrEmpty(gid) || deletedGroupIds.Contains(gid)) continue;
                            var gSyncKey = $"group|{gid}";
                            if (!dirtySnapshot.ContainsKey(gSyncKey) && serverVersions.ContainsKey(gSyncKey)) continue;
                            var patch = g.DeepClone() as JsonObject;
                            if (patch is null) continue;
                            patch.Remove("id");
                            patch["vault_id"] = wireScope;
                            serverVersions.TryGetValue(gSyncKey, out var baseVer);
                            changes.Add(new JsonObject
                            {
                                ["kind"] = "group",
                                ["record_id"] = gid,
                                ["base_version"] = baseVer,
                                ["op"] = "merge_patch",
                                ["patch"] = patch,
                            });
                        }
                        foreach (var hn in localHosts)
                        {
                            if (hn is not JsonObject h) continue;
                            if (string.Equals(h["protocol"]?.GetValue<string>(), "local_pty", StringComparison.OrdinalIgnoreCase)) continue;
                            var hv = h["vault_id"]?.GetValue<string>();
                            if ((string.IsNullOrWhiteSpace(hv) ? "personal" : hv) != localScope) continue;
                            var hid = h["id"]?.GetValue<string>() ?? "";
                            if (string.IsNullOrEmpty(hid) || deletedHostIds.Contains(hid)) continue;
                            var hSyncKey = $"host|{hid}";
                            if (!dirtySnapshot.ContainsKey(hSyncKey) && serverVersions.ContainsKey(hSyncKey)) continue;
                            var patch = h.DeepClone() as JsonObject;
                            if (patch is null) continue;
                            patch.Remove("id");
                            patch["vault_id"] = wireScope;
                            patch.Remove("pre_connect_hook");
                            patch.Remove("post_disconnect_hook");
                            serverVersions.TryGetValue(hSyncKey, out var baseVer);
                            changes.Add(new JsonObject
                            {
                                ["kind"] = "host",
                                ["record_id"] = hid,
                                ["base_version"] = baseVer,
                                ["op"] = "merge_patch",
                                ["patch"] = patch,
                            });
                        }
                        foreach (var kn in localKeychain)
                        {
                            if (kn is not JsonObject k) continue;
                            var kv = k["vault_id"]?.GetValue<string>();
                            if ((string.IsNullOrWhiteSpace(kv) ? "personal" : kv) != localScope) continue;
                            var kid = k["id"]?.GetValue<string>() ?? "";
                            if (string.IsNullOrEmpty(kid) || deletedKeychainIds.Contains(kid)) continue;
                            var kSyncKey = $"keychain_item|{kid}";
                            var localKcSec = !string.IsNullOrEmpty(activeVkB64) ? GetKeychainSecret(kid) : null;
                            var needsSecretBackfill = !serverKeychainHasEnvelope.Contains(kid) && !string.IsNullOrEmpty(localKcSec);
                            if (!dirtySnapshot.ContainsKey(kSyncKey) && serverVersions.ContainsKey(kSyncKey) && !needsSecretBackfill) continue;
                            var patch = k.DeepClone() as JsonObject;
                            if (patch is null) continue;
                            patch.Remove("id");
                            patch.Remove("local_secret_handle");
                            patch.Remove("secret_envelope");
                            patch["vault_id"] = wireScope;
                            if (!string.IsNullOrEmpty(activeVkB64) && !string.IsNullOrEmpty(localKcSec))
                            {
                                var kcKindStr = k["kind"]?.GetValue<string>() ?? "password";
                                var sealedRaw = NativeBridge.ConsumeString(NativeBridge.CryptoSealKeychainSecretJson(
                                    activeVkB64, activeKeyVer, srvOrigin, wireScope, kid, kcKindStr, localKcSec));
                                if (!string.IsNullOrWhiteSpace(sealedRaw))
                                {
                                    try
                                    {
                                        if (JsonNode.Parse(sealedRaw) is JsonObject sealResp
                                            && sealResp["ok"]?.GetValue<bool>() == true
                                            && sealResp["secret_envelope"] is JsonObject envNode)
                                        {
                                            patch["secret_envelope"] = envNode.DeepClone();
                                        }
                                    }
                                    catch { }
                                }
                            }
                            serverVersions.TryGetValue(kSyncKey, out var baseVer);
                            changes.Add(new JsonObject
                            {
                                ["kind"] = "keychain_item",
                                ["record_id"] = kid,
                                ["base_version"] = baseVer,
                                ["op"] = "merge_patch",
                                ["patch"] = patch,
                            });
                        }
                        foreach (var tn in localTunnels)
                        {
                            if (tn is not JsonObject t) continue;
                            var tv = t["vault_id"]?.GetValue<string>();
                            if ((string.IsNullOrWhiteSpace(tv) ? "personal" : tv) != localScope) continue;
                            var tid = t["id"]?.GetValue<string>() ?? "";
                            if (string.IsNullOrEmpty(tid) || deletedTunnelIds.Contains(tid)) continue;
                            var tSyncKey = $"tunnel_rule|{tid}";
                            if (!dirtySnapshot.ContainsKey(tSyncKey) && serverVersions.ContainsKey(tSyncKey)) continue;
                            var patch = t.DeepClone() as JsonObject;
                            if (patch is null) continue;
                            patch.Remove("id");
                            patch["vault_id"] = wireScope;
                            serverVersions.TryGetValue(tSyncKey, out var baseVer);
                            changes.Add(new JsonObject
                            {
                                ["kind"] = "tunnel_rule",
                                ["record_id"] = tid,
                                ["base_version"] = baseVer,
                                ["op"] = "merge_patch",
                                ["patch"] = patch,
                            });
                        }
                        foreach (var sn in localSnippets)
                        {
                            if (sn is not JsonObject s) continue;
                            var sv = s["vault_id"]?.GetValue<string>();
                            if ((string.IsNullOrWhiteSpace(sv) ? "personal" : sv) != localScope) continue;
                            var sidRec = s["id"]?.GetValue<string>() ?? "";
                            if (string.IsNullOrEmpty(sidRec) || deletedSnippetIds.Contains(sidRec)) continue;
                            var sSyncKey = $"snippet|{sidRec}";
                            if (!dirtySnapshot.ContainsKey(sSyncKey) && serverVersions.ContainsKey(sSyncKey)) continue;
                            var patch = s.DeepClone() as JsonObject;
                            if (patch is null) continue;
                            patch.Remove("id");
                            patch["vault_id"] = wireScope;
                            serverVersions.TryGetValue(sSyncKey, out var baseVer);
                            changes.Add(new JsonObject
                            {
                                ["kind"] = "snippet",
                                ["record_id"] = sidRec,
                                ["base_version"] = baseVer,
                                ["op"] = "merge_patch",
                                ["patch"] = patch,
                            });
                        }
                        foreach (var wn in localWorkspaces)
                        {
                            if (wn is not JsonObject w) continue;
                            var wv = w["vault_id"]?.GetValue<string>();
                            if ((string.IsNullOrWhiteSpace(wv) ? "personal" : wv) != localScope) continue;
                            var wid = w["id"]?.GetValue<string>() ?? "";
                            if (string.IsNullOrEmpty(wid) || deletedWorkspaceIds.Contains(wid)) continue;
                            var wSyncKey = $"workspace|{wid}";
                            if (!dirtySnapshot.ContainsKey(wSyncKey) && serverVersions.ContainsKey(wSyncKey)) continue;
                            var patch = w.DeepClone() as JsonObject;
                            if (patch is null) continue;
                            patch.Remove("id");
                            patch["vault_id"] = wireScope;
                            serverVersions.TryGetValue(wSyncKey, out var baseVer);
                            changes.Add(new JsonObject
                            {
                                ["kind"] = "workspace",
                                ["record_id"] = wid,
                                ["base_version"] = baseVer,
                                ["op"] = "merge_patch",
                                ["patch"] = patch,
                            });
                        }

                        if (changes.Count > 0)
                        {
                            var batchToPush = changes;
                            for (var attempt = 0; attempt < 2 && batchToPush.Count > 0; attempt++)
                            {
                                var pushBody = new JsonObject { ["epoch"] = epoch, ["changes"] = batchToPush };
                                var pushRaw = NativeBridge.ConsumeString(NativeBridge.CloudSyncPushJson(srvOrigin, srvToken, dskSeedB64, wireScope, pushBody.ToJsonString()));
                                var retryBatch = new JsonArray();
                                if (!string.IsNullOrWhiteSpace(pushRaw))
                                {
                                    try
                                    {
                                        var byKey = new Dictionary<string, JsonObject>(StringComparer.Ordinal);
                                        foreach (var chNode in batchToPush)
                                        {
                                            if (chNode is JsonObject co)
                                                byKey[$"{co["kind"]?.GetValue<string>()}|{co["record_id"]?.GetValue<string>()}"] = co;
                                        }
                                        using var pushDoc = JsonDocument.Parse(pushRaw);
                                        if (pushDoc.RootElement.TryGetProperty("results", out var resArr) && resArr.ValueKind == JsonValueKind.Array)
                                        {
                                            foreach (var rr in resArr.EnumerateArray())
                                            {
                                                var rStatus = GetStr(rr, "status");
                                                var rKind = GetStr(rr, "kind");
                                                var rRid = GetStr(rr, "record_id");
                                                var rKey = $"{rKind}|{rRid}";
                                                if (rStatus == "applied")
                                                {
                                                    pushedCount++;
                                                    if (byKey.TryGetValue(rKey, out var appliedCh) && appliedCh["op"]?.GetValue<string>() == "delete")
                                                        appliedDeleteKeys.Add(rKey);
                                                    else
                                                        appliedPushKeys.Add(rKey);
                                                }
                                                else if (rStatus == "conflict"
                                                    && attempt == 0
                                                    && byKey.TryGetValue(rKey, out var confCh)
                                                    && rr.TryGetProperty("current", out var curObj)
                                                    && curObj.ValueKind == JsonValueKind.Object
                                                    && curObj.TryGetProperty("version", out var cvEl)
                                                    && cvEl.ValueKind == JsonValueKind.Number
                                                    && cvEl.TryGetInt64(out var curVer))
                                                {
                                                    if (confCh.DeepClone() is JsonObject retryCh)
                                                    {
                                                        retryCh["base_version"] = curVer;
                                                        retryBatch.Add(retryCh);
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    catch { }
                                }
                                batchToPush = retryBatch;
                            }
                        }
                    }
                }
                catch { }
            }

            var meCheck = ParseMe(NativeBridge.ConsumeString(NativeBridge.CloudGetMeJson(origin, token)));

            // If 1-hour access token expired, transparently rotate the 30-day refresh_token and retry!
            if (!meCheck.ok && meCheck.authExpired && !string.IsNullOrWhiteSpace(refreshTok))
            {
                var refRaw = NativeBridge.ConsumeString(NativeBridge.OAuthRefreshJson(origin, "termbase-windows", refreshTok));
                if (!string.IsNullOrWhiteSpace(refRaw))
                {
                    try
                    {
                        using var rdoc = JsonDocument.Parse(refRaw);
                        var rr = rdoc.RootElement;
                        if (rr.TryGetProperty("access_token", out var atEl) && atEl.ValueKind == JsonValueKind.String)
                        {
                            var nextAccess = atEl.GetString();
                            var nextRefresh = rr.TryGetProperty("refresh_token", out var rtEl) && rtEl.ValueKind == JsonValueKind.String
                                ? rtEl.GetString()
                                : null;
                            if (!string.IsNullOrWhiteSpace(nextAccess))
                            {
                                token = nextAccess;
                                rotatedAccess = nextAccess;
                                rotatedRefresh = nextRefresh;
                                meCheck = ParseMe(NativeBridge.ConsumeString(NativeBridge.CloudGetMeJson(origin, token)));
                            }
                        }
                    }
                    catch { }
                }
            }

            if (!meCheck.ok)
            {
                return (ok: false, authExpired: meCheck.authExpired, error: meCheck.err, rotatedAccess, rotatedRefresh, email, displayName, orgs, teams, invites, scopes, linkedServers, pulledGroups, pulledHosts, pulledKeychain, pulledTunnels, pulledSnippets, pulledWorkspaces, deletedGroupIds, deletedHostIds, deletedKeychainIds, deletedTunnelIds, deletedSnippetIds, deletedWorkspaceIds, appliedPushKeys, appliedDeleteKeys, pulledCount, pushedCount);
            }
            email = meCheck.email;
            displayName = meCheck.displayName;

            // 1. Sync Primary Server (Personal Vault + Orgs + Teams + Invitations)
            SyncServerWorkspace(origin, token, null, null, true);

            // 2. Fetch account-synced self-hosted servers from Primary, probe reachability, and reconcile each!
            var lsRaw = NativeBridge.ConsumeString(NativeBridge.CloudListLinkedServersJson(origin, token));
            if (!string.IsNullOrWhiteSpace(lsRaw))
            {
                try
                {
                    using var lsDoc = JsonDocument.Parse(lsRaw);
                    if (lsDoc.RootElement.TryGetProperty("linked_servers", out var lsArr) && lsArr.ValueKind == JsonValueKind.Array)
                    {
                        foreach (var row in lsArr.EnumerateArray())
                        {
                            var sid = GetStr(row, "id");
                            var sOrigin = GetStr(row, "origin");
                            if (string.IsNullOrEmpty(sid) || string.IsNullOrEmpty(sOrigin)) continue;
                            var sLabel = GetStr(row, "label", Uri.TryCreate(sOrigin, UriKind.Absolute, out var su) ? su.Host : sOrigin);
                            var incPv = row.TryGetProperty("include_personal_vault", out var ipvEl) && ipvEl.ValueKind == JsonValueKind.True;

                            // Probe reachability (4s fast timeout for private/VPN/LAN detection)
                            var reachable = false;
                            var isPrivate = true;
                            var statusLabel = "Private / Unreachable";
                            string? detail = null;
                            var probeRaw = NativeBridge.ConsumeString(NativeBridge.CloudProbeServerJson(sOrigin));
                            if (!string.IsNullOrWhiteSpace(probeRaw))
                            {
                                try
                                {
                                    using var prDoc = JsonDocument.Parse(probeRaw);
                                    var pr = prDoc.RootElement;
                                    reachable = pr.TryGetProperty("reachable", out var rEl) && rEl.ValueKind == JsonValueKind.True;
                                    isPrivate = pr.TryGetProperty("is_private_or_unreachable", out var pEl) ? pEl.ValueKind == JsonValueKind.True : !reachable;
                                    statusLabel = GetStr(pr, "status_label", reachable ? "Online" : "Private / Unreachable");
                                    detail = pr.TryGetProperty("detail", out var dEl) && dEl.ValueKind == JsonValueKind.String ? dEl.GetString() : null;
                                }
                                catch { }
                            }

                            var lsAccessKey = $"linked:{sid}:access-token";
                            var lsRefreshKey = $"linked:{sid}:refresh-token";
                            var lsTok = GetVaultSecret("cloud", lsAccessKey);
                            var lsRef = GetVaultSecret("cloud", lsRefreshKey);

                            if (!reachable)
                            {
                                linkedServers.Add(new LinkedServerRecord(sid, sOrigin, sLabel, incPv, false, isPrivate, statusLabel, detail, !string.IsNullOrWhiteSpace(lsTok), null, false));
                                continue;
                            }
                            if (string.IsNullOrWhiteSpace(lsTok))
                            {
                                linkedServers.Add(new LinkedServerRecord(sid, sOrigin, sLabel, incPv, true, false, "Sign in required", null, false, null, false));
                                continue;
                            }

                            var lsMe = ParseMe(NativeBridge.ConsumeString(NativeBridge.CloudGetMeJson(sOrigin, lsTok)));
                            if (!lsMe.ok && lsMe.authExpired && !string.IsNullOrWhiteSpace(lsRef))
                            {
                                var refRaw = NativeBridge.ConsumeString(NativeBridge.OAuthRefreshJson(sOrigin, "termbase-windows", lsRef));
                                if (!string.IsNullOrWhiteSpace(refRaw))
                                {
                                    try
                                    {
                                        using var rdoc = JsonDocument.Parse(refRaw);
                                        var rr = rdoc.RootElement;
                                        if (rr.TryGetProperty("access_token", out var atEl) && atEl.ValueKind == JsonValueKind.String)
                                        {
                                            var na = atEl.GetString();
                                            var nr = rr.TryGetProperty("refresh_token", out var rtEl) && rtEl.ValueKind == JsonValueKind.String ? rtEl.GetString() : null;
                                            if (!string.IsNullOrWhiteSpace(na))
                                            {
                                                lsTok = na;
                                                SetVaultSecret("cloud", lsAccessKey, na);
                                                if (!string.IsNullOrWhiteSpace(nr)) SetVaultSecret("cloud", lsRefreshKey, nr);
                                                lsMe = ParseMe(NativeBridge.ConsumeString(NativeBridge.CloudGetMeJson(sOrigin, lsTok)));
                                            }
                                        }
                                    }
                                    catch { }
                                }
                            }

                            if (!lsMe.ok)
                            {
                                linkedServers.Add(new LinkedServerRecord(sid, sOrigin, sLabel, incPv, true, false, lsMe.authExpired ? "Session expired" : "Auth error", lsMe.err, false, null, lsMe.authExpired));
                                continue;
                            }

                            linkedServers.Add(new LinkedServerRecord(sid, sOrigin, sLabel, incPv, true, false, "Online", null, true, lsMe.email, false));
                            SyncServerWorkspace(sOrigin, lsTok, sid, sLabel, incPv);
                        }
                    }
                }
                catch { }
            }

            return (ok: true, authExpired: false, error: "", rotatedAccess, rotatedRefresh, email, displayName, orgs, teams, invites, scopes, linkedServers, pulledGroups, pulledHosts, pulledKeychain, pulledTunnels, pulledSnippets, pulledWorkspaces, deletedGroupIds, deletedHostIds, deletedKeychainIds, deletedTunnelIds, deletedSnippetIds, deletedWorkspaceIds, appliedPushKeys, appliedDeleteKeys, pulledCount, pushedCount);
        });

        try
        {
            if (!string.IsNullOrWhiteSpace(result.rotatedAccess))
            {
                _accessToken = result.rotatedAccess;
                SetVaultSecret("cloud", "oauth-access-token", result.rotatedAccess);
            }
            if (!string.IsNullOrWhiteSpace(result.rotatedRefresh))
            {
                _refreshToken = result.rotatedRefresh;
                SetVaultSecret("cloud", "oauth-refresh-token", result.rotatedRefresh);
            }

            if (result.ok)
            {
                // Clear dirty/delete markers ONLY for records not edited again while sync was in flight!
                var dirtyStateChanged = false;
                foreach (var ak in result.appliedPushKeys)
                {
                    if (_dirtySyncKeys.TryGetValue(ak, out var curG) && dirtySnapshot.TryGetValue(ak, out var snapG) && curG == snapG)
                    {
                        _dirtySyncKeys.Remove(ak);
                        dirtyStateChanged = true;
                    }
                }
                foreach (var dk in result.appliedDeleteKeys)
                {
                    if (_pendingDeleteKeys.TryGetValue(dk, out var curD) && pendingDeletesSnapshot.TryGetValue(dk, out var snapD) && curD.Gen == snapD.Gen)
                    {
                        _pendingDeleteKeys.Remove(dk);
                        dirtyStateChanged = true;
                    }
                }
                if (dirtyStateChanged) SaveSyncDirtyState();

                _cachedAccountEmail = result.email;
                if (!string.IsNullOrWhiteSpace(result.displayName))
                    _cachedAccountDisplayName = result.displayName;
                var unreachableIds = result.linkedServers.Where(s => !s.Reachable).Select(s => s.Id).ToHashSet(StringComparer.Ordinal);
                var retainedOrgs = _orgs.Where(o => o.ServerId is not null && unreachableIds.Contains(o.ServerId)).ToList();
                var retainedTeams = _teams.Where(t => t.ServerId is not null && unreachableIds.Contains(t.ServerId)).ToList();
                _orgs.Clear(); _orgs.AddRange(result.orgs); _orgs.AddRange(retainedOrgs);
                _teams.Clear(); _teams.AddRange(result.teams); _teams.AddRange(retainedTeams);
                _invitations.Clear(); _invitations.AddRange(result.invites);
                _syncScopes.Clear(); _syncScopes.AddRange(result.scopes);
                _linkedServers.Clear(); _linkedServers.AddRange(result.linkedServers);
                if (_selectedOrgId is null && _orgs.Count > 0) _selectedOrgId = _orgs[0].Id;

                // Merge pulled Personal / Org / Team vault records into local vault.json
                // NEVER overwrite any record that is locally dirty, pending delete, or just pushed!
                if (result.pulledGroups.Count > 0 || result.pulledHosts.Count > 0 || result.pulledKeychain.Count > 0
                    || result.pulledTunnels.Count > 0 || result.pulledSnippets.Count > 0 || result.pulledWorkspaces.Count > 0
                    || result.deletedGroupIds.Count > 0 || result.deletedHostIds.Count > 0 || result.deletedKeychainIds.Count > 0
                    || result.deletedTunnelIds.Count > 0 || result.deletedSnippetIds.Count > 0 || result.deletedWorkspaceIds.Count > 0)
                {
                    var vaultObj = LoadOrCreateVaultObject();
                    var gArr = vaultObj["groups"] as JsonArray ?? new JsonArray();
                    var hArr = vaultObj["hosts"] as JsonArray ?? new JsonArray();
                    var kArr = vaultObj["keychain_items"] as JsonArray ?? new JsonArray();
                    var tArr = vaultObj["tunnels"] as JsonArray ?? new JsonArray();
                    var sArr = vaultObj["snippets"] as JsonArray ?? new JsonArray();
                    var wArr = vaultObj["workspaces"] as JsonArray ?? new JsonArray();
                    vaultObj["groups"] = gArr;
                    vaultObj["hosts"] = hArr;
                    vaultObj["keychain_items"] = kArr;
                    vaultObj["tunnels"] = tArr;
                    vaultObj["snippets"] = sArr;
                    vaultObj["workspaces"] = wArr;

                    bool IsLocallyProtected(string syncKind, string id)
                    {
                        var sk = $"{syncKind}|{id}";
                        return _dirtySyncKeys.ContainsKey(sk)
                            || _pendingDeleteKeys.ContainsKey(sk)
                            || result.appliedPushKeys.Contains(sk);
                    }
                    void ApplyDeletions(string syncKind, JsonArray arr, HashSet<string> ids)
                    {
                        for (var i = arr.Count - 1; i >= 0; i--)
                        {
                            var rid = arr[i]?["id"]?.GetValue<string>() ?? "";
                            if (ids.Contains(rid) && !IsLocallyProtected(syncKind, rid)) arr.RemoveAt(i);
                        }
                    }
                    void ApplyUpserts(string syncKind, JsonArray arr, List<JsonObject> pulled)
                    {
                        foreach (var rec in pulled)
                        {
                            var rid = rec["id"]?.GetValue<string>() ?? "";
                            if (string.IsNullOrEmpty(rid) || IsLocallyProtected(syncKind, rid)) continue;
                            var replaced = false;
                            for (var i = 0; i < arr.Count; i++)
                            {
                                if (arr[i]?["id"]?.GetValue<string>() == rid) { arr[i] = rec; replaced = true; break; }
                            }
                            if (!replaced) arr.Add(rec);
                        }
                    }

                    ApplyDeletions("group", gArr, result.deletedGroupIds);
                    for (var i = hArr.Count - 1; i >= 0; i--)
                    {
                        var hid = hArr[i]?["id"]?.GetValue<string>() ?? "";
                        var proto = hArr[i]?["protocol"]?.GetValue<string>() ?? "";
                        if (!string.Equals(proto, "local_pty", StringComparison.OrdinalIgnoreCase)
                            && result.deletedHostIds.Contains(hid)
                            && !IsLocallyProtected("host", hid))
                            hArr.RemoveAt(i);
                    }
                    ApplyDeletions("keychain_item", kArr, result.deletedKeychainIds);
                    ApplyDeletions("tunnel_rule", tArr, result.deletedTunnelIds);
                    ApplyDeletions("snippet", sArr, result.deletedSnippetIds);
                    ApplyDeletions("workspace", wArr, result.deletedWorkspaceIds);

                    ApplyUpserts("group", gArr, result.pulledGroups);
                    ApplyUpserts("host", hArr, result.pulledHosts);
                    ApplyUpserts("keychain_item", kArr, result.pulledKeychain);
                    ApplyUpserts("tunnel_rule", tArr, result.pulledTunnels);
                    ApplyUpserts("snippet", sArr, result.pulledSnippets);
                    ApplyUpserts("workspace", wArr, result.pulledWorkspaces);

                    var normalized = NormalizeVaultDocument(vaultObj);
                    _ = NativeBridge.ConsumeString(NativeBridge.StorageSaveJson(null, normalized.ToJsonString()));
                    LoadVaultHosts();
                }

                _syncState = "synced";
                _syncErrorMessage = "";
                _lastSyncSummary = $"Synced · {_orgs.Count} org(s) · ↑{result.pushedCount} ↓{result.pulledCount}";
                SavePersistedCloudCache();
                RefreshAccountCardChrome();
                RebuildVaultSelector();
                RebuildSidebarNavigation();
                RebuildSidebarHostList();
                // NEVER tear down an open live SSH / RDP terminal tab on background sync!
                if (_activeTabId is null) RenderActiveWorkspace();
                if (interactive) ShowToast(_lastSyncSummary);
            }
            else
            {
                if (result.authExpired)
                {
                    _syncState = "expired";
                    _syncErrorMessage = "Your sign-in session expired. Sign in again to resume encrypted sync.";
                }
                else
                {
                    _syncState = "error";
                    _syncErrorMessage = string.IsNullOrWhiteSpace(result.error) ? "Unable to reach TermBase Cloud." : result.error;
                }
                RefreshAccountCardChrome();
                if (interactive)
                {
                    ShowToast(result.authExpired ? "Session expired — sign in again to resume sync" : $"Sync failed: {_syncErrorMessage}");
                    if (result.authExpired) await ShowAccountModalAsync();
                }
            }
        }
        finally
        {
            _syncInFlight = false;
            if (result.ok && _localEditGen > editGenSnapshot && !string.IsNullOrWhiteSpace(_accessToken))
            {
                _ = RefreshCloudWorkspaceAsync(interactive: false);
            }
        }
    }

    // ─── Live Port Forwarding Tunnels (tb_tunnel_start / stats / free) ─────────
    private void OnTunnelPollTick(object? sender, object e)
    {
        if (_activeTunnels.Count == 0) return;
        foreach (var rt in _activeTunnels.Values.ToList())
        {
            if (rt.Handle == nint.Zero) continue;
            var raw = NativeBridge.ConsumeString(NativeBridge.TunnelStatsJson(rt.Handle));
            if (string.IsNullOrWhiteSpace(raw)) continue;
            try
            {
                using var doc = JsonDocument.Parse(raw);
                var r = doc.RootElement;
                if ((r.TryGetProperty("bytes_rx", out var rx) || r.TryGetProperty("rx_bytes", out rx)) && rx.ValueKind == JsonValueKind.Number && rx.TryGetUInt64(out var rxVal)) rt.RxBytes = rxVal;
                if ((r.TryGetProperty("bytes_tx", out var tx) || r.TryGetProperty("tx_bytes", out tx)) && tx.ValueKind == JsonValueKind.Number && tx.TryGetUInt64(out var txVal)) rt.TxBytes = txVal;
                if (r.TryGetProperty("active_connections", out var ac) && ac.ValueKind == JsonValueKind.Number && ac.TryGetUInt64(out var acVal)) rt.ActiveConnections = acVal;
                if ((r.TryGetProperty("error", out var le) || r.TryGetProperty("last_error", out le)) && le.ValueKind == JsonValueKind.String) rt.LastError = le.GetString();
            }
            catch { }
        }
        if (_activeTabId is null && _currentSection == "Port Forwarding")
        {
            RenderSection();
        }
    }

    private void ToggleTunnelStartStop(JsonElement rule)
    {
        var rid = GetStr(rule, "id");
        if (_activeTunnels.Remove(rid, out var existing))
        {
            if (existing.Handle != nint.Zero) NativeBridge.TunnelFree(existing.Handle);
            RebuildSidebarNavigation();
            RenderSection();
            ShowToast($"Stopped tunnel '{GetStr(rule, "label")}'");
            return;
        }

        var hid = GetStr(rule, "host_id");
        var host = _hosts.FirstOrDefault(h => GetStr(h, "id") == hid);
        if (host.ValueKind != JsonValueKind.Object)
        {
            ShowToast("Select a valid SSH bastion host for this tunnel first.");
            return;
        }
        var hAddr = GetStr(host, "address");
        var hPort = (ushort)GetInt(host, "port", 22);
        var hUser = GetStr(host, "username", Environment.UserName);
        var pw = ResolveHostPassword(hid);
        var pem = ResolveHostKeyPem(hid);

        var dir = GetStr(rule, "direction", "local").ToLowerInvariant();
        var isDyn = dir is "dynamic" or "dynamic_socks5";
        var bind = $"{GetStr(rule, "bind_address", "127.0.0.1")}:{GetInt(rule, "bind_port", 5433)}";
        var targetHost = isDyn ? null : GetStr(rule, "target_host", "127.0.0.1");
        var targetPort = isDyn ? (ushort)0 : (ushort)GetInt(rule, "target_port", 5432);

        var handle = NativeBridge.TunnelStart(hAddr, hPort, hUser, pw, pem, bind, targetHost, targetPort);
        if (handle == nint.Zero)
        {
            ShowToast("Failed to start tunnel listener.");
            return;
        }
        _activeTunnels[rid] = new ActiveTunnelRuntime { RuleId = rid, Handle = handle };
        RebuildSidebarNavigation();
        RenderSection();
        ShowToast($"Started tunnel '{GetStr(rule, "label")}' on {bind}");
    }

    // ─── Main Section Renderer ─────────────────────────────────────────────────
    private void RenderSection()
    {
        if (_activeTabId is not null) return;
        var isSftp = _currentSection == "SFTP";
        SectionToolbarBorder.Visibility = isSftp ? Visibility.Collapsed : Visibility.Visible;
        MainScrollViewer.Visibility = isSftp ? Visibility.Collapsed : Visibility.Visible;
        SftpDualPaneHost.Visibility = isSftp ? Visibility.Visible : Visibility.Collapsed;

        if (isSftp)
        {
            SftpDualPaneHost.Children.Clear();
            SftpDualPaneHost.Children.Add(BuildDualPaneSftpView(null));
            return;
        }

        MainContentPanel.Children.Clear();
        switch (_currentSection)
        {
            case "Hosts": RenderHostsSection(); break;
            case "Keychain": RenderKeychainSection(); break;
            case "Port Forwarding": RenderTunnelsSection(); break;
            case "Snippets": RenderSnippetsSection(); break;
            case "Workspaces": RenderWorkspacesSection(); break;
            case "Known Hosts": RenderKnownHostsSection(); break;
            case "Org & Team Vaults": RenderOrgsAndTeamsSection(); break;
            default: RenderHostsSection(); break;
        }
    }

    // ─── Section: Hosts & Groups (Card Grid / List + Breadcrumbs + Drag/Drop) ──
    private void RenderHostsSection()
    {
        var p = CurrentPalette;
        var q = SearchBox.Text?.Trim().ToLowerInvariant() ?? "";
        var searching = !string.IsNullOrEmpty(q);

        // Breadcrumbs when inside a group
        if (!string.IsNullOrEmpty(_activeGroupId) && !searching)
        {
            var crumbs = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 6, Margin = new Thickness(0, 0, 0, 6) };
            var allBtn = new Button { Content = "← All Hosts", Background = PureNeutralTokens.Brush(p.Zebra), Foreground = PureNeutralTokens.Brush(p.BrandEmerald), AllowDrop = true };
            allBtn.Click += (_, _) => { _activeGroupId = null; RenderSection(); };
            WireDropTarget(allBtn, null);
            crumbs.Children.Add(allBtn);

            var activeGrp = _groups.FirstOrDefault(g => GetStr(g, "id") == _activeGroupId);
            if (activeGrp.ValueKind == JsonValueKind.Object)
            {
                crumbs.Children.Add(new TextBlock { Text = $"/  {GetStr(activeGrp, "name")}", Foreground = PureNeutralTokens.Brush(p.Text), FontWeight = Microsoft.UI.Text.FontWeights.SemiBold, VerticalAlignment = VerticalAlignment.Center });
                var editGrpBtn = new Button { Content = "Edit Folder", FontSize = 11, Padding = new Thickness(8, 3, 8, 3) };
                editGrpBtn.Click += async (_, _) => await ShowGroupEditorDialogAsync(activeGrp);
                crumbs.Children.Add(editGrpBtn);
            }
            MainContentPanel.Children.Add(crumbs);
        }

        // Groups (supports canonical tb-core `parent_group_id` + legacy `parent_id`)
        var visibleGroups = _groups.Where(g => MatchesActiveVault(g) && (searching
            ? GetStr(g, "name").Contains(q, StringComparison.OrdinalIgnoreCase)
            : string.Equals(GetStr(g, "parent_group_id", GetStr(g, "parent_id")), _activeGroupId ?? "", StringComparison.Ordinal))).ToList();

        if (visibleGroups.Count > 0)
        {
            MainContentPanel.Children.Add(MakeSectionLabel($"GROUPS  {visibleGroups.Count}"));
            var availGrpW = MainWorkspaceGrid.ActualWidth > 0 ? MainWorkspaceGrid.ActualWidth : 1032;
            var grpCols = Math.Clamp((int)Math.Floor((availGrpW + 10) / 315.0), 1, 4);
            var grpGrid = new Grid { ColumnSpacing = 10, RowSpacing = 10 };
            for (var c = 0; c < grpCols; c++) grpGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            var grpRows = (visibleGroups.Count + grpCols - 1) / grpCols;
            for (var r = 0; r < grpRows; r++) grpGrid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
            for (var idx = 0; idx < visibleGroups.Count; idx++)
            {
                var g = visibleGroups[idx];
                var captured = g;
                var gid = GetStr(g, "id");
                var gname = GetStr(g, "name", "Folder");
                var genv = GetStr(g, "environment", "default");
                var gAccent = string.Equals(genv, "default", StringComparison.OrdinalIgnoreCase)
                    ? p.BrandEmerald
                    : PureNeutralTokens.EnvAccentHex(genv, p);
                var gBg = genv.ToLowerInvariant() switch
                {
                    "production" => _isDarkTheme ? "#2B1516" : "#FDECEC",
                    "staging" => _isDarkTheme ? "#2A1F10" : "#FEF5E7",
                    _ => _isDarkTheme ? "#14291C" : "#EAF7EF",
                };
                var count = _hosts.Count(h => MatchesActiveVault(h) && (GetStr(h, "group_id") == gid || string.Equals(GetStr(h, "group_id"), gname, StringComparison.OrdinalIgnoreCase)));
                var subCount = _groups.Count(sg => MatchesActiveVault(sg) && string.Equals(GetStr(sg, "parent_group_id", GetStr(sg, "parent_id")), gid, StringComparison.Ordinal));
                var hostWord = count == 1 ? "1 host" : $"{count} hosts";
                var subWord = subCount > 0 ? $" · {(subCount == 1 ? "1 group" : $"{subCount} groups")}" : "";

                var card = new Border
                {
                    Background = PureNeutralTokens.Brush(p.Panel),
                    BorderBrush = PureNeutralTokens.Brush(p.Border),
                    BorderThickness = new Thickness(1),
                    CornerRadius = new CornerRadius(11),
                    Padding = new Thickness(14, 12, 14, 12),
                    AllowDrop = true,
                };
                WireDropTarget(card, gid);

                var cg = new Grid { ColumnSpacing = 12 };
                cg.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
                cg.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
                cg.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

                var folderIconBox = new Border
                {
                    Width = 38,
                    Height = 38,
                    CornerRadius = new CornerRadius(9),
                    Background = PureNeutralTokens.Brush(gBg),
                    VerticalAlignment = VerticalAlignment.Center,
                    Child = new FontIcon { Glyph = "\uED25", FontSize = 16, Foreground = PureNeutralTokens.Brush(gAccent), HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center },
                };
                cg.Children.Add(folderIconBox);

                var info = new StackPanel { VerticalAlignment = VerticalAlignment.Center, Spacing = 2 };
                info.Children.Add(new TextBlock { Text = gname, Foreground = PureNeutralTokens.Brush(p.Text), FontSize = 13.5, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold, TextWrapping = TextWrapping.Wrap });
                info.Children.Add(new TextBlock { Text = hostWord + subWord, Foreground = PureNeutralTokens.Brush(p.Muted), FontSize = 11.5 });
                Grid.SetColumn(info, 1);
                cg.Children.Add(info);

                var chevron = new FontIcon
                {
                    Glyph = "\uE76C",
                    FontSize = 10.5,
                    Foreground = PureNeutralTokens.Brush(p.Subtle),
                    VerticalAlignment = VerticalAlignment.Center,
                };
                var gBtns = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 4, VerticalAlignment = VerticalAlignment.Center, Visibility = Visibility.Collapsed };
                var edB = new Button
                {
                    Content = new FontIcon { Glyph = "\uE70F", FontSize = 10.5, Foreground = PureNeutralTokens.Brush(p.Muted) },
                    Background = PureNeutralTokens.Brush(p.Zebra),
                    BorderBrush = PureNeutralTokens.Brush(p.Border),
                    BorderThickness = new Thickness(1),
                    CornerRadius = new CornerRadius(6),
                    Width = 24,
                    Height = 22,
                    Padding = new Thickness(0),
                };
                ToolTipService.SetToolTip(edB, "Edit Group Settings");
                edB.Click += async (_, _) => await ShowGroupEditorDialogAsync(captured);
                var delB = new Button
                {
                    Content = new FontIcon { Glyph = "\uE74D", FontSize = 10.5, Foreground = PureNeutralTokens.Brush("#E5484D") },
                    Background = PureNeutralTokens.Brush(p.Zebra),
                    BorderBrush = PureNeutralTokens.Brush(p.Border),
                    BorderThickness = new Thickness(1),
                    CornerRadius = new CornerRadius(6),
                    Width = 24,
                    Height = 22,
                    Padding = new Thickness(0),
                };
                ToolTipService.SetToolTip(delB, "Delete Group");
                delB.Click += (_, _) => DeleteGroupById(gid);
                gBtns.Children.Add(edB);
                gBtns.Children.Add(delB);

                var rightSlot = new Grid { VerticalAlignment = VerticalAlignment.Center };
                rightSlot.Children.Add(chevron);
                rightSlot.Children.Add(gBtns);
                Grid.SetColumn(rightSlot, 2);
                cg.Children.Add(rightSlot);

                card.PointerEntered += (_, _) =>
                {
                    card.Background = PureNeutralTokens.Brush(p.Hover);
                    chevron.Visibility = Visibility.Collapsed;
                    gBtns.Visibility = Visibility.Visible;
                };
                card.PointerExited += (_, _) =>
                {
                    card.Background = PureNeutralTokens.Brush(p.Panel);
                    gBtns.Visibility = Visibility.Collapsed;
                    chevron.Visibility = Visibility.Visible;
                };

                var gFly = new MenuFlyout();
                var gmOpen = new MenuFlyoutItem { Text = "Open Folder" };
                gmOpen.Click += (_, _) => { _activeGroupId = gid; RenderSection(); };
                var gmNewHost = new MenuFlyoutItem { Text = "New Connection in Folder…" };
                gmNewHost.Click += async (_, _) => { _activeGroupId = gid; await ShowHostEditorDialogAsync(null); };
                var gmNewSub = new MenuFlyoutItem { Text = "New Subfolder…" };
                gmNewSub.Click += async (_, _) => { _activeGroupId = gid; await ShowGroupEditorDialogAsync(null); };
                var gmEdit = new MenuFlyoutItem { Text = "Edit Folder…" };
                gmEdit.Click += async (_, _) => await ShowGroupEditorDialogAsync(captured);
                var gmDel = new MenuFlyoutItem { Text = "Delete Folder", Foreground = PureNeutralTokens.Brush("#E5484D") };
                gmDel.Click += (_, _) => DeleteGroupById(gid);
                gFly.Items.Add(gmOpen);
                gFly.Items.Add(gmNewHost);
                gFly.Items.Add(gmNewSub);
                gFly.Items.Add(gmEdit);
                gFly.Items.Add(new MenuFlyoutSeparator());
                gFly.Items.Add(gmDel);
                card.ContextFlyout = gFly;

                card.Child = cg;
                card.Tapped += (_, _) => { _activeGroupId = gid; RenderSection(); };
                Grid.SetRow(card, idx / grpCols);
                Grid.SetColumn(card, idx % grpCols);
                grpGrid.Children.Add(card);
            }
            MainContentPanel.Children.Add(grpGrid);
        }

        // Hosts (matches macOS/Linux: ungrouped or orphaned hosts show at top level; group view matches ID or name)
        var activeGrpName = string.IsNullOrEmpty(_activeGroupId)
            ? null
            : _groups.Where(g => GetStr(g, "id") == _activeGroupId).Select(g => GetStr(g, "name")).FirstOrDefault();
        var visibleHosts = _hosts.Where(h =>
        {
            if (!MatchesActiveVault(h)) return false;
            if (searching)
            {
                return GetStr(h, "label").Contains(q, StringComparison.OrdinalIgnoreCase)
                    || GetStr(h, "address").Contains(q, StringComparison.OrdinalIgnoreCase)
                    || GetStr(h, "protocol").Contains(q, StringComparison.OrdinalIgnoreCase);
            }
            var hgid = GetStr(h, "group_id");
            if (!string.IsNullOrEmpty(_activeGroupId))
            {
                return string.Equals(hgid, _activeGroupId, StringComparison.Ordinal)
                    || (!string.IsNullOrEmpty(activeGrpName) && string.Equals(hgid, activeGrpName, StringComparison.OrdinalIgnoreCase));
            }
            if (string.IsNullOrEmpty(hgid)) return true;
            var assignedToKnown = _groups.Any(g => MatchesActiveVault(g) && (GetStr(g, "id") == hgid || string.Equals(GetStr(g, "name"), hgid, StringComparison.OrdinalIgnoreCase)));
            return !assignedToKnown;
        }).ToList();

        // 1:1 macOS parity: NEVER show an empty "HOSTS (0) / No saved connections" box when Groups hold the vault's hosts!
        if (visibleHosts.Count == 0)
        {
            if (visibleGroups.Count == 0)
            {
                MainContentPanel.Children.Add(MakeEmptyState(
                    searching ? "No matching hosts or groups" : "No saved connections in this vault",
                    searching
                        ? "Try a different search query or switch vault scope."
                        : "Add an SSH, RDP, Mosh, Serial, or Local PTY connection, or import from ~/.ssh/config, PuTTY, MobaXterm, or Termius.",
                    "New Connection",
                    async () => await ShowHostEditorDialogAsync(null)));
            }
            return;
        }

        MainContentPanel.Children.Add(MakeSectionLabel($"HOSTS  {visibleHosts.Count}"));

        if (_cardGridMode)
        {
            var availHostW = MainWorkspaceGrid.ActualWidth > 0 ? MainWorkspaceGrid.ActualWidth : 1032;
            var hostCols = Math.Clamp((int)Math.Floor((availHostW + 10) / 315.0), 1, 4);
            _lastHostGridCols = hostCols;
            var grid = new Grid { ColumnSpacing = 10, RowSpacing = 10 };
            for (var c = 0; c < hostCols; c++) grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            var hostRows = (visibleHosts.Count + hostCols - 1) / hostCols;
            for (var r = 0; r < hostRows; r++) grid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
            for (var idx = 0; idx < visibleHosts.Count; idx++)
            {
                var cardEl = BuildHostCard(visibleHosts[idx], compact: false);
                Grid.SetRow(cardEl, idx / hostCols);
                Grid.SetColumn(cardEl, idx % hostCols);
                grid.Children.Add(cardEl);
            }
            MainContentPanel.Children.Add(grid);
        }
        else
        {
            foreach (var h in visibleHosts) MainContentPanel.Children.Add(BuildHostCard(h, compact: true));
        }
    }

    private FrameworkElement BuildHostCard(JsonElement h, bool compact)
    {
        var p = CurrentPalette;
        var captured = h;
        var hid = GetStr(h, "id");
        var lbl = GetStr(h, "label", "Host");
        var proto = GetStr(h, "protocol", "ssh").ToLowerInvariant();
        var addr = GetStr(h, "address");
        var port = GetInt(h, "port", 22);
        var user = GetStr(h, "username");
        var env = GetStr(h, "environment", "default").ToLowerInvariant();
        var isConnected = _openTabs.Any(t => t.HostId == hid);
        var isSelected = _selectedHostId == hid;
        var envAccent = PureNeutralTokens.EnvAccentHex(env, p);

        var card = new Border
        {
            Background = PureNeutralTokens.Brush(isSelected ? p.ActiveTab : p.Panel),
            BorderBrush = PureNeutralTokens.Brush(isSelected ? p.BrandEmerald : (isConnected ? p.BrandEmerald : p.Border)),
            BorderThickness = new Thickness(isSelected ? 1.5 : 1),
            CornerRadius = new CornerRadius(11),
            Padding = new Thickness(14, compact ? 8 : 13, 14, compact ? 8 : 13),
            Margin = compact ? new Thickness(0, 0, 0, 5) : new Thickness(0),
            CanDrag = true,
        };
        card.Tapped += (_, _) =>
        {
            if (_selectedHostId != hid)
            {
                _selectedHostId = hid;
                RebuildSidebarHostList();
                RenderSection();
            }
        };
        card.DoubleTapped += (_, _) => OpenHostTab(captured);
        card.DragStarting += (_, args) => { args.Data.SetText($"termbase-host:{hid}"); args.Data.RequestedOperation = DataPackageOperation.Move | DataPackageOperation.Copy; };

        var actions = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 4, VerticalAlignment = VerticalAlignment.Center };
        Button MakeCardIconBtn(string glyph, string tip, string? fgHex = null)
        {
            var b = new Button
            {
                Content = new FontIcon { Glyph = glyph, FontSize = 11.5, Foreground = PureNeutralTokens.Brush(fgHex ?? p.Muted) },
                Background = PureNeutralTokens.Brush(p.Zebra),
                BorderBrush = PureNeutralTokens.Brush(p.Border),
                BorderThickness = new Thickness(1),
                CornerRadius = new CornerRadius(6),
                Width = 28,
                Height = 26,
                Padding = new Thickness(0),
            };
            ToolTipService.SetToolTip(b, tip);
            return b;
        }
        var detB = MakeCardIconBtn("\uE946", "View Details");
        detB.Click += async (_, _) => await ShowHostDetailsDialogAsync(captured);
        var edB = MakeCardIconBtn("\uE70F", "Edit Connection");
        edB.Click += async (_, _) => await ShowHostEditorDialogAsync(captured);
        var dupB = MakeCardIconBtn("\uE8C8", "Duplicate Connection");
        dupB.Click += (_, _) => DuplicateHost(hid, null, useSourceGroup: true);
        actions.Children.Add(detB);
        actions.Children.Add(edB);
        actions.Children.Add(dupB);
        if (proto == "ssh")
        {
            var sftpB = MakeCardIconBtn("\uE8B7", "Open Dual-Pane SFTP");
            sftpB.Click += (_, _) => OpenSftpTab(hid);
            actions.Children.Add(sftpB);
        }
        var delB = MakeCardIconBtn("\uE74D", "Delete Connection", "#E5484D");
        delB.Click += (_, _) => DeleteHostById(hid);
        actions.Children.Add(delB);

        var connB = new Button
        {
            Content = new FontIcon
            {
                Glyph = isConnected ? "\uE769" : "\uE768",
                FontSize = 11,
                Foreground = PureNeutralTokens.Brush(env == "production" ? "#FFFFFF" : p.PrimaryButtonFg),
            },
            Background = PureNeutralTokens.Brush(env == "production" ? "#E5484D" : p.BrandEmerald),
            BorderThickness = new Thickness(0),
            CornerRadius = new CornerRadius(6),
            Width = 32,
            Height = 26,
            Padding = new Thickness(0),
        };
        ToolTipService.SetToolTip(connB, isConnected ? $"Focus {lbl}" : $"Connect to {lbl}");
        connB.Click += (_, _) => OpenHostTab(captured);
        actions.Children.Add(connB);

        var protoUpper = proto switch
        {
            "local_pty" => "PTY",
            "aws_ssm" => "SSM",
            "kubectl_exec" => "K8S",
            _ => proto.ToUpperInvariant(),
        };
        var jumpRoute = GetStr(h, "jump_route");
        var metaSummary = proto == "local_pty"
            ? "Local Shell"
            : $"{protoUpper} · {(string.IsNullOrWhiteSpace(jumpRoute) ? "Direct" : jumpRoute)}";

        var envBg = env switch
        {
            "production" => _isDarkTheme ? "#2B1516" : "#FDECEC",
            "staging" => _isDarkTheme ? "#2A1F10" : "#FEF5E7",
            "local" => _isDarkTheme ? "#12261A" : "#EAF7EF",
            _ => p.Zebra,
        };
        var envPillInner = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 5, VerticalAlignment = VerticalAlignment.Center };
        envPillInner.Children.Add(new Border
        {
            Width = 6,
            Height = 6,
            CornerRadius = new CornerRadius(3),
            Background = PureNeutralTokens.Brush(envAccent),
            VerticalAlignment = VerticalAlignment.Center,
        });
        envPillInner.Children.Add(new TextBlock
        {
            Text = PureNeutralTokens.EnvBadgeLabel(env),
            Foreground = PureNeutralTokens.Brush(envAccent),
            FontSize = 9.5,
            FontWeight = Microsoft.UI.Text.FontWeights.Bold,
            VerticalAlignment = VerticalAlignment.Center,
        });
        var envPill = new Border
        {
            Background = PureNeutralTokens.Brush(envBg),
            BorderBrush = PureNeutralTokens.Brush(envAccent),
            BorderThickness = new Thickness(1),
            CornerRadius = new CornerRadius(9),
            Padding = new Thickness(7, 2.5, 7, 2.5),
            VerticalAlignment = VerticalAlignment.Top,
            Child = envPillInner,
        };

        if (compact)
        {
            var g = new Grid { ColumnSpacing = 10 };
            g.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            g.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            g.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            g.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            g.Children.Add(MakeProtocolBadge(proto));
            var info = new StackPanel { VerticalAlignment = VerticalAlignment.Center };
            info.Children.Add(new TextBlock { Text = lbl, Foreground = PureNeutralTokens.Brush(p.Text), FontSize = 13, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold, TextWrapping = TextWrapping.Wrap });
            info.Children.Add(new TextBlock { Text = $"{user}@{addr}:{port}", Foreground = PureNeutralTokens.Brush(p.Muted), FontFamily = new FontFamily("Cascadia Mono, Consolas"), FontSize = 11, TextWrapping = TextWrapping.Wrap });
            Grid.SetColumn(info, 1);
            envPill.VerticalAlignment = VerticalAlignment.Center;
            Grid.SetColumn(envPill, 2);
            Grid.SetColumn(actions, 3);
            g.Children.Add(info);
            g.Children.Add(envPill);
            g.Children.Add(actions);
            card.Child = g;
        }
        else
        {
            var sp = new StackPanel { Spacing = 10 };
            var top = new Grid { ColumnSpacing = 10 };
            top.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            top.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            top.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            top.Children.Add(MakeProtocolBadge(proto));
            var info = new StackPanel { VerticalAlignment = VerticalAlignment.Center, Spacing = 2 };
            info.Children.Add(new TextBlock { Text = lbl, Foreground = PureNeutralTokens.Brush(p.Text), FontSize = 13, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold, TextWrapping = TextWrapping.Wrap });
            info.Children.Add(new TextBlock { Text = $"{user}@{addr}:{port}", Foreground = PureNeutralTokens.Brush(p.Muted), FontFamily = new FontFamily("Cascadia Mono, Consolas"), FontSize = 11, TextWrapping = TextWrapping.Wrap });
            Grid.SetColumn(info, 1);
            Grid.SetColumn(envPill, 2);
            top.Children.Add(info);
            top.Children.Add(envPill);

            var bottom = new Grid { ColumnSpacing = 8 };
            bottom.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            bottom.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            var metaLbl = new TextBlock
            {
                Text = metaSummary,
                Foreground = PureNeutralTokens.Brush(p.Muted),
                FontSize = 11,
                VerticalAlignment = VerticalAlignment.Center,
                TextWrapping = TextWrapping.WrapWholeWords,
            };
            Grid.SetColumn(metaLbl, 0);
            Grid.SetColumn(actions, 1);
            bottom.Children.Add(metaLbl);
            bottom.Children.Add(actions);

            sp.Children.Add(top);
            sp.Children.Add(new Border
            {
                Height = 1,
                Background = PureNeutralTokens.Brush(p.Border),
                Opacity = 0.65,
            });
            sp.Children.Add(bottom);
            card.Child = sp;
        }
        return card;
    }

    private void WireDropTarget(UIElement target, string? targetGroupId)
    {
        target.DragOver += (_, args) =>
        {
            var isCtrl = args.Modifiers.HasFlag(DragDropModifiers.Control);
            args.AcceptedOperation = isCtrl ? DataPackageOperation.Copy : DataPackageOperation.Move;
            args.DragUIOverride.Caption = isCtrl ? "Duplicate into Folder" : "Move to Folder";
        };
        target.Drop += async (_, args) =>
        {
            if (!args.DataView.Contains(StandardDataFormats.Text)) return;
            var text = await args.DataView.GetTextAsync();
            if (!text.StartsWith("termbase-host:", StringComparison.Ordinal)) return;
            var hid = text["termbase-host:".Length..];
            if (args.Modifiers.HasFlag(DragDropModifiers.Control))
                DuplicateHost(hid, targetGroupId, useSourceGroup: false);
            else
                MoveHostToGroup(hid, targetGroupId);
        };
    }

    private void MoveHostToGroup(string hostId, string? targetGroupId)
    {
        var vaultObj = LoadOrCreateVaultObject();
        if (vaultObj["hosts"] is not JsonArray arr) return;
        foreach (var node in arr)
        {
            if (node is JsonObject ho && ho["id"]?.GetValue<string>() == hostId)
            {
                ho["group_id"] = string.IsNullOrEmpty(targetGroupId) ? null : targetGroupId;
                break;
            }
        }
        SaveVaultAndReload(vaultObj);
        ShowToast("Moved connection");
    }

    private void DuplicateHost(string hostId, string? targetGroupId, bool useSourceGroup)
    {
        // Promote any legacy direct secret on the source into Keychain ONCE so original & duplicate share one Keychain entry.
        var vaultObj = LoadOrCreateVaultObject();
        if (vaultObj["hosts"] is not JsonArray arr) return;
        var src = arr.FirstOrDefault(x => x?["id"]?.GetValue<string>() == hostId) as JsonObject;
        if (src is null) return;
        var srcKcId = src["keychain_item_id"]?.GetValue<string>();
        var kcArr = vaultObj["keychain_items"] as JsonArray;
        var hasValidKc = !string.IsNullOrEmpty(srcKcId) && (kcArr?.Any(k => k?["id"]?.GetValue<string>() == srcKcId) == true);
        if (!hasValidKc && (!string.IsNullOrEmpty(GetVaultSecret("host-secrets", $"host:{hostId}:password")) || !string.IsNullOrEmpty(GetVaultSecret("host-secrets", $"host:{hostId}:key"))))
        {
            PromoteDirectHostSecretsIntoKeychain();
            vaultObj = LoadOrCreateVaultObject();
            arr = vaultObj["hosts"] as JsonArray;
            if (arr is null) return;
            src = arr.FirstOrDefault(x => x?["id"]?.GetValue<string>() == hostId) as JsonObject;
            if (src is null) return;
        }
        var clone = (JsonObject)src.DeepClone();
        var newId = Guid.NewGuid().ToString();
        clone["id"] = newId;
        clone["label"] = $"{src["label"]?.GetValue<string>() ?? "Host"} Copy";
        if (!useSourceGroup) clone["group_id"] = string.IsNullOrEmpty(targetGroupId) ? null : targetGroupId;
        if (string.IsNullOrEmpty(clone["keychain_item_id"]?.GetValue<string>()))
        {
            var pw = GetVaultSecret("host-secrets", $"host:{hostId}:password");
            if (!string.IsNullOrEmpty(pw)) SetVaultSecret("host-secrets", $"host:{newId}:password", pw);
            var key = GetVaultSecret("host-secrets", $"host:{hostId}:key");
            if (!string.IsNullOrEmpty(key)) SetVaultSecret("host-secrets", $"host:{newId}:key", key);
        }
        arr.Add(clone);
        SaveVaultAndReload(vaultObj);
        ShowToast("Duplicated connection");
    }

    private void DeleteHostById(string hostId)
    {
        var vaultObj = LoadOrCreateVaultObject();
        if (vaultObj["hosts"] is not JsonArray arr) return;
        for (var i = arr.Count - 1; i >= 0; i--)
        {
            if (arr[i]?["id"]?.GetValue<string>() == hostId) arr.RemoveAt(i);
        }
        DeleteVaultSecret("host-secrets", $"host:{hostId}:password");
        DeleteVaultSecret("host-secrets", $"host:{hostId}:key");
        SaveVaultAndReload(vaultObj);
        ShowToast("Deleted connection");
    }

    private void DeleteGroupById(string groupId)
    {
        var vaultObj = LoadOrCreateVaultObject();
        if (vaultObj["groups"] is JsonArray gArr)
        {
            for (var i = gArr.Count - 1; i >= 0; i--)
                if (gArr[i]?["id"]?.GetValue<string>() == groupId) gArr.RemoveAt(i);
        }
        if (vaultObj["hosts"] is JsonArray hArr)
        {
            foreach (var h in hArr)
                if (h is JsonObject ho && ho["group_id"]?.GetValue<string>() == groupId) ho["group_id"] = null;
        }
        if (_activeGroupId == groupId) _activeGroupId = null;
        SaveVaultAndReload(vaultObj);
        ShowToast("Deleted folder");
    }

    // ─── Section: Dual-Pane SFTP (Local ↔ Remote with Upload / Download / Mkdir / Delete) ───
    private UIElement BuildDualPaneSftpView(string? initialHostId)
    {
        var p = CurrentPalette;
        var localPath = Environment.GetFolderPath(Environment.SpecialFolder.UserProfile);
        var remotePath = ".";
        var sshHosts = _hosts.Where(h => GetStr(h, "protocol", "ssh").Equals("ssh", StringComparison.OrdinalIgnoreCase)).ToList();
        var selectedHostId = initialHostId ?? (sshHosts.Count > 0 ? GetStr(sshHosts[0], "id") : "");

        var root = new Grid { Background = PureNeutralTokens.Brush(p.Canvas) };
        root.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        root.RowDefinitions.Add(new RowDefinition { Height = new GridLength(1, GridUnitType.Star) });

        // Top SFTP toolbar
        var hostCombo = new ComboBox { MinWidth = 200, PlaceholderText = "Select SSH Host…" };
        var selIdx = 0;
        for (var i = 0; i < sshHosts.Count; i++)
        {
            var hid = GetStr(sshHosts[i], "id");
            hostCombo.Items.Add(new ComboBoxItem { Content = $"{GetStr(sshHosts[i], "label")} ({GetStr(sshHosts[i], "address")})", Tag = hid });
            if (hid == selectedHostId) selIdx = i;
        }
        if (sshHosts.Count > 0) hostCombo.SelectedIndex = selIdx;
        hostCombo.SelectionChanged += (_, _) => selectedHostId = (hostCombo.SelectedItem as ComboBoxItem)?.Tag as string ?? "";

        var remotePathBox = new TextBox { Text = remotePath, MinWidth = 180, PlaceholderText = "Remote path (e.g. /var/www)" };
        var connectBtn = new Button { Content = "Connect / Refresh", Background = PureNeutralTokens.Brush(p.BrandEmerald), Foreground = PureNeutralTokens.Brush(p.PrimaryButtonFg), FontWeight = Microsoft.UI.Text.FontWeights.SemiBold };
        var mkdirBox = new TextBox { PlaceholderText = "New folder…", Width = 130 };
        var mkdirBtn = new Button { Content = "+ Folder" };
        var statusTxt = new TextBlock { Foreground = PureNeutralTokens.Brush(p.Muted), FontSize = 11.5, VerticalAlignment = VerticalAlignment.Center };

        var barPanel = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        barPanel.Children.Add(hostCombo);
        barPanel.Children.Add(remotePathBox);
        barPanel.Children.Add(connectBtn);
        barPanel.Children.Add(mkdirBox);
        barPanel.Children.Add(mkdirBtn);
        barPanel.Children.Add(statusTxt);

        var toolbar = new Border
        {
            Background = PureNeutralTokens.Brush(p.Toolbar),
            BorderBrush = PureNeutralTokens.Brush(p.Border),
            BorderThickness = new Thickness(0, 0, 0, 1),
            Padding = new Thickness(12, 8, 12, 8),
            Child = barPanel,
        };
        Grid.SetRow(toolbar, 0);
        root.Children.Add(toolbar);

        // Dual Pane Split (Local Left | Remote Right)
        var split = new Grid();
        split.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        split.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1) });
        split.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });

        var localHeaderTxt = new TextBlock { Text = $"Local · {localPath}", Foreground = PureNeutralTokens.Brush(p.Text), FontFamily = new FontFamily("Cascadia Mono, Consolas"), FontSize = 11, TextTrimming = TextTrimming.CharacterEllipsis, VerticalAlignment = VerticalAlignment.Center };
        var localUpBtn = new Button { Content = "↑ Up", FontSize = 10.5, Padding = new Thickness(7, 2, 7, 2) };
        var localListPanel = new StackPanel { Spacing = 1 };

        var remoteHeaderTxt = new TextBlock { Text = $"Remote · {remotePath}", Foreground = PureNeutralTokens.Brush(p.BrandEmerald), FontFamily = new FontFamily("Cascadia Mono, Consolas"), FontSize = 11, TextTrimming = TextTrimming.CharacterEllipsis, VerticalAlignment = VerticalAlignment.Center };
        var remoteUpBtn = new Button { Content = "↑ Up", FontSize = 10.5, Padding = new Thickness(7, 2, 7, 2) };
        var remoteListPanel = new StackPanel { Spacing = 1 };

        (string host, ushort port, string user, string? pw, string? pem)? ResolveSftpTarget()
        {
            var h = _hosts.FirstOrDefault(x => GetStr(x, "id") == selectedHostId);
            if (h.ValueKind != JsonValueKind.Object) return null;
            return (GetStr(h, "address"), (ushort)GetInt(h, "port", 22), GetStr(h, "username", Environment.UserName), ResolveHostPassword(selectedHostId), ResolveHostKeyPem(selectedHostId));
        }

        async Task LoadRemoteAsync()
        {
            var tgt = ResolveSftpTarget();
            if (tgt is null) { statusTxt.Text = "Select an SSH host first."; return; }
            remotePath = string.IsNullOrWhiteSpace(remotePathBox.Text) ? "." : remotePathBox.Text.Trim();
            remoteHeaderTxt.Text = $"Remote · {remotePath}";
            statusTxt.Text = "Loading remote directory…";
            var raw = await Task.Run(() => NativeBridge.ConsumeString(NativeBridge.SftpListAuthJson(tgt.Value.host, tgt.Value.port, tgt.Value.user, tgt.Value.pw, tgt.Value.pem, remotePath)));
            remoteListPanel.Children.Clear();
            if (string.IsNullOrWhiteSpace(raw)) { statusTxt.Text = "SFTP list failed."; return; }
            try
            {
                using var doc = JsonDocument.Parse(raw);
                if (!doc.RootElement.TryGetProperty("ok", out var ok) || ok.ValueKind != JsonValueKind.True)
                {
                    statusTxt.Text = GetStr(doc.RootElement, "error", "SFTP error");
                    return;
                }
                var entries = doc.RootElement.GetProperty("entries");
                var count = 0;
                foreach (var entry in entries.EnumerateArray())
                {
                    var name = GetStr(entry, "name");
                    var fullPath = GetStr(entry, "path", remotePath);
                    var isDir = entry.TryGetProperty("is_dir", out var dEl) && dEl.ValueKind == JsonValueKind.True;
                    var size = entry.TryGetProperty("size_bytes", out var sEl) && sEl.ValueKind == JsonValueKind.Number && sEl.TryGetUInt64(out var sVal) ? sVal : 0UL;
                    var mode = GetStr(entry, "mode_symbolic");

                    var rGrid = new Grid { ColumnSpacing = 8, Padding = new Thickness(10, 5, 10, 5), Background = PureNeutralTokens.Brush(count % 2 == 0 ? p.Canvas : p.Zebra) };
                    rGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
                    rGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
                    rGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

                    var nameLbl = new TextBlock { Text = $"{(isDir ? "📁" : "📄")} {name}", Foreground = PureNeutralTokens.Brush(p.Text), FontFamily = new FontFamily("Cascadia Mono, Consolas"), FontSize = 11.5, VerticalAlignment = VerticalAlignment.Center };
                    rGrid.Children.Add(nameLbl);
                    var meta = new TextBlock { Text = $"{mode}  {size} B", Foreground = PureNeutralTokens.Brush(p.Muted), FontFamily = new FontFamily("Cascadia Mono, Consolas"), FontSize = 10.5, VerticalAlignment = VerticalAlignment.Center };
                    Grid.SetColumn(meta, 1);
                    rGrid.Children.Add(meta);

                    var btns = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 4 };
                    if (isDir)
                    {
                        var openB = new Button { Content = "Open", FontSize = 10.5, Padding = new Thickness(6, 2, 6, 2) };
                        openB.Click += async (_, _) => { remotePathBox.Text = fullPath; await LoadRemoteAsync(); };
                        btns.Children.Add(openB);
                    }
                    else
                    {
                        var dlB = new Button { Content = "← Download", FontSize = 10.5, Padding = new Thickness(6, 2, 6, 2), Foreground = PureNeutralTokens.Brush(p.BrandEmerald) };
                        dlB.Click += async (_, _) =>
                        {
                            var dstLocal = Path.Combine(localPath, name);
                            statusTxt.Text = $"Downloading {name}…";
                            var dlRaw = await Task.Run(() => NativeBridge.ConsumeString(NativeBridge.SftpDownloadFileJson(tgt.Value.host, tgt.Value.port, tgt.Value.user, tgt.Value.pw, tgt.Value.pem, fullPath, dstLocal)));
                            statusTxt.Text = dlRaw is not null && dlRaw.Contains("\"ok\":true") ? $"Downloaded {name}" : "Download failed";
                            LoadLocal();
                        };
                        var delB = new Button { Content = "🗑", FontSize = 10.5, Padding = new Thickness(6, 2, 6, 2), Foreground = PureNeutralTokens.Brush("#E5484D") };
                        delB.Click += async (_, _) =>
                        {
                            _ = await Task.Run(() => NativeBridge.ConsumeString(NativeBridge.SftpRemoveJson(tgt.Value.host, tgt.Value.port, tgt.Value.user, tgt.Value.pw, tgt.Value.pem, fullPath)));
                            await LoadRemoteAsync();
                        };
                        btns.Children.Add(dlB);
                        btns.Children.Add(delB);
                    }
                    Grid.SetColumn(btns, 2);
                    rGrid.Children.Add(btns);
                    remoteListPanel.Children.Add(rGrid);
                    count++;
                }
                statusTxt.Text = $"{count} remote item(s)";
            }
            catch (Exception ex) { statusTxt.Text = ex.Message; }
        }

        void LoadLocal()
        {
            localListPanel.Children.Clear();
            localHeaderTxt.Text = $"Local · {localPath}";
            try
            {
                var idx = 0;
                foreach (var dir in Directory.GetDirectories(localPath).OrderBy(x => x))
                {
                    var dName = Path.GetFileName(dir);
                    var dFull = dir;
                    var row = new Grid { ColumnSpacing = 8, Padding = new Thickness(10, 5, 10, 5), Background = PureNeutralTokens.Brush(idx % 2 == 0 ? p.Canvas : p.Zebra) };
                    row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
                    row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
                    row.Children.Add(new TextBlock { Text = $"📁 {dName}", Foreground = PureNeutralTokens.Brush(p.Text), FontFamily = new FontFamily("Cascadia Mono, Consolas"), FontSize = 11.5, VerticalAlignment = VerticalAlignment.Center });
                    var openB = new Button { Content = "Open", FontSize = 10.5, Padding = new Thickness(6, 2, 6, 2) };
                    openB.Click += (_, _) => { localPath = dFull; LoadLocal(); };
                    Grid.SetColumn(openB, 1);
                    row.Children.Add(openB);
                    localListPanel.Children.Add(row);
                    idx++;
                }
                foreach (var file in Directory.GetFiles(localPath).OrderBy(x => x))
                {
                    var fName = Path.GetFileName(file);
                    var fFull = file;
                    var row = new Grid { ColumnSpacing = 8, Padding = new Thickness(10, 5, 10, 5), Background = PureNeutralTokens.Brush(idx % 2 == 0 ? p.Canvas : p.Zebra) };
                    row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
                    row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
                    row.Children.Add(new TextBlock { Text = $"📄 {fName}", Foreground = PureNeutralTokens.Brush(p.Text), FontFamily = new FontFamily("Cascadia Mono, Consolas"), FontSize = 11.5, VerticalAlignment = VerticalAlignment.Center });
                    var upB = new Button { Content = "Upload →", FontSize = 10.5, Padding = new Thickness(6, 2, 6, 2), Foreground = PureNeutralTokens.Brush(p.BrandEmerald) };
                    upB.Click += async (_, _) =>
                    {
                        var tgt = ResolveSftpTarget();
                        if (tgt is null) { statusTxt.Text = "Select an SSH host first."; return; }
                        var rBase = string.IsNullOrWhiteSpace(remotePathBox.Text) ? "." : remotePathBox.Text.Trim();
                        var rDst = rBase.EndsWith('/') ? rBase + fName : $"{rBase}/{fName}";
                        statusTxt.Text = $"Uploading {fName}…";
                        var upRaw = await Task.Run(() => NativeBridge.ConsumeString(NativeBridge.SftpUploadFileJson(tgt.Value.host, tgt.Value.port, tgt.Value.user, tgt.Value.pw, tgt.Value.pem, fFull, rDst)));
                        statusTxt.Text = upRaw is not null && upRaw.Contains("\"ok\":true") ? $"Uploaded {fName}" : "Upload failed";
                        await LoadRemoteAsync();
                    };
                    Grid.SetColumn(upB, 1);
                    row.Children.Add(upB);
                    localListPanel.Children.Add(row);
                    idx++;
                }
            }
            catch (Exception ex) { localListPanel.Children.Add(MakeMutedText(ex.Message)); }
        }

        localUpBtn.Click += (_, _) =>
        {
            var parent = Directory.GetParent(localPath);
            if (parent is not null) { localPath = parent.FullName; LoadLocal(); }
        };
        remoteUpBtn.Click += async (_, _) =>
        {
            var cur = remotePath.TrimEnd('/');
            var slash = cur.LastIndexOf('/');
            remotePathBox.Text = slash > 0 ? cur[..slash] : "/";
            await LoadRemoteAsync();
        };
        connectBtn.Click += async (_, _) => await LoadRemoteAsync();
        mkdirBtn.Click += async (_, _) =>
        {
            var tgt = ResolveSftpTarget();
            var name = mkdirBox.Text?.Trim();
            if (tgt is null || string.IsNullOrEmpty(name)) return;
            var rBase = string.IsNullOrWhiteSpace(remotePathBox.Text) ? "." : remotePathBox.Text.Trim();
            var rDir = rBase.EndsWith('/') ? rBase + name : $"{rBase}/{name}";
            _ = await Task.Run(() => NativeBridge.ConsumeString(NativeBridge.SftpMkdirJson(tgt.Value.host, tgt.Value.port, tgt.Value.user, tgt.Value.pw, tgt.Value.pem, rDir)));
            mkdirBox.Text = "";
            await LoadRemoteAsync();
        };

        var leftPane = BuildSftpPaneShell(localHeaderTxt, localUpBtn, localListPanel, p);
        var rightPane = BuildSftpPaneShell(remoteHeaderTxt, remoteUpBtn, remoteListPanel, p);
        var midDiv = new Border { Background = PureNeutralTokens.Brush(p.Border) };
        Grid.SetColumn(leftPane, 0);
        Grid.SetColumn(midDiv, 1);
        Grid.SetColumn(rightPane, 2);
        split.Children.Add(leftPane);
        split.Children.Add(midDiv);
        split.Children.Add(rightPane);
        Grid.SetRow(split, 1);
        root.Children.Add(split);

        LoadLocal();
        if (!string.IsNullOrEmpty(initialHostId)) _ = LoadRemoteAsync();
        return root;
    }

    private static Grid BuildSftpPaneShell(TextBlock headerTxt, Button upBtn, StackPanel listPanel, ThemePalette p)
    {
        var pane = new Grid();
        pane.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        pane.RowDefinitions.Add(new RowDefinition { Height = new GridLength(1, GridUnitType.Star) });
        var hg = new Grid { Padding = new Thickness(10, 6, 10, 6) };
        hg.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        hg.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        hg.Children.Add(headerTxt);
        Grid.SetColumn(upBtn, 1);
        hg.Children.Add(upBtn);
        var hdr = new Border { Background = PureNeutralTokens.Brush(p.Panel), BorderBrush = PureNeutralTokens.Brush(p.Border), BorderThickness = new Thickness(0, 0, 0, 1), Child = hg };
        var sc = new ScrollViewer { Content = listPanel };
        Grid.SetRow(hdr, 0);
        Grid.SetRow(sc, 1);
        pane.Children.Add(hdr);
        pane.Children.Add(sc);
        return pane;
    }

    // ─── Section: Keychain ─────────────────────────────────────────────────────
    private void RenderKeychainSection()
    {
        var p = CurrentPalette;
        var q = SearchBox.Text?.Trim().ToLowerInvariant() ?? "";
        var items = _keychainItems.Where(k => MatchesActiveVault(k) && (string.IsNullOrEmpty(q) || GetStr(k, "label").Contains(q, StringComparison.OrdinalIgnoreCase))).ToList();
        MainContentPanel.Children.Add(MakeSectionLabel($"KEYCHAIN IDENTITIES ({items.Count}) · AES-256-GCM"));
        if (items.Count == 0)
        {
            MainContentPanel.Children.Add(MakeEmptyState("No Keychain identities yet", "Store reusable passwords and Ed25519/RSA SSH keys inside TermBase's encrypted vault.", "New Identity / Key", async () => await ShowKeychainEditorDialogAsync(null)));
            return;
        }
        foreach (var k in items)
        {
            var captured = k;
            var kid = GetStr(k, "id");
            var kv = GetStr(k, "vault_id", "personal");
            var vaultTag = _activeVaultScope == "all" || (!string.IsNullOrEmpty(kv) && kv != "personal")
                ? $" · {DisplayNameForVaultScope(kv)}"
                : "";
            var card = MakeRowCard(
                GetStr(k, "label", "Identity"),
                $"{GetStr(k, "kind", "password").ToUpperInvariant()} · {GetStr(k, "default_username", GetStr(k, "username", "—"))}{vaultTag} · AES-256-GCM Vault",
                p,
                ("Details", async () => await ShowKeychainDetailsDialogAsync(captured)),
                ("Edit", async () => await ShowKeychainEditorDialogAsync(captured)),
                ("Delete", () =>
                {
                    var v = LoadOrCreateVaultObject();
                    if (v["keychain_items"] is JsonArray a)
                        for (var i = a.Count - 1; i >= 0; i--) if (a[i]?["id"]?.GetValue<string>() == kid) a.RemoveAt(i);
                    DeleteVaultSecret("host-secrets", $"keychain:{kid}:secret");
                    DeleteVaultSecret("host-secrets", $"key:{kid}");
                    SaveVaultAndReload(v);
                }));
            MainContentPanel.Children.Add(card);
        }
    }

    // ─── Section: Port Forwarding (Live Start/Stop + 1s RX/TX Telemetry) ───────
    private void RenderTunnelsSection()
    {
        var p = CurrentPalette;
        var q = SearchBox.Text?.Trim().ToLowerInvariant() ?? "";
        var items = _tunnels.Where(t => MatchesActiveVault(t) && (string.IsNullOrEmpty(q) || GetStr(t, "label").Contains(q, StringComparison.OrdinalIgnoreCase))).ToList();
        MainContentPanel.Children.Add(MakeSectionLabel($"PORT FORWARDING TUNNELS ({items.Count}) · {_activeTunnels.Count} ACTIVE"));
        if (items.Count == 0)
        {
            MainContentPanel.Children.Add(MakeEmptyState("No port forwarding rules", "Create Local (-L), Remote (-R), or Dynamic SOCKS5 (-D) tunnels over any SSH bastion host.", "New Tunnel Rule", async () => await ShowTunnelEditorDialogAsync(null)));
            return;
        }
        foreach (var t in items)
        {
            var captured = t;
            var tid = GetStr(t, "id");
            var dir = GetStr(t, "direction", "local").ToUpperInvariant();
            var bind = $"{GetStr(t, "bind_address", "127.0.0.1")}:{GetInt(t, "bind_port", 0)}";
            var dst = dir is "DYNAMIC" or "DYNAMIC_SOCKS5" ? "SOCKS5 Proxy" : $"{GetStr(t, "target_host", "127.0.0.1")}:{GetInt(t, "target_port", 0)}";
            var running = _activeTunnels.TryGetValue(tid, out var rt);
            var stats = running ? $"  ·  LIVE · RX {rt!.RxBytes}B · TX {rt.TxBytes}B · {rt.ActiveConnections} conn" : "";

            var card = MakeRowCard(
                $"{(running ? "● " : "")}{GetStr(t, "label", "Tunnel")}",
                $"{dir} · {bind} → {dst}{stats}",
                p,
                (running ? "Stop" : "Start", () => ToggleTunnelStartStop(captured)),
                ("Edit", async () => await ShowTunnelEditorDialogAsync(captured)),
                ("Delete", () =>
                {
                    if (_activeTunnels.Remove(tid, out var r) && r.Handle != nint.Zero) NativeBridge.TunnelFree(r.Handle);
                    var v = LoadOrCreateVaultObject();
                    if (v["tunnels"] is JsonArray a)
                        for (var i = a.Count - 1; i >= 0; i--) if (a[i]?["id"]?.GetValue<string>() == tid) a.RemoveAt(i);
                    SaveVaultAndReload(v);
                }));
            MainContentPanel.Children.Add(card);
        }
    }

    // ─── Section: Snippets (Run / Broadcast / Copy / Edit / Delete) ────────────
    private void RenderSnippetsSection()
    {
        var p = CurrentPalette;
        var q = SearchBox.Text?.Trim().ToLowerInvariant() ?? "";
        var items = _snippets.Where(s => MatchesActiveVault(s) && (string.IsNullOrEmpty(q) || GetStr(s, "name").Contains(q, StringComparison.OrdinalIgnoreCase) || GetStr(s, "body").Contains(q, StringComparison.OrdinalIgnoreCase))).ToList();
        MainContentPanel.Children.Add(MakeSectionLabel($"SNIPPETS ({items.Count})"));
        if (items.Count == 0)
        {
            MainContentPanel.Children.Add(MakeEmptyState("No saved snippets", "Save reusable command templates and run or broadcast them across split terminal panes.", "New Snippet", async () => await ShowSnippetEditorDialogAsync(null)));
            return;
        }
        foreach (var s in items)
        {
            var captured = s;
            var sid = GetStr(s, "id");
            var body = GetStr(s, "body");
            var card = MakeRowCard(
                $"{GetStr(s, "name", "Snippet")}  [{GetStr(s, "folder", "Ops")}]",
                body.Replace('\n', ' '),
                p,
                ("Run", async () =>
                {
                    var target = _openTabs.FirstOrDefault(t => t.Kind == WorkspaceTabKind.Terminal);
                    if (target is null) { OpenLocalShellTab(); target = _openTabs.Last(); }
                    SelectTab(target.Id);
                    await DispatchCommandWithSafeModeAsync(body, target);
                }),
                ("Copy", () => { var pkg = new DataPackage(); pkg.SetText(body); Clipboard.SetContent(pkg); ShowToast("Copied snippet"); }),
                ("Edit", async () => await ShowSnippetEditorDialogAsync(captured)),
                ("Delete", () =>
                {
                    var v = LoadOrCreateVaultObject();
                    if (v["snippets"] is JsonArray a)
                        for (var i = a.Count - 1; i >= 0; i--) if (a[i]?["id"]?.GetValue<string>() == sid) a.RemoveAt(i);
                    SaveVaultAndReload(v);
                }));
            MainContentPanel.Children.Add(card);
        }
    }

    // ─── Section: Workspaces (Real Multi-Pane Launcher + Edit + Delete) ────────
    private void RenderWorkspacesSection()
    {
        var p = CurrentPalette;
        var items = _workspaces.Where(MatchesActiveVault).ToList();
        MainContentPanel.Children.Add(MakeSectionLabel($"SPLIT WORKSPACES ({items.Count})"));
        if (items.Count == 0)
        {
            MainContentPanel.Children.Add(MakeEmptyState("No saved split workspaces", "Save multi-pane host layouts and launch them in a single click.", "New Split Workspace", async () => await ShowWorkspaceEditorDialogAsync(null)));
            return;
        }
        foreach (var w in items)
        {
            var captured = w;
            var wid = GetStr(w, "id");
            string? h1 = null; string? h2 = null;
            if (w.TryGetProperty("root", out var rEl)) ExtractWorkspaceHostIds(rEl, ref h1, ref h2);
            else if (w.TryGetProperty("layout", out var l)) ExtractWorkspaceHostIds(l, ref h1, ref h2);
            var h1Name = _hosts.FirstOrDefault(x => GetStr(x, "id") == h1).ValueKind == JsonValueKind.Object ? GetStr(_hosts.First(x => GetStr(x, "id") == h1), "label") : "Local Shell";
            var h2Name = h2 is null ? null : (h2 == "__local_pty__" ? "Local Shell" : (_hosts.FirstOrDefault(x => GetStr(x, "id") == h2).ValueKind == JsonValueKind.Object ? GetStr(_hosts.First(x => GetStr(x, "id") == h2), "label") : h2));
            var subtitle = h2Name is null ? $"1 Pane · {h1Name}" : $"2-Pane Split · {h1Name}  |  {h2Name}";

            var card = MakeRowCard(
                GetStr(w, "name", "Workspace"),
                subtitle,
                p,
                ("Connect", () => OpenWorkspaceTab(captured)),
                ("Edit", async () => await ShowWorkspaceEditorDialogAsync(captured)),
                ("Delete", () =>
                {
                    var v = LoadOrCreateVaultObject();
                    if (v["workspaces"] is JsonArray a)
                        for (var i = a.Count - 1; i >= 0; i--) if (a[i]?["id"]?.GetValue<string>() == wid) a.RemoveAt(i);
                    SaveVaultAndReload(v);
                }));
            MainContentPanel.Children.Add(card);
        }
    }

    // ─── Section: Known Hosts (SSH + RDP Fingerprints) ─────────────────────────
    private void RenderKnownHostsSection()
    {
        var p = CurrentPalette;
        MainContentPanel.Children.Add(MakeSectionLabel("PINNED KNOWN HOSTS (SSH & RDP TOFU)"));
        var vaultPath = NativeBridge.ConsumeString(NativeBridge.StorageDefaultPath()) ?? "";
        var dir = string.IsNullOrEmpty(vaultPath) ? AppDataDir() : (Path.GetDirectoryName(vaultPath) ?? AppDataDir());
        var count = 0;

        foreach (var (proto, fname) in new[] { ("SSH", "known_hosts.json"), ("RDP", "rdp_known_hosts.json") })
        {
            var path = Path.Combine(dir, fname);
            if (!File.Exists(path)) continue;
            try
            {
                var node = JsonNode.Parse(File.ReadAllText(path)) as JsonObject;
                if (node is null) continue;
                foreach (var kv in node.ToList())
                {
                    var key = kv.Key;
                    var fp = kv.Value?.ToString() ?? "";
                    var capturedPath = path;
                    MainContentPanel.Children.Add(MakeRowCard(
                        $"[{proto}]  {key}",
                        fp,
                        p,
                        ("Copy", () => { var pkg = new DataPackage(); pkg.SetText(fp); Clipboard.SetContent(pkg); ShowToast("Copied fingerprint"); }),
                        ("Forget", () =>
                        {
                            try
                            {
                                if (JsonNode.Parse(File.ReadAllText(capturedPath)) is JsonObject o)
                                {
                                    o.Remove(key);
                                    File.WriteAllText(capturedPath, o.ToJsonString());
                                    RenderSection();
                                    ShowToast($"Removed pinned key for {key}");
                                }
                            }
                            catch { }
                        })));
                    count++;
                }
            }
            catch { }
        }
        if (count == 0)
        {
            MainContentPanel.Children.Add(MakeMutedText("No pinned SSH or RDP host keys yet. Host fingerprints appear here after your first connection."));
        }
    }

    // ─── Section: Org & Team Vaults (Create Org, Create Nested Team, Invitations) ───
    private void RenderOrgsAndTeamsSection()
    {
        var p = CurrentPalette;
        if (string.IsNullOrWhiteSpace(_accessToken))
        {
            MainContentPanel.Children.Add(MakeEmptyState("Sign in for Organizations & Team Vaults", "Share zero-knowledge E2EE host vaults across organizations and nested engineering teams.", "Sign In to TermBase", async () => await ShowAccountModalAsync()));
            return;
        }

        // Action row: Connect Server, New Org, New Team, Sync
        var actions = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, Margin = new Thickness(0, 0, 0, 8) };
        var connectServerBtn = new Button { Content = "+ Connect Server" };
        connectServerBtn.Click += async (_, _) => await ShowConnectServerDialogAsync();
        var newOrgBtn = new Button { Content = "+ New Organization", Background = PureNeutralTokens.Brush(p.BrandEmerald), Foreground = PureNeutralTokens.Brush(p.PrimaryButtonFg), FontWeight = Microsoft.UI.Text.FontWeights.SemiBold };
        newOrgBtn.Click += async (_, _) => await ShowCreateOrgDialogAsync();
        var newTeamBtn = new Button { Content = "+ New Nested Team", IsEnabled = _orgs.Count > 0 };
        newTeamBtn.Click += async (_, _) => await ShowCreateTeamDialogAsync();
        var syncBtn = new Button { Content = "Sync & Refresh" };
        syncBtn.Click += async (_, _) => await TriggerManualSyncAsync();
        actions.Children.Add(connectServerBtn);
        actions.Children.Add(newOrgBtn);
        actions.Children.Add(newTeamBtn);
        actions.Children.Add(syncBtn);
        MainContentPanel.Children.Add(actions);

        // Connected Servers (Primary + Account-Synced Self-Hosted Servers)
        MainContentPanel.Children.Add(MakeSectionLabel($"CONNECTED SERVERS ({_linkedServers.Count + 1})"));
        MainContentPanel.Children.Add(MakeRowCard(
            $"{PrimaryServerDisplayName} (PRIMARY · Personal Vault + AI + OTA)",
            $"{_serverOrigin} · {_cachedAccountEmail}",
            p));
        foreach (var srv in _linkedServers)
        {
            var capturedSrv = srv;
            var statusTag = srv.Reachable ? (srv.SignedIn ? "ONLINE" : srv.ReachabilityLabel.ToUpperInvariant()) : srv.ReachabilityLabel.ToUpperInvariant();
            var subtitle = srv.Reachable
                ? $"{srv.Origin}{(string.IsNullOrWhiteSpace(srv.AccountEmail) ? "" : $" · {srv.AccountEmail}")}"
                : $"{srv.Origin} · Not publicly exposed or VPN/LAN required";

            var rowActions = new List<(string label, Action action)>();
            if (srv.Reachable && !srv.SignedIn)
            {
                rowActions.Add(("Sign In", async () => await SignInLinkedServerAsync(capturedSrv.Id)));
                rowActions.Add(("Paste Token", async () => await ShowLinkedServerTokenDialogAsync(capturedSrv)));
            }
            else if (srv.SignedIn)
            {
                rowActions.Add((srv.IncludePersonalVault ? "Personal: On" : "Orgs Only", async () => await ToggleLinkedServerPersonalVaultAsync(capturedSrv)));
                rowActions.Add(("Sign Out", () => SignOutLinkedServer(capturedSrv.Id)));
            }
            else
            {
                rowActions.Add(("Retry", async () => await RefreshCloudWorkspaceAsync(interactive: true, waitIfInFlight: true)));
            }
            rowActions.Add(("Remove", async () => await RemoveLinkedServerAsync(capturedSrv)));

            MainContentPanel.Children.Add(MakeRowCard(
                $"{srv.Label} ({statusTag})",
                subtitle,
                p,
                rowActions.ToArray()));
        }

        // Incoming Invitations (aggregated across Primary + all authenticated Self-Hosted servers)
        if (_invitations.Count > 0)
        {
            MainContentPanel.Children.Add(MakeSectionLabel($"PENDING INVITATIONS ({_invitations.Count})"));
            foreach (var inv in _invitations)
            {
                var captured = inv;
                var srvBadge = string.IsNullOrWhiteSpace(inv.ServerLabel) ? "" : $" · {inv.ServerLabel}";
                MainContentPanel.Children.Add(MakeRowCard(
                    $"{inv.TargetName} ({inv.Kind.ToUpperInvariant()} · {inv.Role}){srvBadge}",
                    $"Invited by {inv.InviterEmail}",
                    p,
                    ("Accept", async () =>
                    {
                        var res = await ExecuteCloudMutationWithRefreshAsync((origin, tok) =>
                            NativeBridge.ConsumeString(NativeBridge.CloudAcceptInvitationJson(origin, tok, captured.Kind, captured.Id)), captured.ServerId);
                        if (!res.ok)
                        {
                            ShowToast($"Could not accept invitation: {res.error}");
                            if (res.authExpired && captured.ServerId is null) await ShowAccountModalAsync();
                            return;
                        }
                        await RefreshCloudWorkspaceAsync(interactive: false, waitIfInFlight: true);
                        ShowToast($"Joined {captured.TargetName}");
                    }),
                    ("Decline", async () =>
                    {
                        var res = await ExecuteCloudMutationWithRefreshAsync((origin, tok) =>
                            NativeBridge.ConsumeString(NativeBridge.CloudDeclineInvitationJson(origin, tok, captured.Kind, captured.Id)), captured.ServerId);
                        if (!res.ok)
                        {
                            ShowToast($"Could not decline invitation: {res.error}");
                            if (res.authExpired && captured.ServerId is null) await ShowAccountModalAsync();
                            return;
                        }
                        await RefreshCloudWorkspaceAsync(interactive: false, waitIfInFlight: true);
                        ShowToast($"Declined invitation to {captured.TargetName}");
                    })));
            }
        }

        MainContentPanel.Children.Add(MakeSectionLabel($"ORGANIZATIONS ({_orgs.Count})"));
        foreach (var o in _orgs)
        {
            var captured = o;
            var teamCount = _teams.Count(t => t.OrgId == o.Id && t.ServerId == o.ServerId);
            var srvPart = string.IsNullOrWhiteSpace(o.ServerLabel) ? "" : $" · {o.ServerLabel}";
            MainContentPanel.Children.Add(MakeRowCard(
                $"{o.Name} ({o.Role}){srvPart}",
                $"Slug: {o.Slug} · {teamCount} team{(teamCount == 1 ? "" : "s")}",
                p,
                ("Switch Vault", () => { _activeVaultScope = captured.VaultScope; RebuildVaultSelector(); _currentSection = "Hosts"; RenderSection(); })));
        }

        MainContentPanel.Children.Add(MakeSectionLabel($"NESTED TEAMS ({_teams.Count})"));
        foreach (var t in _teams)
        {
            var captured = t;
            var indent = string.IsNullOrEmpty(t.ParentTeamId) ? "" : "↳ ";
            var orgName = _orgs.FirstOrDefault(o => o.Id == t.OrgId && o.ServerId == t.ServerId)?.Name ?? "Organization";
            var srvPart = string.IsNullOrWhiteSpace(t.ServerLabel) ? "" : $" · {t.ServerLabel}";
            MainContentPanel.Children.Add(MakeRowCard(
                $"{indent}{t.Name} ({t.Role})",
                $"{orgName}{srvPart} · Team Vault",
                p,
                ("Switch Vault", () => { _activeVaultScope = captured.VaultScope; RebuildVaultSelector(); _currentSection = "Hosts"; RenderSection(); })));
        }
    }

    private static string SlugifyCloudName(string? raw)
    {
        var sb = new System.Text.StringBuilder();
        var prevDash = true;
        foreach (var ch in (raw ?? "").ToLowerInvariant())
        {
            if ((ch >= 'a' && ch <= 'z') || (ch >= '0' && ch <= '9'))
            {
                sb.Append(ch);
                prevDash = false;
            }
            else if (!prevDash)
            {
                sb.Append('-');
                prevDash = true;
            }
        }
        return sb.ToString().Trim('-');
    }

    private async Task<(bool ok, bool authExpired, string? rawJson, string error)> ExecuteCloudMutationWithRefreshAsync(
        Func<string, string, string?> invoke,
        string? serverId = null)
    {
        string origin;
        string? token;
        string? refreshTok;
        if (!string.IsNullOrEmpty(serverId))
        {
            var srv = _linkedServers.FirstOrDefault(s => s.Id == serverId);
            if (srv is null) return (false, false, null, "Linked server not found.");
            origin = srv.Origin;
            token = GetVaultSecret("cloud", $"linked:{serverId}:access-token");
            refreshTok = GetVaultSecret("cloud", $"linked:{serverId}:refresh-token");
            if (string.IsNullOrWhiteSpace(token))
                return (false, true, null, $"Sign in to {srv.Label} first.");
        }
        else
        {
            origin = _serverOrigin;
            token = _accessToken;
            refreshTok = _refreshToken;
            if (string.IsNullOrWhiteSpace(token))
                return (false, true, null, "Sign in to TermBase Cloud first.");
        }

        static (bool ok, bool authExpired, string error) InspectCloudResponse(string? raw)
        {
            if (string.IsNullOrWhiteSpace(raw))
                return (false, false, "Empty response from server");
            try
            {
                using var doc = JsonDocument.Parse(raw);
                var r = doc.RootElement;
                if (r.ValueKind == JsonValueKind.Object && r.TryGetProperty("ok", out var okEl) && okEl.ValueKind == JsonValueKind.False)
                {
                    var err = GetStr(r, "error", GetStr(r, "detail", "Request failed"));
                    var isAuth = err.Contains("401", StringComparison.OrdinalIgnoreCase)
                        || err.Contains("unauthorized", StringComparison.OrdinalIgnoreCase)
                        || err.Contains("expired", StringComparison.OrdinalIgnoreCase)
                        || err.Contains("invalid token", StringComparison.OrdinalIgnoreCase);
                    return (false, isAuth, err);
                }
                if (r.ValueKind == JsonValueKind.Object && r.TryGetProperty("status", out var stEl) && stEl.ValueKind == JsonValueKind.Number && stEl.GetInt32() >= 400)
                {
                    var st = stEl.GetInt32();
                    var detail = GetStr(r, "detail", GetStr(r, "title", $"HTTP {st}"));
                    return (false, st == 401, detail);
                }
                return (true, false, "");
            }
            catch (Exception ex)
            {
                return (false, false, ex.Message);
            }
        }

        var outcome = await Task.Run(() =>
        {
            var activeToken = token!;
            string? rotatedAccess = null;
            string? rotatedRefresh = null;

            var raw = invoke(origin, activeToken);
            var parsed = InspectCloudResponse(raw);

            if (!parsed.ok && parsed.authExpired && !string.IsNullOrWhiteSpace(refreshTok))
            {
                var refRaw = NativeBridge.ConsumeString(NativeBridge.OAuthRefreshJson(origin, "termbase-windows", refreshTok));
                if (!string.IsNullOrWhiteSpace(refRaw))
                {
                    try
                    {
                        using var rdoc = JsonDocument.Parse(refRaw);
                        var rr = rdoc.RootElement;
                        if (rr.TryGetProperty("access_token", out var atEl) && atEl.ValueKind == JsonValueKind.String)
                        {
                            var nextAccess = atEl.GetString();
                            var nextRefresh = rr.TryGetProperty("refresh_token", out var rtEl) && rtEl.ValueKind == JsonValueKind.String
                                ? rtEl.GetString()
                                : null;
                            if (!string.IsNullOrWhiteSpace(nextAccess))
                            {
                                activeToken = nextAccess;
                                rotatedAccess = nextAccess;
                                rotatedRefresh = nextRefresh;
                                raw = invoke(origin, activeToken);
                                parsed = InspectCloudResponse(raw);
                            }
                        }
                    }
                    catch { }
                }
            }

            return (parsed.ok, parsed.authExpired, raw, parsed.error, rotatedAccess, rotatedRefresh);
        });

        if (!string.IsNullOrWhiteSpace(outcome.rotatedAccess))
        {
            if (!string.IsNullOrEmpty(serverId))
                SetVaultSecret("cloud", $"linked:{serverId}:access-token", outcome.rotatedAccess);
            else
            {
                _accessToken = outcome.rotatedAccess;
                SetVaultSecret("cloud", "oauth-access-token", outcome.rotatedAccess);
            }
        }
        if (!string.IsNullOrWhiteSpace(outcome.rotatedRefresh))
        {
            if (!string.IsNullOrEmpty(serverId))
                SetVaultSecret("cloud", $"linked:{serverId}:refresh-token", outcome.rotatedRefresh);
            else
            {
                _refreshToken = outcome.rotatedRefresh;
                SetVaultSecret("cloud", "oauth-refresh-token", outcome.rotatedRefresh);
            }
        }

        if (!outcome.ok && outcome.authExpired && string.IsNullOrEmpty(serverId))
        {
            _syncState = "expired";
            _syncErrorMessage = "Your sign-in session expired. Sign in again to continue.";
            RefreshAccountCardChrome();
        }

        return (outcome.ok, outcome.authExpired, outcome.raw, outcome.error);
    }

    private async Task ShowConnectServerDialogAsync()
    {
        if (string.IsNullOrWhiteSpace(_accessToken))
        {
            ShowToast("Sign in to your primary TermBase account first.");
            await ShowAccountModalAsync();
            return;
        }
        var urlBox = new TextBox { Header = "Self-Hosted Server URL", PlaceholderText = "https://termbase.company.internal" };
        var labelBox = new TextBox { Header = "Display Name (optional)", PlaceholderText = "Dhivehi Insurance Vault" };
        var incPersonalBox = new CheckBox { Content = "Also sync this server's Personal Vault (off by default — Primary owns Personal Vault)", IsChecked = false };
        var connectBody = new StackPanel
        {
            Spacing = 10,
            Children =
            {
                new TextBlock
                {
                    Text = "Saved to your primary account so every macOS, Windows, and Linux device checks it automatically. OAuth tokens stay strictly on each device.",
                    TextWrapping = TextWrapping.Wrap,
                    FontSize = 12,
                    Foreground = PureNeutralTokens.Brush(CurrentPalette.Muted),
                },
                urlBox,
                labelBox,
                incPersonalBox,
            },
        };
        if (await ShowOverlayModalAsync(
            title: "Connect Self-Hosted Server",
            content: connectBody,
            primaryText: "Save & Check",
            closeText: "Cancel",
            width: 500) != ContentDialogResult.Primary || string.IsNullOrWhiteSpace(urlBox.Text)) return;

        var rawUrl = urlBox.Text.Trim();
        var rawLabel = labelBox.Text?.Trim() ?? "";
        var incPv = incPersonalBox.IsChecked == true;

        var res = await ExecuteCloudMutationWithRefreshAsync((origin, tok) =>
            NativeBridge.ConsumeString(NativeBridge.CloudAddLinkedServerJson(origin, tok, rawUrl, rawLabel, incPv ? (byte)1 : (byte)0)));
        if (!res.ok)
        {
            ShowToast($"Could not save server: {res.error}");
            if (res.authExpired) await ShowAccountModalAsync();
            return;
        }

        string? savedId = null;
        string savedOrigin = rawUrl;
        string savedLabel = string.IsNullOrWhiteSpace(rawLabel) ? rawUrl : rawLabel;
        if (!string.IsNullOrWhiteSpace(res.rawJson))
        {
            try
            {
                using var doc = JsonDocument.Parse(res.rawJson);
                savedId = GetStr(doc.RootElement, "id");
                savedOrigin = GetStr(doc.RootElement, "origin", rawUrl);
                savedLabel = GetStr(doc.RootElement, "label", savedLabel);
            }
            catch { }
        }

        ShowToast($"Saved '{savedLabel}' to account — checking reachability…");
        await RefreshCloudWorkspaceAsync(interactive: false, waitIfInFlight: true);
        var added = _linkedServers.FirstOrDefault(s => s.Id == savedId || string.Equals(s.Origin, savedOrigin, StringComparison.OrdinalIgnoreCase));
        if (added is not null && added.Reachable && !added.SignedIn)
        {
            await SignInLinkedServerAsync(added.Id);
        }
        else if (added is not null && !added.Reachable)
        {
            ShowToast($"'{added.Label}' saved — currently {added.ReachabilityLabel} (VPN or corporate LAN may be required).");
        }
    }

    private async Task SignInLinkedServerAsync(string serverId)
    {
        var srv = _linkedServers.FirstOrDefault(s => s.Id == serverId);
        if (srv is null) return;
        ShowToast($"Opening browser to sign in to {srv.Label}…");
        using var cts = new CancellationTokenSource(TimeSpan.FromMinutes(3));
        var res = await OAuthLoopbackService.SignInInteractiveAsync(srv.Origin, null, cts.Token);
        if (res.Ok && !string.IsNullOrWhiteSpace(res.AccessToken))
        {
            SetVaultSecret("cloud", $"linked:{srv.Id}:access-token", res.AccessToken);
            if (!string.IsNullOrWhiteSpace(res.RefreshToken))
                SetVaultSecret("cloud", $"linked:{srv.Id}:refresh-token", res.RefreshToken);
            ShowToast($"Signed in to {srv.Label} — syncing vaults…");
            await RefreshCloudWorkspaceAsync(interactive: true, waitIfInFlight: true);
        }
        else
        {
            ShowToast($"Sign-in to {srv.Label} failed: {res.Error ?? "Cancelled"}");
        }
    }

    private async Task ShowLinkedServerTokenDialogAsync(LinkedServerRecord srv)
    {
        var tokenBox = new PasswordBox { Header = $"Desktop Access Token ({srv.Label})", PlaceholderText = "Paste bearer token from self-hosted web portal…" };
        if (await ShowOverlayModalAsync(
            title: $"Sign In to {srv.Label}",
            content: new StackPanel { Spacing = 8, Children = { tokenBox } },
            primaryText: "Connect Token",
            closeText: "Cancel",
            width: 460) != ContentDialogResult.Primary || string.IsNullOrWhiteSpace(tokenBox.Password)) return;
        SetVaultSecret("cloud", $"linked:{srv.Id}:access-token", tokenBox.Password.Trim());
        DeleteVaultSecret("cloud", $"linked:{srv.Id}:refresh-token");
        ShowToast($"Token saved for {srv.Label} — syncing…");
        await RefreshCloudWorkspaceAsync(interactive: true, waitIfInFlight: true);
    }

    private async Task ToggleLinkedServerPersonalVaultAsync(LinkedServerRecord srv)
    {
        var next = !srv.IncludePersonalVault;
        var res = await ExecuteCloudMutationWithRefreshAsync((origin, tok) =>
            NativeBridge.ConsumeString(NativeBridge.CloudUpdateLinkedServerJson(origin, tok, srv.Id, null, next ? (sbyte)1 : (sbyte)0)));
        if (!res.ok)
        {
            ShowToast($"Could not update server: {res.error}");
            return;
        }
        ShowToast(next ? $"Personal Vault enabled for {srv.Label}" : $"{srv.Label} scoped to Organizations & Teams");
        await RefreshCloudWorkspaceAsync(interactive: false, waitIfInFlight: true);
    }

    private void SignOutLinkedServer(string serverId)
    {
        DeleteVaultSecret("cloud", $"linked:{serverId}:access-token");
        DeleteVaultSecret("cloud", $"linked:{serverId}:refresh-token");
        _orgs.RemoveAll(o => o.ServerId == serverId);
        _teams.RemoveAll(t => t.ServerId == serverId);
        _invitations.RemoveAll(i => i.ServerId == serverId);
        _syncScopes.RemoveAll(s => s.ServerId == serverId);
        var idx = _linkedServers.FindIndex(s => s.Id == serverId);
        if (idx >= 0)
        {
            var cur = _linkedServers[idx];
            _linkedServers[idx] = cur with { SignedIn = false, AccountEmail = null, AuthExpired = false, ReachabilityLabel = cur.Reachable ? "Sign in required" : cur.ReachabilityLabel };
        }
        if (_activeVaultScope.StartsWith($"server:{serverId}::", StringComparison.Ordinal))
            _activeVaultScope = "personal";
        SavePersistedCloudCache();
        RebuildVaultSelector();
        RebuildSidebarNavigation();
        RenderActiveWorkspace();
        ShowToast("Signed out of self-hosted server");
    }

    private async Task RemoveLinkedServerAsync(LinkedServerRecord srv)
    {
        var res = await ExecuteCloudMutationWithRefreshAsync((origin, tok) =>
            NativeBridge.ConsumeString(NativeBridge.CloudDeleteLinkedServerJson(origin, tok, srv.Id)));
        if (!res.ok)
        {
            ShowToast($"Could not remove server: {res.error}");
            return;
        }
        SignOutLinkedServer(srv.Id);
        _linkedServers.RemoveAll(s => s.Id == srv.Id);
        SavePersistedCloudCache();
        RebuildVaultSelector();
        RenderActiveWorkspace();
        ShowToast($"Removed '{srv.Label}' from your account");
    }

    private async Task ShowCreateOrgDialogAsync()
    {
        if (string.IsNullOrWhiteSpace(_accessToken)) return;
        var signedInLinked = _linkedServers.Where(s => s.SignedIn).ToList();
        ComboBox? serverCombo = null;
        if (signedInLinked.Count > 0)
        {
            serverCombo = new ComboBox { Header = "Server", HorizontalAlignment = HorizontalAlignment.Stretch };
            serverCombo.Items.Add(new ComboBoxItem { Content = $"{PrimaryServerDisplayName} (Primary)", Tag = "" });
            foreach (var s in signedInLinked)
                serverCombo.Items.Add(new ComboBoxItem { Content = $"{s.Label} ({s.Origin})", Tag = s.Id });
            serverCombo.SelectedIndex = 0;
        }
        var nameBox = new TextBox { Header = "Organization Name", PlaceholderText = "Acme Engineering" };
        var slugBox = new TextBox { Header = "Slug", PlaceholderText = "acme-engineering" };
        var slugEditedManually = false;
        slugBox.TextChanged += (_, _) =>
        {
            if (slugBox.FocusState != FocusState.Unfocused) slugEditedManually = !string.IsNullOrWhiteSpace(slugBox.Text);
        };
        nameBox.TextChanged += (_, _) =>
        {
            if (!slugEditedManually) slugBox.Text = SlugifyCloudName(nameBox.Text);
        };
        var bodyPanel = new StackPanel { Spacing = 10 };
        if (serverCombo is not null) bodyPanel.Children.Add(serverCombo);
        bodyPanel.Children.Add(nameBox);
        bodyPanel.Children.Add(slugBox);
        if (await ShowOverlayModalAsync(
            title: "New Organization",
            content: bodyPanel,
            primaryText: "Create Organization",
            closeText: "Cancel",
            width: 460) != ContentDialogResult.Primary || string.IsNullOrWhiteSpace(nameBox.Text)) return;

        var targetServerId = (serverCombo?.SelectedItem as ComboBoxItem)?.Tag as string;
        if (string.IsNullOrWhiteSpace(targetServerId)) targetServerId = null;
        var targetSrv = targetServerId is not null ? _linkedServers.FirstOrDefault(s => s.Id == targetServerId) : null;

        var orgName = nameBox.Text.Trim();
        var orgSlug = SlugifyCloudName(string.IsNullOrWhiteSpace(slugBox.Text) ? orgName : slugBox.Text);
        if (orgSlug.Length < 2)
        {
            ShowToast("Organization slug must be at least 2 alphanumeric characters.");
            return;
        }

        var res = await ExecuteCloudMutationWithRefreshAsync((origin, tok) =>
            NativeBridge.ConsumeString(NativeBridge.CloudCreateOrgJson(origin, tok, orgName, orgSlug)), targetServerId);
        if (!res.ok)
        {
            ShowToast($"Could not create organization: {res.error}");
            if (res.authExpired && targetServerId is null) await ShowAccountModalAsync();
            return;
        }

        // Immediately reflect the newly created org in UI & vault switcher before background refresh finishes
        if (!string.IsNullOrWhiteSpace(res.rawJson))
        {
            try
            {
                using var doc = JsonDocument.Parse(res.rawJson);
                var r = doc.RootElement;
                var oid = GetStr(r, "id");
                var oname = GetStr(r, "name", orgName);
                var oslug = GetStr(r, "slug", orgSlug);
                var orole = GetStr(r, "caller_role", GetStr(r, "role", "owner"));
                if (!string.IsNullOrEmpty(oid))
                {
                    _orgs.RemoveAll(o => o.Id == oid && o.ServerId == targetServerId);
                    _orgs.Add(new CloudOrgRecord(oid, oname, oslug, orole, targetServerId, targetSrv?.Label, targetSrv?.Origin));
                    _selectedOrgId = oid;
                    SavePersistedCloudCache();
                    RebuildVaultSelector();
                    RebuildSidebarNavigation();
                    RenderActiveWorkspace();
                }
            }
            catch { }
        }

        ShowToast($"Created organization '{orgName}'");
        await RefreshCloudWorkspaceAsync(interactive: false, waitIfInFlight: true);
    }

    private async Task ShowCreateTeamDialogAsync()
    {
        if (string.IsNullOrWhiteSpace(_accessToken) || _orgs.Count == 0) return;
        var orgCombo = new ComboBox { Header = "Organization", HorizontalAlignment = HorizontalAlignment.Stretch };
        foreach (var o in _orgs)
        {
            var lbl = string.IsNullOrWhiteSpace(o.ServerLabel) ? o.Name : $"{o.Name} ({o.ServerLabel})";
            orgCombo.Items.Add(new ComboBoxItem { Content = lbl, Tag = o });
        }
        orgCombo.SelectedIndex = 0;
        var nameBox = new TextBox { Header = "Team Name", PlaceholderText = "Platform SRE" };
        var slugBox = new TextBox { Header = "Slug", PlaceholderText = "platform-sre" };
        var slugEditedManually = false;
        slugBox.TextChanged += (_, _) =>
        {
            if (slugBox.FocusState != FocusState.Unfocused) slugEditedManually = !string.IsNullOrWhiteSpace(slugBox.Text);
        };
        nameBox.TextChanged += (_, _) =>
        {
            if (!slugEditedManually) slugBox.Text = SlugifyCloudName(nameBox.Text);
        };
        if (await ShowOverlayModalAsync(
            title: "New Team",
            content: new StackPanel { Spacing = 10, Children = { orgCombo, nameBox, slugBox } },
            primaryText: "Create Team",
            closeText: "Cancel",
            width: 460) != ContentDialogResult.Primary || string.IsNullOrWhiteSpace(nameBox.Text)) return;

        var selectedOrg = (orgCombo.SelectedItem as ComboBoxItem)?.Tag as CloudOrgRecord ?? _orgs[0];
        var teamName = nameBox.Text.Trim();
        var teamSlug = SlugifyCloudName(string.IsNullOrWhiteSpace(slugBox.Text) ? teamName : slugBox.Text);
        if (teamSlug.Length < 2)
        {
            ShowToast("Team slug must be at least 2 alphanumeric characters.");
            return;
        }

        var res = await ExecuteCloudMutationWithRefreshAsync((origin, tok) =>
            NativeBridge.ConsumeString(NativeBridge.CloudCreateTeamJson(origin, tok, selectedOrg.Id, teamName, teamSlug, null)), selectedOrg.ServerId);
        if (!res.ok)
        {
            ShowToast($"Could not create team: {res.error}");
            if (res.authExpired && selectedOrg.ServerId is null) await ShowAccountModalAsync();
            return;
        }

        if (!string.IsNullOrWhiteSpace(res.rawJson))
        {
            try
            {
                using var doc = JsonDocument.Parse(res.rawJson);
                var r = doc.RootElement;
                var tid = GetStr(r, "id");
                var tname = GetStr(r, "name", teamName);
                var trole = GetStr(r, "caller_role", GetStr(r, "role", "owner"));
                var pid = r.TryGetProperty("parent_team_id", out var pEl) && pEl.ValueKind == JsonValueKind.String ? pEl.GetString() : null;
                if (!string.IsNullOrEmpty(tid))
                {
                    _teams.RemoveAll(t => t.Id == tid && t.ServerId == selectedOrg.ServerId);
                    _teams.Add(new CloudTeamRecord(tid, selectedOrg.Id, pid, tname, trole, selectedOrg.ServerId, selectedOrg.ServerLabel, selectedOrg.ServerOrigin));
                    SavePersistedCloudCache();
                    RebuildVaultSelector();
                    RebuildSidebarNavigation();
                    RenderActiveWorkspace();
                }
            }
            catch { }
        }

        ShowToast($"Created team '{teamName}'");
        await RefreshCloudWorkspaceAsync(interactive: false, waitIfInFlight: true);
    }

    // ─── Toolbar & Header Event Handlers ───────────────────────────────────────
    private void ToggleSidebar()
    {
        var visible = SidebarPane.Visibility == Visibility.Visible;
        SidebarPane.Visibility = visible ? Visibility.Collapsed : Visibility.Visible;
        SidebarColumn.Width = visible ? new GridLength(0) : new GridLength(228);
    }

    private void OnToggleSidebarClick(object sender, RoutedEventArgs e) => ToggleSidebar();
    private void OnVaultsTabClick(object sender, RoutedEventArgs e) => SelectTab(null);
    private void OnNewLocalShellClick(object sender, RoutedEventArgs e) => OpenLocalShellTab();
    private void OnSignOutClick(object sender, RoutedEventArgs e) => SignOutAccount();
    private void OnSearchChanged(object sender, TextChangedEventArgs e)
    {
        if (!_uiReady) return;
        RenderSection();
    }
    private async void OnNewHostClick(object sender, RoutedEventArgs e) => await ShowHostEditorDialogAsync(null);
    private async void OnNewGroupClick(object sender, RoutedEventArgs e) => await ShowGroupEditorDialogAsync(null);
    private async void OnImportHostsClick(object sender, RoutedEventArgs e) => await ShowImportWizardDialogAsync();
    private async void OnOpenPaletteClick(object sender, RoutedEventArgs e) => await ShowCommandPaletteAsync();
    private async void OnOpenAiClick(object sender, RoutedEventArgs e) => await ShowAiComposerDialogAsync(_openTabs.FirstOrDefault(t => t.Id == _activeTabId));
    private async void OnOpenMcpClick(object sender, RoutedEventArgs e) => await ShowMcpServerDialogAsync();
    private async void OnOpenAccountClick(object sender, RoutedEventArgs e) => await ShowAccountModalAsync();
    private async void OnSyncNowClick(object sender, RoutedEventArgs e) => await TriggerManualSyncAsync();
    private void OnCheckUpdatesClick(object sender, RoutedEventArgs e)
    {
        OpenSoftwareUpdatesModal();
    }

    private void SyncViewModeSegmentChrome()
    {
        if (ViewModeSegmentBorder is null) return;
        var p = CurrentPalette;
        ViewModeSegmentBorder.Background = PureNeutralTokens.Brush(p.Canvas);
        ViewModeSegmentBorder.BorderBrush = PureNeutralTokens.Brush(p.Border);
        GridModeBtn.Background = PureNeutralTokens.Brush(_cardGridMode ? p.ActiveTab : "00000000");
        GridModeBtn.Foreground = PureNeutralTokens.Brush(_cardGridMode ? p.BrandEmerald : p.Muted);
        ListModeBtn.Background = PureNeutralTokens.Brush(!_cardGridMode ? p.ActiveTab : "00000000");
        ListModeBtn.Foreground = PureNeutralTokens.Brush(!_cardGridMode ? p.BrandEmerald : p.Muted);
    }

    private void OnGridViewClick(object sender, RoutedEventArgs e)
    {
        if (_cardGridMode) return;
        _cardGridMode = true;
        SyncViewModeSegmentChrome();
        RenderSection();
    }

    private void OnListViewClick(object sender, RoutedEventArgs e)
    {
        if (!_cardGridMode) return;
        _cardGridMode = false;
        SyncViewModeSegmentChrome();
        RenderSection();
    }

    private async void OnPrimaryAddClick(object sender, RoutedEventArgs e)
    {
        switch (_currentSection)
        {
            case "Keychain": await ShowKeychainEditorDialogAsync(null); break;
            case "Port Forwarding": await ShowTunnelEditorDialogAsync(null); break;
            case "Snippets": await ShowSnippetEditorDialogAsync(null); break;
            case "Workspaces": await ShowWorkspaceEditorDialogAsync(null); break;
            case "Org & Team Vaults": await ShowCreateOrgDialogAsync(); break;
            default: await ShowHostEditorDialogAsync(null); break;
        }
    }

    // ─── Signed Ed25519 OTA Self-Updater (1:1 macOS Parity) ────────────────────
    private void OpenSoftwareUpdatesModal()
    {
        ShowSoftwareUpdatesModal();
        if (_otaPhase is OtaUpdatePhase.Idle or OtaUpdatePhase.UpToDate or OtaUpdatePhase.Disabled or OtaUpdatePhase.Failed)
        {
            _ = CheckForUpdatesAsync(interactive: false);
        }
    }

    private void RefreshOtaCompactIndicator()
    {
        var p = CurrentPalette;
        switch (_otaPhase)
        {
            case OtaUpdatePhase.Checking:
                OtaStatusText.Text = "Checking for updates…";
                OtaStatusText.Foreground = PureNeutralTokens.Brush(p.Muted);
                break;
            case OtaUpdatePhase.Available when _otaCheckResult is not null:
                OtaStatusText.Text = $"Update v{_otaCheckResult.LatestVersion} (b{_otaCheckResult.BuildNumber})";
                OtaStatusText.Foreground = PureNeutralTokens.Brush(p.BrandEmerald);
                break;
            case OtaUpdatePhase.Downloading:
                OtaStatusText.Text = $"Downloading {(int)Math.Round(_otaDownloadProgress * 100)}%";
                OtaStatusText.Foreground = PureNeutralTokens.Brush(p.BrandEmerald);
                break;
            case OtaUpdatePhase.Verifying:
                OtaStatusText.Text = "Verifying update…";
                OtaStatusText.Foreground = PureNeutralTokens.Brush(p.BrandEmerald);
                break;
            case OtaUpdatePhase.ReadyToInstall when _otaCheckResult is not null:
                OtaStatusText.Text = $"Install v{_otaCheckResult.LatestVersion} (b{_otaCheckResult.BuildNumber}) ↻";
                OtaStatusText.Foreground = PureNeutralTokens.Brush(p.BrandEmerald);
                break;
            case OtaUpdatePhase.Disabled:
                OtaStatusText.Text = $"v{AppVersion} · Managed";
                OtaStatusText.Foreground = PureNeutralTokens.Brush(p.Muted);
                break;
            case OtaUpdatePhase.Failed:
                OtaStatusText.Text = "Update check failed";
                OtaStatusText.Foreground = PureNeutralTokens.Brush("#E5484D");
                break;
            case OtaUpdatePhase.UpToDate:
                OtaStatusText.Text = $"✓ v{AppVersion} (b{AppBuildNumber})";
                OtaStatusText.Foreground = PureNeutralTokens.Brush(p.BrandEmerald);
                break;
            default:
                OtaStatusText.Text = $"v{AppVersion} (b{AppBuildNumber})";
                OtaStatusText.Foreground = PureNeutralTokens.Brush(p.Muted);
                break;
        }
    }

    private async Task CheckForUpdatesAsync(bool interactive)
    {
        if (_otaCheckInFlight) return;
        if (_otaPhase is OtaUpdatePhase.Downloading or OtaUpdatePhase.Verifying or OtaUpdatePhase.ReadyToInstall)
        {
            if (interactive) ShowSoftwareUpdatesModal();
            return;
        }

        _otaCheckInFlight = true;
        if (interactive)
        {
            ShowSoftwareUpdatesModal();
        }
        if (interactive || _otaModalVisible)
        {
            _otaPhase = OtaUpdatePhase.Checking;
            RefreshOtaCompactIndicator();
            RefreshSoftwareUpdatesModalView();
        }

        try
        {
            var result = await TermBaseUpdaterService.CheckForUpdatesAsync(_serverOrigin, AppVersion, AppBuildNumber);
            _otaCheckResult = result;
            if (result.UpdatesDisabled)
            {
                _otaPhase = OtaUpdatePhase.Disabled;
                _otaErrorMessage = string.IsNullOrWhiteSpace(result.Message)
                    ? "Updates are managed by your administrator on this server."
                    : result.Message;
            }
            else if (result.UpdateAvailable && result.Artifact is not null)
            {
                _otaPhase = OtaUpdatePhase.Available;
                _otaErrorMessage = "";
            }
            else
            {
                _otaPhase = OtaUpdatePhase.UpToDate;
                _otaErrorMessage = "";
            }
        }
        catch (Exception ex)
        {
            if (interactive || _otaModalVisible)
            {
                _otaPhase = OtaUpdatePhase.Failed;
                _otaErrorMessage = ex.Message;
            }
        }
        finally
        {
            _otaCheckInFlight = false;
            RefreshOtaCompactIndicator();
            RefreshSoftwareUpdatesModalView();
        }
    }

    private async Task DownloadAndStageUpdateAsync()
    {
        if (_otaPhase != OtaUpdatePhase.Available || _otaCheckResult is null) return;
        var check = _otaCheckResult;
        _otaPhase = OtaUpdatePhase.Downloading;
        _otaDownloadProgress = 0.0;
        _otaBytesReceived = 0;
        _otaTotalBytes = check.Artifact?.SizeBytes ?? 0;
        _otaVerifyStage = "";
        _otaErrorMessage = "";
        RefreshOtaCompactIndicator();
        RefreshSoftwareUpdatesModalView();

        try
        {
            var stagedPath = await TermBaseUpdaterService.DownloadAndStageUpdateAsync(
                check,
                AppVersion,
                onProgress: (frac, recv, total) =>
                {
                    DispatcherQueue.TryEnqueue(() =>
                    {
                        _otaDownloadProgress = frac;
                        _otaBytesReceived = recv;
                        _otaTotalBytes = total;
                        if (_otaPhase == OtaUpdatePhase.Downloading)
                        {
                            RefreshOtaCompactIndicator();
                            UpdateSoftwareUpdatesDownloadProgress();
                        }
                    });
                },
                onStage: stage =>
                {
                    DispatcherQueue.TryEnqueue(() =>
                    {
                        _otaPhase = OtaUpdatePhase.Verifying;
                        _otaVerifyStage = stage;
                        RefreshOtaCompactIndicator();
                        RefreshSoftwareUpdatesModalView();
                    });
                });

            _otaStagedPath = stagedPath;
            _otaPhase = OtaUpdatePhase.ReadyToInstall;
            RefreshOtaCompactIndicator();
            RefreshSoftwareUpdatesModalView();
        }
        catch (Exception ex)
        {
            _otaPhase = OtaUpdatePhase.Failed;
            _otaErrorMessage = ex.Message;
            RefreshOtaCompactIndicator();
            RefreshSoftwareUpdatesModalView();
        }
    }

    private void InstallStagedUpdateAndQuit()
    {
        if (_otaPhase != OtaUpdatePhase.ReadyToInstall || string.IsNullOrWhiteSpace(_otaStagedPath)) return;
        try
        {
            _isInstallingUpdate = true;
            _closingConfirmed = true;
            CloseFloatingOverlay();
            TeardownAllRuntimeResources();
            TermBaseUpdaterService.LaunchSelfInstallAndRelaunch(_otaStagedPath);
            Close();
            Application.Current.Exit();
            Environment.Exit(0);
        }
        catch (Exception ex)
        {
            _isInstallingUpdate = false;
            _closingConfirmed = false;
            _otaPhase = OtaUpdatePhase.Failed;
            _otaErrorMessage = ex.Message;
            RefreshOtaCompactIndicator();
            ShowSoftwareUpdatesModal();
        }
    }

    // ─── Shared UI & JSON Helpers ──────────────────────────────────────────────
    private Border MakeProtocolBadge(string proto) => new()
    {
        Width = 30,
        Height = 26,
        CornerRadius = new CornerRadius(6),
        Background = PureNeutralTokens.Brush(PureNeutralTokens.ProtocolBadgeHex(proto)),
        VerticalAlignment = VerticalAlignment.Center,
        Child = new TextBlock
        {
            Text = PureNeutralTokens.ProtocolShortCode(proto),
            Foreground = PureNeutralTokens.Brush("#FFFFFF"),
            FontFamily = new FontFamily("Cascadia Mono, Consolas"),
            FontSize = 10.5,
            FontWeight = Microsoft.UI.Text.FontWeights.Bold,
            HorizontalAlignment = HorizontalAlignment.Center,
            VerticalAlignment = VerticalAlignment.Center,
        },
    };

    private Border MakeRowCard(string title, string subtitle, ThemePalette p, params (string label, Action action)[] buttons)
    {
        var g = new Grid { ColumnSpacing = 10 };
        g.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        g.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

        var info = new StackPanel { Spacing = 2, VerticalAlignment = VerticalAlignment.Center };
        info.Children.Add(new TextBlock { Text = title, Foreground = PureNeutralTokens.Brush(p.Text), FontSize = 13, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold });
        info.Children.Add(new TextBlock { Text = subtitle, Foreground = PureNeutralTokens.Brush(p.Muted), FontFamily = new FontFamily("Cascadia Mono, Consolas"), FontSize = 11, TextTrimming = TextTrimming.CharacterEllipsis });
        g.Children.Add(info);

        var btns = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 6, VerticalAlignment = VerticalAlignment.Center };
        foreach (var (bLbl, bAct) in buttons)
        {
            var captured = bAct;
            var isPrimary = bLbl is "Connect" or "Start" or "Run" or "Accept";
            var isDanger = bLbl is "Delete" or "Forget" or "Stop";
            var btn = new Button
            {
                Content = bLbl,
                FontSize = 11,
                Padding = new Thickness(9, 4, 9, 4),
                Background = PureNeutralTokens.Brush(isPrimary ? p.BrandEmerald : p.Zebra),
                Foreground = PureNeutralTokens.Brush(isPrimary ? p.PrimaryButtonFg : (isDanger ? "#E5484D" : p.Text)),
                BorderBrush = PureNeutralTokens.Brush(p.Border),
            };
            btn.Click += (_, _) => captured();
            btns.Children.Add(btn);
        }
        Grid.SetColumn(btns, 1);
        g.Children.Add(btns);

        return new Border
        {
            Background = PureNeutralTokens.Brush(p.Panel),
            BorderBrush = PureNeutralTokens.Brush(p.Border),
            BorderThickness = new Thickness(1),
            CornerRadius = new CornerRadius(9),
            Padding = new Thickness(12, 9, 12, 9),
            Child = g,
        };
    }

    private Border MakeEmptyState(string title, string message, string ctaLabel, Action ctaAction)
    {
        var p = CurrentPalette;
        var sp = new StackPanel { Spacing = 8, HorizontalAlignment = HorizontalAlignment.Center };
        sp.Children.Add(new TextBlock { Text = title, Foreground = PureNeutralTokens.Brush(p.Text), FontSize = 14, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold, HorizontalAlignment = HorizontalAlignment.Center });
        sp.Children.Add(new TextBlock { Text = message, Foreground = PureNeutralTokens.Brush(p.Muted), FontSize = 12, TextWrapping = TextWrapping.Wrap, MaxWidth = 420, TextAlignment = TextAlignment.Center });
        var btn = new Button { Content = ctaLabel, Background = PureNeutralTokens.Brush(p.BrandEmerald), Foreground = PureNeutralTokens.Brush(p.PrimaryButtonFg), FontWeight = Microsoft.UI.Text.FontWeights.SemiBold, HorizontalAlignment = HorizontalAlignment.Center, Margin = new Thickness(0, 4, 0, 0) };
        btn.Click += (_, _) => ctaAction();
        sp.Children.Add(btn);
        return new Border
        {
            Background = PureNeutralTokens.Brush(p.Panel),
            BorderBrush = PureNeutralTokens.Brush(p.Border),
            BorderThickness = new Thickness(1),
            CornerRadius = new CornerRadius(10),
            Padding = new Thickness(24),
            Child = sp,
        };
    }

    private TextBlock MakeMutedText(string text) => new()
    {
        Text = text,
        Foreground = PureNeutralTokens.Brush(CurrentPalette.Muted),
        TextWrapping = TextWrapping.Wrap,
        FontSize = 12,
    };

    private static string GetStr(JsonElement el, string prop, string fallback = "")
        => el.ValueKind == JsonValueKind.Object && el.TryGetProperty(prop, out var v) && v.ValueKind == JsonValueKind.String
            ? v.GetString() ?? fallback
            : fallback;

    private static int GetInt(JsonElement el, string prop, int fallback = 0)
        => el.ValueKind == JsonValueKind.Object && el.TryGetProperty(prop, out var v) && v.ValueKind == JsonValueKind.Number && v.TryGetInt32(out var n)
            ? n
            : fallback;
}
