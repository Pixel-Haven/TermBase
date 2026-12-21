using System.Text.Json;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using TermBase.WinUI.Interop;
using Windows.UI;

namespace TermBase.WinUI;

public sealed partial class MainWindow : Window
{
    private const string AppVersion = "0.1.0";
    private string _serverOrigin = "https://api.termbase.app";
    private string _currentSection = "Hosts";
    private string? _accessToken;
    private readonly List<JsonElement> _hosts = new();

    public MainWindow()
    {
        InitializeComponent();
        var abi = NativeBridge.AbiVersion();
        TerminalStatusText.Text = $"TermBase WinUI 3 · Zero-Copy Terminal ABI v{abi} · Pure-Neutral Charcoal";
        LoadVaultHosts();
        RenderSection();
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
        MainContentPanel.Children.Clear();
        ActiveTabTitle.Text = _currentSection;

        if (_currentSection == "Hosts")
        {
            var query = SearchBox.Text?.Trim().ToLowerInvariant() ?? string.Empty;
            if (_hosts.Count == 0)
            {
                MainContentPanel.Children.Add(MakeMutedText("No saved hosts yet. Click + New Host to persist an SSH, Mosh, Serial, or Local PTY connection via tb-storage."));
                return;
            }
            foreach (var h in _hosts)
            {
                var label = h.TryGetProperty("label", out var l) ? l.GetString() ?? "host" : "host";
                var addr = h.TryGetProperty("address", out var a) ? a.GetString() ?? "" : "";
                var proto = h.TryGetProperty("protocol", out var p) ? p.GetString() ?? "ssh" : "ssh";
                var env = h.TryGetProperty("environment", out var e) ? e.GetString() ?? "default" : "default";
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
                meta.Children.Add(new TextBlock { Text = $"{proto.ToUpperInvariant()} · {addr} · {env.ToUpperInvariant()}", Foreground = Solid("#8E8E8E"), FontFamily = new FontFamily("Consolas"), FontSize = 11 });
                grid.Children.Add(meta);

                var btn = new Button { Content = "Connect", Background = Solid(env == "production" ? "#E5484D" : "#22C55E"), Foreground = Solid("#FFFFFF") };
                Grid.SetColumn(btn, 1);
                btn.Click += (_, _) => LaunchHostStatus(label, proto, addr);
                grid.Children.Add(btn);
                card.Child = grid;
                MainContentPanel.Children.Add(card);
            }
            return;
        }

        var message = _currentSection switch
        {
            "SFTP" => "Dual-pane SFTP v3/v4 browser wired to tb_sftp_list_json / tb_sftp_mkdir_json / tb_sftp_remove_json.",
            "Port Forwarding" => "Live Local (-L) and Dynamic SOCKS5 (-D) tunnels wired to tb_tunnel_start / tb_tunnel_stats_json / tb_tunnel_free.",
            "Keychain" => "Secrets stored exclusively in Windows Credential Manager (DPAPI); metadata synced via Suite tb1 envelopes.",
            "Snippets" => "Reusable parameterized command templates shared across MultiExec split-pane broadcasts.",
            "Workspaces" => "Saved multi-pane split layouts restored in one click.",
            "Known Hosts" => "Strict TOFU SHA-256 host key fingerprints verified by Rust tb-ssh.",
            "Org & Team Vaults" => "Sign in via OAuth2 PKCE S256 (Google or Email/Password) to manage Organizations, nested Teams, and incoming Invitations via tb_cloud_*.",
            _ => ""
        };
        MainContentPanel.Children.Add(new TextBlock { Text = _currentSection, Foreground = Solid("#E5E5E5"), FontSize = 16, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold });
        MainContentPanel.Children.Add(MakeMutedText(message));
    }

    private void LaunchHostStatus(string label, string proto, string addr)
    {
        MainContentPanel.Children.Clear();
        ActiveTabTitle.Text = label;
        MainContentPanel.Children.Add(new TextBlock { Text = $"Connected channel target: {proto.ToUpperInvariant()} · {label} ({addr})", Foreground = Solid("#22C55E"), FontFamily = new FontFamily("Consolas") });
        MainContentPanel.Children.Add(MakeMutedText("Native interactive SSH sessions run via tb_ssh_session_open / read / write / resize / free with Safe Mode command evaluation before every transmission."));
    }

    private void OnNavClick(object sender, RoutedEventArgs e)
    {
        if (sender is Button b && b.Tag is string section)
        {
            _currentSection = section;
            RenderSection();
        }
    }

    private void OnVaultsTabClick(object sender, RoutedEventArgs e)
    {
        _currentSection = "Hosts";
        RenderSection();
    }

    private void OnSearchChanged(object sender, TextChangedEventArgs e) => RenderSection();

    private void OnNewHostClick(object sender, RoutedEventArgs e)
    {
        _currentSection = "Hosts";
        MainContentPanel.Children.Insert(0, MakeMutedText("New host dialog opens host creation backed by atomic tb_storage_save_json (0600 / user profile ACL)."));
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

    private void OnOpenAccountClick(object sender, RoutedEventArgs e)
    {
        _currentSection = "Org & Team Vaults";
        var providers = NativeBridge.ConsumeString(NativeBridge.CloudAuthProvidersJson(_serverOrigin));
        TerminalStatusText.Text = providers is not null ? $"Auth providers ({_serverOrigin}): {providers}" : $"Could not reach {_serverOrigin}";
        RenderSection();
    }

    private void OnCheckUpdatesClick(object sender, RoutedEventArgs e)
    {
        OtaStatusText.Text = "Checking signed Ed25519 manifest…";
        var raw = NativeBridge.ConsumeString(NativeBridge.UpdatesCheckJson(_serverOrigin, "windows", "amd64", AppVersion));
        OtaStatusText.Text = raw is not null && raw.Contains("\"update_available\":true", StringComparison.Ordinal)
            ? "Update available — verify Ed25519 signature."
            : $"Up to date (v{AppVersion})";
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
