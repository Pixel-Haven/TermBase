using System.Diagnostics;
using System.Net.Sockets;
using System.Text.Json;
using System.Text.Json.Nodes;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using TermBase.WinUI.Interop;
using TermBase.WinUI.Models;
using TermBase.WinUI.Services;
using TermBase.WinUI.Theme;
using Windows.ApplicationModel.DataTransfer;
using Windows.Security.Credentials.UI;
using Windows.Storage.Pickers;
using WinRT.Interop;

namespace TermBase.WinUI;

public sealed partial class MainWindow
{
    private bool _dialogActive;

    private async Task<ContentDialogResult> ShowDialogSafeAsync(ContentDialog dialog)
    {
        if (RootGrid.XamlRoot is null || _dialogActive) return ContentDialogResult.None;
        _dialogActive = true;
        dialog.XamlRoot = RootGrid.XamlRoot;
        dialog.RequestedTheme = _isDarkTheme ? ElementTheme.Dark : ElementTheme.Light;
        try
        {
            return await dialog.ShowAsync();
        }
        finally
        {
            _dialogActive = false;
        }
    }

    // ─── 1. Command Palette (Ctrl+K) ───────────────────────────────────────────
    private async Task ShowCommandPaletteAsync()
    {
        var p = CurrentPalette;
        var root = new StackPanel { Spacing = 10, MinWidth = 500 };
        var queryBox = new TextBox
        {
            PlaceholderText = "Search hosts, snippets, workspaces, or commands…",
            Background = PureNeutralTokens.Brush(p.Canvas),
            Foreground = PureNeutralTokens.Brush(p.Text),
            BorderBrush = PureNeutralTokens.Brush(p.Border),
        };
        var resultsPanel = new StackPanel { Spacing = 4 };
        var scroll = new ScrollViewer { MaxHeight = 360, Content = resultsPanel };
        root.Children.Add(queryBox);
        root.Children.Add(scroll);

        var dialog = new ContentDialog
        {
            Title = "Command Palette",
            Content = root,
            CloseButtonText = "Esc",
        };

        Action? deferredAction = null;

        void Populate()
        {
            resultsPanel.Children.Clear();
            var q = queryBox.Text?.Trim().ToLowerInvariant() ?? "";

            // Matching Hosts
            var matchedHosts = _hosts.Where(h => MatchesActiveVault(h) && (string.IsNullOrEmpty(q)
                || GetStr(h, "label").Contains(q, StringComparison.OrdinalIgnoreCase)
                || GetStr(h, "address").Contains(q, StringComparison.OrdinalIgnoreCase)
                || GetStr(h, "protocol").Contains(q, StringComparison.OrdinalIgnoreCase))).Take(8).ToList();

            if (matchedHosts.Count > 0)
            {
                resultsPanel.Children.Add(MakeSectionLabel("HOSTS"));
                foreach (var h in matchedHosts)
                {
                    var captured = h;
                    var lbl = GetStr(h, "label", "Host");
                    var proto = GetStr(h, "protocol", "ssh");
                    var addr = GetStr(h, "address");
                    var row = new Grid { ColumnSpacing = 6, Padding = new Thickness(8, 5, 8, 5), Background = PureNeutralTokens.Brush(p.Zebra), CornerRadius = new CornerRadius(6) };
                    row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
                    row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
                    row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

                    var badge = MakeProtocolBadge(proto);
                    Grid.SetColumn(badge, 0);
                    var info = new StackPanel { VerticalAlignment = VerticalAlignment.Center };
                    info.Children.Add(new TextBlock { Text = lbl, Foreground = PureNeutralTokens.Brush(p.Text), FontSize = 12.5, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold });
                    info.Children.Add(new TextBlock { Text = $"{proto.ToUpperInvariant()} · {addr}", Foreground = PureNeutralTokens.Brush(p.Muted), FontFamily = new FontFamily("Cascadia Mono, Consolas"), FontSize = 10.5 });
                    Grid.SetColumn(info, 1);

                    var btns = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 4, VerticalAlignment = VerticalAlignment.Center };
                    var detB = new Button { Content = "Details", FontSize = 11, Padding = new Thickness(7, 2, 7, 2) };
                    detB.Click += (_, _) => { deferredAction = () => _ = ShowHostDetailsDialogAsync(captured); dialog.Hide(); };
                    var edB = new Button { Content = "Edit", FontSize = 11, Padding = new Thickness(7, 2, 7, 2) };
                    edB.Click += (_, _) => { deferredAction = () => _ = ShowHostEditorDialogAsync(captured); dialog.Hide(); };
                    var connB = new Button { Content = "Connect", FontSize = 11, Padding = new Thickness(8, 2, 8, 2), Background = PureNeutralTokens.Brush(p.BrandEmerald), Foreground = PureNeutralTokens.Brush(p.PrimaryButtonFg) };
                    connB.Click += (_, _) => { deferredAction = () => OpenHostTab(captured); dialog.Hide(); };
                    btns.Children.Add(detB);
                    btns.Children.Add(edB);
                    btns.Children.Add(connB);
                    Grid.SetColumn(btns, 2);

                    row.Children.Add(badge);
                    row.Children.Add(info);
                    row.Children.Add(btns);
                    resultsPanel.Children.Add(row);
                }
            }

            // Actions
            var actions = new (string title, string shortcut, Action run)[]
            {
                ("New Local Shell Tab", "Ctrl+T", () => OpenLocalShellTab()),
                ("New Host Connection…", "Ctrl+N", () => _ = ShowHostEditorDialogAsync(null)),
                ("Import Connections…", "Ctrl+Shift+I", () => _ = ShowImportWizardDialogAsync()),
                ("Inline AI Shell Composer", "Ctrl+Shift+K", () => _ = ShowAiComposerDialogAsync(_openTabs.FirstOrDefault(t => t.Id == _activeTabId))),
                ("Toggle Side Panel", "Ctrl+B", () => ToggleSidebar()),
                ("Split Active Terminal", "Ctrl+D", () => ToggleSplitOnActiveTab()),
                ("Open Dual-Pane SFTP", "", () => OpenSftpTab(null)),
                ("Account, Orgs & Cloud Sync…", "Ctrl+,", () => _ = ShowAccountModalAsync()),
                (_isDarkTheme ? "Switch to Light Mode" : "Switch to Dark Mode", "", () => ToggleTheme()),
                ("Check for Software Updates", "", () => _ = CheckForUpdatesAsync(interactive: true)),
            };
            var matchedActions = actions.Where(a => string.IsNullOrEmpty(q) || a.title.Contains(q, StringComparison.OrdinalIgnoreCase)).ToList();
            if (matchedActions.Count > 0)
            {
                resultsPanel.Children.Add(MakeSectionLabel("ACTIONS"));
                foreach (var act in matchedActions)
                {
                    var capturedRun = act.run;
                    var btn = new Button
                    {
                        HorizontalAlignment = HorizontalAlignment.Stretch,
                        HorizontalContentAlignment = HorizontalAlignment.Stretch,
                        Background = PureNeutralTokens.Brush(p.Panel),
                        BorderBrush = PureNeutralTokens.Brush(p.Border),
                        Padding = new Thickness(10, 6, 10, 6),
                    };
                    var g = new Grid();
                    g.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
                    g.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
                    g.Children.Add(new TextBlock { Text = act.title, Foreground = PureNeutralTokens.Brush(p.Text), FontSize = 12.5 });
                    var sc = new TextBlock { Text = act.shortcut, Foreground = PureNeutralTokens.Brush(p.Muted), FontFamily = new FontFamily("Cascadia Mono, Consolas"), FontSize = 11 };
                    Grid.SetColumn(sc, 1);
                    g.Children.Add(sc);
                    btn.Content = g;
                    btn.Click += (_, _) => { deferredAction = capturedRun; dialog.Hide(); };
                    resultsPanel.Children.Add(btn);
                }
            }
        }

        queryBox.TextChanged += (_, _) => Populate();
        Populate();

        await ShowDialogSafeAsync(dialog);
        deferredAction?.Invoke();
    }

    // ─── 2. Inline AI Shell Composer (Ctrl+Shift+K) ────────────────────────────
    private async Task ShowAiComposerDialogAsync(OpenWorkspaceTab? activeTab)
    {
        var p = CurrentPalette;
        var provider = GetVaultSecret("ai", "provider") ?? "cloudflare";
        var savedKey = GetVaultSecret("ai", $"key:{provider}") ?? "";
        var savedOllama = GetVaultSecret("ai", "ollama-url") ?? "http://127.0.0.1:11434";

        var panel = new StackPanel { Spacing = 10, MinWidth = 520 };
        var envName = activeTab?.Environment ?? "default";
        panel.Children.Add(new TextBlock
        {
            Text = $"Target: {activeTab?.Title ?? "Active Terminal"} ({PureNeutralTokens.EnvBadgeLabel(envName)}) · Commands always pass through Production Safe Mode.",
            Foreground = PureNeutralTokens.Brush(p.Muted),
            FontSize = 11.5,
            TextWrapping = TextWrapping.Wrap,
        });

        var providerCombo = new ComboBox { Header = "AI Provider", HorizontalAlignment = HorizontalAlignment.Stretch };
        var providers = new[]
        {
            ("cloudflare", "Free Cloud (TermBase Relay)"),
            ("openai", "OpenAI (BYOK)"),
            ("gemini", "Google Gemini (BYOK)"),
            ("anthropic", "Anthropic Claude (BYOK)"),
            ("ollama", "Ollama (Local Self-Hosted)"),
        };
        var selIdx = 0;
        for (var i = 0; i < providers.Length; i++)
        {
            providerCombo.Items.Add(new ComboBoxItem { Content = providers[i].Item2, Tag = providers[i].Item1 });
            if (providers[i].Item1 == provider) selIdx = i;
        }
        providerCombo.SelectedIndex = selIdx;

        var apiKeyBox = new PasswordBox { Header = "Provider API Key (stored in AES-256-GCM Vault)", Password = savedKey };
        var ollamaBox = new TextBox { Header = "Ollama Base URL", Text = savedOllama };

        void SyncProviderFields()
        {
            var tag = (providerCombo.SelectedItem as ComboBoxItem)?.Tag as string ?? "cloudflare";
            apiKeyBox.Visibility = tag is "openai" or "gemini" or "anthropic" ? Visibility.Visible : Visibility.Collapsed;
            ollamaBox.Visibility = tag == "ollama" ? Visibility.Visible : Visibility.Collapsed;
            if (apiKeyBox.Visibility == Visibility.Visible)
                apiKeyBox.Password = GetVaultSecret("ai", $"key:{tag}") ?? "";
        }
        providerCombo.SelectionChanged += (_, _) => SyncProviderFields();
        SyncProviderFields();

        var promptBox = new TextBox
        {
            Header = "Describe the shell task in plain English",
            PlaceholderText = "e.g. Find the top 10 largest files under /var/log modified in the last 7 days",
            AcceptsReturn = true,
            Height = 74,
            TextWrapping = TextWrapping.Wrap,
        };

        var statusLbl = new TextBlock { Foreground = PureNeutralTokens.Brush(p.Muted), FontSize = 11.5, TextWrapping = TextWrapping.Wrap };
        var resultCard = new Border
        {
            Visibility = Visibility.Collapsed,
            Background = PureNeutralTokens.Brush(p.Zebra),
            BorderBrush = PureNeutralTokens.Brush(p.Border),
            BorderThickness = new Thickness(1),
            CornerRadius = new CornerRadius(8),
            Padding = new Thickness(10),
        };
        var resStack = new StackPanel { Spacing = 6 };
        var riskBadge = new TextBlock { FontSize = 10.5, FontWeight = Microsoft.UI.Text.FontWeights.Bold };
        var cmdPreview = new TextBlock { FontFamily = new FontFamily("Cascadia Mono, Consolas"), FontSize = 12.5, Foreground = PureNeutralTokens.Brush(p.BrandEmerald), TextWrapping = TextWrapping.Wrap, IsTextSelectionEnabled = true };
        var explainText = new TextBlock { FontSize = 11.5, Foreground = PureNeutralTokens.Brush(p.Muted), TextWrapping = TextWrapping.Wrap };
        var resActions = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        var copyBtn = new Button { Content = "Copy Command" };
        var runBtn = new Button { Content = "Run Through Safe Mode", Background = PureNeutralTokens.Brush(p.BrandEmerald), Foreground = PureNeutralTokens.Brush(p.PrimaryButtonFg), FontWeight = Microsoft.UI.Text.FontWeights.SemiBold };
        resActions.Children.Add(copyBtn);
        resActions.Children.Add(runBtn);
        resStack.Children.Add(riskBadge);
        resStack.Children.Add(cmdPreview);
        resStack.Children.Add(explainText);
        resStack.Children.Add(resActions);
        resultCard.Child = resStack;

        var genBtn = new Button
        {
            Content = "Generate Command",
            Background = PureNeutralTokens.Brush(p.AiButtonBg),
            BorderBrush = PureNeutralTokens.Brush(p.AiButtonBorder),
            Foreground = PureNeutralTokens.Brush(p.AiButtonFg),
            FontWeight = Microsoft.UI.Text.FontWeights.SemiBold,
        };

        string generatedCommand = "";
        string? commandToRunAfterClose = null;

        var dialog = new ContentDialog
        {
            Title = "Inline AI Shell Composer",
            Content = panel,
            CloseButtonText = "Close",
        };

        genBtn.Click += async (_, _) =>
        {
            var prompt = promptBox.Text?.Trim();
            if (string.IsNullOrEmpty(prompt))
            {
                statusLbl.Text = "Enter a prompt first.";
                return;
            }
            var prov = (providerCombo.SelectedItem as ComboBoxItem)?.Tag as string ?? "cloudflare";
            SetVaultSecret("ai", "provider", prov);
            string? key = prov == "cloudflare" ? _accessToken : apiKeyBox.Password?.Trim();
            string? baseUrl = prov == "ollama" ? ollamaBox.Text?.Trim() : null;
            if (prov is "openai" or "gemini" or "anthropic" && !string.IsNullOrEmpty(key))
                SetVaultSecret("ai", $"key:{prov}", key);
            if (prov == "ollama" && !string.IsNullOrEmpty(baseUrl))
                SetVaultSecret("ai", "ollama-url", baseUrl);

            genBtn.IsEnabled = false;
            statusLbl.Text = "Composing command…";
            var envCode = PureNeutralTokens.EnvFfiCode(envName);
            var raw = await Task.Run(() => NativeBridge.ConsumeString(NativeBridge.AiCompleteJson(prov, key, baseUrl, prompt, envCode)));
            genBtn.IsEnabled = true;

            if (string.IsNullOrWhiteSpace(raw))
            {
                statusLbl.Text = "AI request returned no response.";
                return;
            }
            try
            {
                using var doc = JsonDocument.Parse(raw);
                var r = doc.RootElement;
                if (r.TryGetProperty("ok", out var okEl) && !okEl.GetBoolean())
                {
                    statusLbl.Text = r.TryGetProperty("error", out var errEl) ? errEl.GetString() ?? "AI error" : "AI error";
                    return;
                }
                generatedCommand = r.TryGetProperty("command", out var cEl) ? cEl.GetString() ?? "" : "";
                var explanation = r.TryGetProperty("explanation", out var eEl) ? eEl.GetString() ?? "" : "";
                var risk = r.TryGetProperty("risk", out var rkEl) ? rkEl.GetString() ?? "low" : "low";
                riskBadge.Text = $"RISK: {risk.ToUpperInvariant()}";
                riskBadge.Foreground = PureNeutralTokens.Brush(risk.Equals("high", StringComparison.OrdinalIgnoreCase) ? "#E5484D" : (risk.Equals("medium", StringComparison.OrdinalIgnoreCase) ? "#D97706" : p.BrandEmerald));
                cmdPreview.Text = generatedCommand;
                explainText.Text = explanation;
                resultCard.Visibility = Visibility.Visible;
                statusLbl.Text = "";
            }
            catch (Exception ex)
            {
                statusLbl.Text = ex.Message;
            }
        };

        copyBtn.Click += (_, _) =>
        {
            if (string.IsNullOrEmpty(generatedCommand)) return;
            var pkg = new DataPackage();
            pkg.SetText(generatedCommand);
            Clipboard.SetContent(pkg);
            ShowToast("Copied generated command");
        };
        runBtn.Click += (_, _) =>
        {
            if (string.IsNullOrEmpty(generatedCommand)) return;
            commandToRunAfterClose = generatedCommand;
            dialog.Hide();
        };

        panel.Children.Add(providerCombo);
        panel.Children.Add(apiKeyBox);
        panel.Children.Add(ollamaBox);
        panel.Children.Add(promptBox);
        panel.Children.Add(genBtn);
        panel.Children.Add(statusLbl);
        panel.Children.Add(resultCard);

        await ShowDialogSafeAsync(dialog);

        if (!string.IsNullOrEmpty(commandToRunAfterClose))
        {
            var target = activeTab ?? _openTabs.FirstOrDefault(t => t.Kind == WorkspaceTabKind.Terminal);
            if (target is null)
            {
                OpenLocalShellTab();
                target = _openTabs.Last();
            }
            await DispatchCommandWithSafeModeAsync(commandToRunAfterClose, target);
        }
    }

    // ─── 3. Production Safe Mode Confirmation Dialog (+ Windows Hello) ─────────
    private async Task<bool> ShowSafeModeConfirmationAsync(SafeModeChallengeInfo challenge, string envTier)
    {
        var p = CurrentPalette;
        var panel = new StackPanel { Spacing = 10, MinWidth = 440 };
        panel.Children.Add(new Border
        {
            Background = PureNeutralTokens.Brush("#7A0909"),
            CornerRadius = new CornerRadius(6),
            Padding = new Thickness(10, 6, 10, 6),
            Child = new TextBlock
            {
                Text = $"PRODUCTION SAFE MODE · {PureNeutralTokens.EnvBadgeLabel(envTier)} · {challenge.RuleName}",
                Foreground = PureNeutralTokens.Brush("#FFFFFF"),
                FontSize = 11.5,
                FontWeight = Microsoft.UI.Text.FontWeights.Bold,
            },
        });
        panel.Children.Add(new TextBlock
        {
            Text = "TermBase intercepted a potentially destructive command before transmission:",
            Foreground = PureNeutralTokens.Brush(p.Muted),
            FontSize = 12,
            TextWrapping = TextWrapping.Wrap,
        });
        panel.Children.Add(new Border
        {
            Background = PureNeutralTokens.Brush(p.Canvas),
            BorderBrush = PureNeutralTokens.Brush("#E5484D"),
            BorderThickness = new Thickness(1),
            CornerRadius = new CornerRadius(6),
            Padding = new Thickness(10),
            Child = new TextBlock
            {
                Text = challenge.Command,
                Foreground = PureNeutralTokens.Brush("#E5484D"),
                FontFamily = new FontFamily("Cascadia Mono, Consolas"),
                FontSize = 12.5,
                TextWrapping = TextWrapping.Wrap,
                IsTextSelectionEnabled = true,
            },
        });

        var dialog = new ContentDialog
        {
            Title = "Confirm Destructive Command",
            Content = panel,
            PrimaryButtonText = challenge.RequiresBiometric ? "Verify with Windows Hello & Run" : "Confirm & Run",
            CloseButtonText = "Cancel",
            DefaultButton = ContentDialogButton.Close,
        };
        if (await ShowDialogSafeAsync(dialog) != ContentDialogResult.Primary)
            return false;

        if (challenge.RequiresBiometric)
        {
            try
            {
                var avail = await UserConsentVerifier.CheckAvailabilityAsync();
                if (avail == UserConsentVerifierAvailability.Available)
                {
                    var res = await UserConsentVerifier.RequestVerificationAsync($"Approve TermBase command: {challenge.RuleName}");
                    if (res != UserConsentVerificationResult.Verified)
                    {
                        ShowToast("Windows Hello verification cancelled");
                        return false;
                    }
                }
            }
            catch { }
        }
        return true;
    }

    // ─── 4. Group Create / Edit Dialog ─────────────────────────────────────────
    private async Task ShowGroupEditorDialogAsync(JsonElement? existing)
    {
        var isEdit = existing is not null;
        var editingId = isEdit ? GetStr(existing!.Value, "id") : null;
        var nameBox = new TextBox { Header = "Group / Folder Name", PlaceholderText = "e.g. Production EU", Text = isEdit ? GetStr(existing!.Value, "name") : "" };
        var parentCombo = new ComboBox { Header = "Parent Folder", HorizontalAlignment = HorizontalAlignment.Stretch };
        parentCombo.Items.Add(new ComboBoxItem { Content = "(Top-level Folder)", Tag = "" });
        var curParent = isEdit ? GetStr(existing!.Value, "parent_id") : (_activeGroupId ?? "");
        var selParent = 0;
        var idx = 1;
        foreach (var g in _groups)
        {
            var gid = GetStr(g, "id");
            if (gid == editingId) continue;
            parentCombo.Items.Add(new ComboBoxItem { Content = GetStr(g, "name", "Group"), Tag = gid });
            if (gid == curParent) selParent = idx;
            idx++;
        }
        parentCombo.SelectedIndex = selParent;

        var envCombo = new ComboBox { Header = "Environment Accent", HorizontalAlignment = HorizontalAlignment.Stretch };
        string[] envs = ["default", "local", "staging", "production"];
        var curEnv = isEdit ? GetStr(existing!.Value, "environment", "default").ToLowerInvariant() : "default";
        foreach (var e in envs) envCombo.Items.Add(new ComboBoxItem { Content = PureNeutralTokens.EnvBadgeLabel(e), Tag = e });
        envCombo.SelectedIndex = Math.Max(0, Array.IndexOf(envs, curEnv));

        var userBox = new TextBox { Header = "Default Username (optional)", Text = isEdit ? GetStr(existing!.Value, "default_username") : "" };
        var tagsBox = new TextBox { Header = "Tags (comma-separated)", Text = isEdit ? JoinTags(existing!.Value) : "" };

        var panel = new StackPanel { Spacing = 10, MinWidth = 420 };
        panel.Children.Add(nameBox);
        panel.Children.Add(parentCombo);
        panel.Children.Add(envCombo);
        panel.Children.Add(userBox);
        panel.Children.Add(tagsBox);

        var dialog = new ContentDialog
        {
            Title = isEdit ? "Edit Folder / Group" : "New Folder / Group",
            Content = panel,
            PrimaryButtonText = isEdit ? "Save Changes" : "Create Folder",
            CloseButtonText = "Cancel",
            DefaultButton = ContentDialogButton.Primary,
        };
        if (await ShowDialogSafeAsync(dialog) != ContentDialogResult.Primary) return;

        var gName = nameBox.Text?.Trim();
        if (string.IsNullOrEmpty(gName)) return;
        var pTag = (parentCombo.SelectedItem as ComboBoxItem)?.Tag as string;
        var eTag = (envCombo.SelectedItem as ComboBoxItem)?.Tag as string ?? "default";

        var vaultObj = LoadOrCreateVaultObject();
        var groupsArr = vaultObj["groups"] as JsonArray ?? new JsonArray();
        vaultObj["groups"] = groupsArr;

        var newObj = new JsonObject
        {
            ["id"] = editingId ?? Guid.NewGuid().ToString(),
            ["vault_id"] = isEdit ? GetStr(existing!.Value, "vault_id", EffectiveWriteVaultScope) : EffectiveWriteVaultScope,
            ["parent_id"] = string.IsNullOrEmpty(pTag) ? null : pTag,
            ["name"] = gName,
            ["environment"] = eTag,
            ["default_username"] = string.IsNullOrWhiteSpace(userBox.Text) ? null : userBox.Text.Trim(),
            ["tags"] = ParseTagsArray(tagsBox.Text),
        };

        if (editingId is not null)
        {
            var found = false;
            for (var i = 0; i < groupsArr.Count; i++)
            {
                if (groupsArr[i]?["id"]?.GetValue<string>() == editingId)
                {
                    groupsArr[i] = newObj;
                    found = true;
                    break;
                }
            }
            if (!found) groupsArr.Add(newObj);
        }
        else
        {
            groupsArr.Add(newObj);
        }

        SaveVaultAndReload(vaultObj);
        ShowToast(isEdit ? $"Updated folder '{gName}'" : $"Created folder '{gName}'");
    }

    // ─── 5. Full 6-Section Host Editor (General, Auth & Keys, RDP, Jump, Safe Mode, Hooks) + Test Connection ───
    private async Task ShowHostEditorDialogAsync(JsonElement? existing)
    {
        var p = CurrentPalette;
        var isEdit = existing is not null;
        var editingId = isEdit ? GetStr(existing!.Value, "id") : null;

        var labelBox = new TextBox { Header = "Label / Display Name", PlaceholderText = "prod-api-01", Text = isEdit ? GetStr(existing!.Value, "label") : "" };
        var protoCombo = new ComboBox { Header = "Protocol", HorizontalAlignment = HorizontalAlignment.Stretch };
        string[] protos = ["ssh", "rdp", "local_pty", "mosh", "telnet", "serial", "aws_ssm", "kubectl_exec"];
        string[] protoLabels = ["SSHv2", "RDP (Remote Desktop)", "Local PTY Shell", "Mosh", "Telnet", "Serial Port", "AWS SSM", "kubectl exec"];
        var curProto = isEdit ? GetStr(existing!.Value, "protocol", "ssh").ToLowerInvariant() : "ssh";
        for (var i = 0; i < protos.Length; i++) protoCombo.Items.Add(new ComboBoxItem { Content = protoLabels[i], Tag = protos[i] });
        protoCombo.SelectedIndex = Math.Max(0, Array.IndexOf(protos, curProto));

        var envCombo = new ComboBox { Header = "Environment Classification", HorizontalAlignment = HorizontalAlignment.Stretch };
        string[] envs = ["default", "local", "staging", "production"];
        var curEnv = isEdit ? GetStr(existing!.Value, "environment", "default").ToLowerInvariant() : "default";
        foreach (var ev in envs) envCombo.Items.Add(new ComboBoxItem { Content = PureNeutralTokens.EnvBadgeLabel(ev), Tag = ev });
        envCombo.SelectedIndex = Math.Max(0, Array.IndexOf(envs, curEnv));

        var groupCombo = new ComboBox { Header = "Folder / Group", HorizontalAlignment = HorizontalAlignment.Stretch };
        groupCombo.Items.Add(new ComboBoxItem { Content = "(Root — All Hosts)", Tag = "" });
        var curGroup = isEdit ? GetStr(existing!.Value, "group_id") : (_activeGroupId ?? "");
        var selGrp = 0;
        for (var i = 0; i < _groups.Count; i++)
        {
            var gid = GetStr(_groups[i], "id");
            groupCombo.Items.Add(new ComboBoxItem { Content = GetStr(_groups[i], "name", "Group"), Tag = gid });
            if (gid == curGroup) selGrp = i + 1;
        }
        groupCombo.SelectedIndex = selGrp;

        var vaultCombo = new ComboBox { Header = "Vault Scope", HorizontalAlignment = HorizontalAlignment.Stretch };
        vaultCombo.Items.Add(new ComboBoxItem { Content = "Personal Vault", Tag = "personal" });
        var curVault = isEdit ? GetStr(existing!.Value, "vault_id", "personal") : EffectiveWriteVaultScope;
        var selVault = 0;
        var vIdx = 1;
        foreach (var o in _orgs)
        {
            var tag = $"org:{o.Id}";
            vaultCombo.Items.Add(new ComboBoxItem { Content = $"Org: {o.Name}", Tag = tag });
            if (tag == curVault) selVault = vIdx;
            vIdx++;
        }
        foreach (var t in _teams)
        {
            var tag = $"team:{t.Id}";
            vaultCombo.Items.Add(new ComboBoxItem { Content = $"Team: {t.Name}", Tag = tag });
            if (tag == curVault) selVault = vIdx;
            vIdx++;
        }
        vaultCombo.SelectedIndex = selVault;

        var addrBox = new TextBox { Header = "Hostname / IP / Serial Port", PlaceholderText = "10.20.4.12 or COM3", Text = isEdit ? GetStr(existing!.Value, "address") : "" };
        var portBox = new TextBox { Header = "Port", Text = isEdit ? GetInt(existing!.Value, "port", 22).ToString() : "22" };
        protoCombo.SelectionChanged += (_, _) =>
        {
            var t = (protoCombo.SelectedItem as ComboBoxItem)?.Tag as string ?? "ssh";
            if (!isEdit)
            {
                portBox.Text = t switch { "rdp" => "3389", "telnet" => "23", "local_pty" or "serial" => "0", _ => "22" };
            }
        };

        // Auth & Keys
        var userBox = new TextBox { Header = "Username", PlaceholderText = "root / ops / Administrator", Text = isEdit ? GetStr(existing!.Value, "username", Environment.UserName) : Environment.UserName };
        var kcCombo = new ComboBox { Header = "Saved Keychain Identity (optional)", HorizontalAlignment = HorizontalAlignment.Stretch };
        kcCombo.Items.Add(new ComboBoxItem { Content = "(None — use direct password/key below)", Tag = "" });
        var curKcId = isEdit ? GetStr(existing!.Value, "keychain_item_id") : "";
        var selKc = 0;
        for (var i = 0; i < _keychainItems.Count; i++)
        {
            var kid = GetStr(_keychainItems[i], "id");
            var klbl = GetStr(_keychainItems[i], "label", "Key");
            var kkind = GetStr(_keychainItems[i], "kind", "password").ToUpperInvariant();
            kcCombo.Items.Add(new ComboBoxItem { Content = $"{klbl} ({kkind})", Tag = kid });
            if (kid == curKcId) selKc = i + 1;
        }
        kcCombo.SelectedIndex = selKc;

        var curPw = editingId is not null ? ResolveHostPassword(editingId) ?? "" : "";
        var curPem = editingId is not null ? ResolveHostKeyPem(editingId) ?? "" : "";
        var passBox = new PasswordBox { Header = "Password (encrypted in AES-256-GCM Vault)", Password = curPw };
        var pemBox = new TextBox
        {
            Header = "SSH Private Key (PEM / OpenSSH)",
            AcceptsReturn = true,
            Height = 84,
            FontFamily = new FontFamily("Cascadia Mono, Consolas"),
            FontSize = 11,
            Text = curPem,
        };
        var browseKeyBtn = new Button { Content = "Browse Private Key File…" };
        browseKeyBtn.Click += async (_, _) =>
        {
            var picked = await PickSingleFileAsync("*");
            if (!string.IsNullOrEmpty(picked) && File.Exists(picked))
                pemBox.Text = File.ReadAllText(picked);
        };

        // RDP & Display
        var domainBox = new TextBox { Header = "Windows Domain (RDP)", PlaceholderText = "CORP", Text = isEdit ? GetStr(existing!.Value, "domain") : "" };
        var rdpTlsToggle = new ToggleSwitch { Header = "TLS Transport Security", IsOn = !isEdit || !existing!.Value.TryGetProperty("rdp_enable_tls", out var tl) || tl.ValueKind != JsonValueKind.False };
        var rdpNlaToggle = new ToggleSwitch { Header = "CredSSP / NLA Authentication", IsOn = !isEdit || !existing!.Value.TryGetProperty("rdp_enable_nla", out var nl) || nl.ValueKind != JsonValueKind.False };

        // Jump & Safe Mode & Hooks
        var jumpBox = new TextBox { Header = "Jump / Bastion Route", PlaceholderText = "bastion.example.com", Text = isEdit ? GetStr(existing!.Value, "jump_route") : "" };
        var safeCombo = new ComboBox { Header = "Production Safe Mode Policy", HorizontalAlignment = HorizontalAlignment.Stretch };
        string[] safeLevels = ["off", "alert", "guarded"];
        var curSafe = isEdit ? GetStr(existing!.Value, "safe_mode", "guarded").ToLowerInvariant() : "guarded";
        foreach (var sl in safeLevels) safeCombo.Items.Add(new ComboBoxItem { Content = sl.ToUpperInvariant(), Tag = sl });
        safeCombo.SelectedIndex = Math.Max(0, Array.IndexOf(safeLevels, curSafe));

        var preHookBox = new TextBox { Header = "Pre-Connect Hook Script", AcceptsReturn = true, Height = 56, FontFamily = new FontFamily("Cascadia Mono, Consolas"), Text = isEdit ? GetStr(existing!.Value, "pre_connect_hook") : "" };
        var postHookBox = new TextBox { Header = "Post-Disconnect Teardown Script", AcceptsReturn = true, Height = 56, FontFamily = new FontFamily("Cascadia Mono, Consolas"), Text = isEdit ? GetStr(existing!.Value, "post_disconnect_hook") : "" };
        var tagsBox = new TextBox { Header = "Tags (comma-separated)", Text = isEdit ? JoinTags(existing!.Value) : "" };
        var notesBox = new TextBox { Header = "Notes", AcceptsReturn = true, Height = 56, Text = isEdit ? GetStr(existing!.Value, "notes") : "" };

        // Test Connection live TCP latency probe
        var testStatus = new TextBlock { Foreground = PureNeutralTokens.Brush(p.Muted), FontSize = 11.5, VerticalAlignment = VerticalAlignment.Center };
        var testBtn = new Button { Content = "Test Connection" };
        testBtn.Click += async (_, _) =>
        {
            var tProto = (protoCombo.SelectedItem as ComboBoxItem)?.Tag as string ?? "ssh";
            if (tProto == "local_pty")
            {
                testStatus.Text = "✓ Local ConPTY shell ready";
                testStatus.Foreground = PureNeutralTokens.Brush(p.BrandEmerald);
                return;
            }
            var hostAddr = addrBox.Text?.Trim() ?? "";
            var hostPort = int.TryParse(portBox.Text?.Trim(), out var pt) && pt > 0 ? pt : (tProto == "rdp" ? 3389 : 22);
            if (string.IsNullOrEmpty(hostAddr)) { testStatus.Text = "Enter a hostname or IP first."; return; }
            testBtn.IsEnabled = false;
            testStatus.Text = $"Probing {hostAddr}:{hostPort}…";
            testStatus.Foreground = PureNeutralTokens.Brush(p.Muted);
            var sw = Stopwatch.StartNew();
            try
            {
                using var tcp = new TcpClient();
                using var cts = new CancellationTokenSource(TimeSpan.FromSeconds(5));
                await tcp.ConnectAsync(hostAddr, hostPort, cts.Token);
                sw.Stop();
                testStatus.Text = $"✓ TCP reachable in {sw.ElapsedMilliseconds} ms";
                testStatus.Foreground = PureNeutralTokens.Brush(p.BrandEmerald);
            }
            catch (Exception ex)
            {
                testStatus.Text = $"✕ Unreachable: {ex.Message}";
                testStatus.Foreground = PureNeutralTokens.Brush("#E5484D");
            }
            finally { testBtn.IsEnabled = true; }
        };
        var testRow = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 10 };
        testRow.Children.Add(testBtn);
        testRow.Children.Add(testStatus);

        // 2-Column QryBase/macOS-style sectioned Pivot/TabView inside modal
        var pivot = new Pivot { MinWidth = 580, MaxHeight = 440 };

        var genPanel = new StackPanel { Spacing = 8, Padding = new Thickness(0, 8, 0, 0) };
        genPanel.Children.Add(labelBox);
        genPanel.Children.Add(protoCombo);
        genPanel.Children.Add(envCombo);
        genPanel.Children.Add(groupCombo);
        genPanel.Children.Add(vaultCombo);
        genPanel.Children.Add(addrBox);
        genPanel.Children.Add(portBox);
        genPanel.Children.Add(testRow);
        pivot.Items.Add(new PivotItem { Header = "General", Content = new ScrollViewer { Content = genPanel } });

        var authPanel = new StackPanel { Spacing = 8, Padding = new Thickness(0, 8, 0, 0) };
        authPanel.Children.Add(userBox);
        authPanel.Children.Add(kcCombo);
        authPanel.Children.Add(passBox);
        authPanel.Children.Add(pemBox);
        authPanel.Children.Add(browseKeyBtn);
        pivot.Items.Add(new PivotItem { Header = "Auth & Keys", Content = new ScrollViewer { Content = authPanel } });

        var rdpPanel = new StackPanel { Spacing = 8, Padding = new Thickness(0, 8, 0, 0) };
        rdpPanel.Children.Add(domainBox);
        rdpPanel.Children.Add(rdpTlsToggle);
        rdpPanel.Children.Add(rdpNlaToggle);
        pivot.Items.Add(new PivotItem { Header = "RDP", Content = new ScrollViewer { Content = rdpPanel } });

        var advPanel = new StackPanel { Spacing = 8, Padding = new Thickness(0, 8, 0, 0) };
        advPanel.Children.Add(jumpBox);
        advPanel.Children.Add(safeCombo);
        advPanel.Children.Add(preHookBox);
        advPanel.Children.Add(postHookBox);
        advPanel.Children.Add(tagsBox);
        advPanel.Children.Add(notesBox);
        pivot.Items.Add(new PivotItem { Header = "Safe Mode & Hooks", Content = new ScrollViewer { Content = advPanel } });

        var dialog = new ContentDialog
        {
            Title = isEdit ? "Edit Connection" : "New Connection",
            Content = pivot,
            PrimaryButtonText = "Save & Connect",
            SecondaryButtonText = "Save",
            CloseButtonText = "Cancel",
            DefaultButton = ContentDialogButton.Primary,
        };
        var res = await ShowDialogSafeAsync(dialog);
        if (res != ContentDialogResult.Primary && res != ContentDialogResult.Secondary) return;

        var hid = editingId ?? Guid.NewGuid().ToString();
        var proto = (protoCombo.SelectedItem as ComboBoxItem)?.Tag as string ?? "ssh";
        var env = (envCombo.SelectedItem as ComboBoxItem)?.Tag as string ?? "default";
        var grpId = (groupCombo.SelectedItem as ComboBoxItem)?.Tag as string;
        var vScope = (vaultCombo.SelectedItem as ComboBoxItem)?.Tag as string ?? EffectiveWriteVaultScope;
        var kcId = (kcCombo.SelectedItem as ComboBoxItem)?.Tag as string;
        var safeLvl = (safeCombo.SelectedItem as ComboBoxItem)?.Tag as string ?? "guarded";
        var addr = addrBox.Text?.Trim() ?? (proto == "local_pty" ? "localhost" : "");
        var lbl = string.IsNullOrWhiteSpace(labelBox.Text) ? (string.IsNullOrEmpty(addr) ? "New Host" : addr) : labelBox.Text.Trim();
        var portNum = int.TryParse(portBox.Text?.Trim(), out var pn) ? pn : (proto == "rdp" ? 3389 : 22);

        if (!string.IsNullOrEmpty(passBox.Password))
            SetVaultSecret("host-secrets", $"host:{hid}:password", passBox.Password);
        if (!string.IsNullOrWhiteSpace(pemBox.Text))
            SetVaultSecret("host-secrets", $"host:{hid}:key", pemBox.Text.Trim());

        var vaultObj = LoadOrCreateVaultObject();
        var hostsArr = vaultObj["hosts"] as JsonArray ?? new JsonArray();
        vaultObj["hosts"] = hostsArr;

        var hostNode = new JsonObject
        {
            ["id"] = hid,
            ["vault_id"] = vScope,
            ["group_id"] = string.IsNullOrEmpty(grpId) ? null : grpId,
            ["label"] = lbl,
            ["protocol"] = proto,
            ["address"] = addr,
            ["port"] = portNum,
            ["username"] = userBox.Text?.Trim() ?? Environment.UserName,
            ["domain"] = string.IsNullOrWhiteSpace(domainBox.Text) ? null : domainBox.Text.Trim(),
            ["environment"] = env,
            ["keychain_item_id"] = string.IsNullOrEmpty(kcId) ? null : kcId,
            ["safe_mode"] = safeLvl,
            ["jump_route"] = string.IsNullOrWhiteSpace(jumpBox.Text) ? null : jumpBox.Text.Trim(),
            ["pre_connect_hook"] = string.IsNullOrWhiteSpace(preHookBox.Text) ? null : preHookBox.Text.Trim(),
            ["post_disconnect_hook"] = string.IsNullOrWhiteSpace(postHookBox.Text) ? null : postHookBox.Text.Trim(),
            ["rdp_enable_tls"] = rdpTlsToggle.IsOn,
            ["rdp_enable_nla"] = rdpNlaToggle.IsOn,
            ["tags"] = ParseTagsArray(tagsBox.Text),
            ["notes"] = string.IsNullOrWhiteSpace(notesBox.Text) ? null : notesBox.Text.Trim(),
        };

        var replaced = false;
        for (var i = 0; i < hostsArr.Count; i++)
        {
            if (hostsArr[i]?["id"]?.GetValue<string>() == hid)
            {
                hostsArr[i] = hostNode;
                replaced = true;
                break;
            }
        }
        if (!replaced) hostsArr.Add(hostNode);

        SaveVaultAndReload(vaultObj);
        PromoteDirectHostSecretsIntoKeychain();
        LoadVaultHosts();
        RenderSection();
        ShowToast(isEdit ? $"Saved '{lbl}'" : $"Created '{lbl}'");

        if (res == ContentDialogResult.Primary)
        {
            var saved = _hosts.FirstOrDefault(x => GetStr(x, "id") == hid);
            if (saved.ValueKind == JsonValueKind.Object) OpenHostTab(saved);
        }
    }

    // ─── 6. Host Details Dialog ────────────────────────────────────────────────
    private async Task ShowHostDetailsDialogAsync(JsonElement h)
    {
        var p = CurrentPalette;
        var hid = GetStr(h, "id");
        var lbl = GetStr(h, "label", "Host");
        var proto = GetStr(h, "protocol", "ssh");
        var addr = GetStr(h, "address");
        var port = GetInt(h, "port", 22);
        var user = GetStr(h, "username");
        var env = GetStr(h, "environment", "default");
        var hasCreds = !string.IsNullOrEmpty(ResolveHostPassword(hid)) || !string.IsNullOrEmpty(ResolveHostKeyPem(hid));

        var panel = new StackPanel { Spacing = 8, MinWidth = 460 };
        panel.Children.Add(MakeDetailRow("Protocol", proto.ToUpperInvariant(), p));
        panel.Children.Add(MakeDetailRow("Address", $"{addr}:{port}", p, copyable: true));
        panel.Children.Add(MakeDetailRow("Username", user, p, copyable: true));
        panel.Children.Add(MakeDetailRow("Environment", PureNeutralTokens.EnvBadgeLabel(env), p));
        panel.Children.Add(MakeDetailRow("Credentials", hasCreds ? "Stored (AES-256-GCM Vault)" : "None / Agent", p));
        panel.Children.Add(MakeDetailRow("Safe Mode", GetStr(h, "safe_mode", "guarded").ToUpperInvariant(), p));
        var jump = GetStr(h, "jump_route");
        if (!string.IsNullOrEmpty(jump)) panel.Children.Add(MakeDetailRow("Jump Route", jump, p));
        var notes = GetStr(h, "notes");
        if (!string.IsNullOrEmpty(notes)) panel.Children.Add(MakeDetailRow("Notes", notes, p));

        var dialog = new ContentDialog
        {
            Title = lbl,
            Content = panel,
            PrimaryButtonText = "Connect",
            SecondaryButtonText = "Edit",
            CloseButtonText = "Done",
            DefaultButton = ContentDialogButton.Primary,
        };
        var res = await ShowDialogSafeAsync(dialog);
        if (res == ContentDialogResult.Primary) OpenHostTab(h);
        else if (res == ContentDialogResult.Secondary) await ShowHostEditorDialogAsync(h);
    }

    // ─── 7. Keychain Editor & Details ──────────────────────────────────────────
    private async Task ShowKeychainDetailsDialogAsync(JsonElement item)
    {
        var p = CurrentPalette;
        var kid = GetStr(item, "id");
        var label = GetStr(item, "label", "Identity");
        var kind = GetStr(item, "kind", "password");
        var user = GetStr(item, "username");
        var pubKey = GetStr(item, "public_key_openssh");
        var fp = GetStr(item, "public_key_fingerprint");
        var secret = GetVaultSecret("host-secrets", $"keychain:{kid}:secret") ?? "";

        var panel = new StackPanel { Spacing = 8, MinWidth = 480 };
        panel.Children.Add(MakeDetailRow("Type", kind.ToUpperInvariant(), p));
        panel.Children.Add(MakeDetailRow("Default User", string.IsNullOrEmpty(user) ? "—" : user, p));
        if (!string.IsNullOrEmpty(fp)) panel.Children.Add(MakeDetailRow("Fingerprint", fp, p, copyable: true));
        if (!string.IsNullOrEmpty(pubKey)) panel.Children.Add(MakeDetailRow("OpenSSH Public Key", pubKey, p, copyable: true));

        var revealed = false;
        var secretBox = new TextBlock
        {
            Text = string.IsNullOrEmpty(secret) ? "(empty)" : "••••••••••••••••",
            FontFamily = new FontFamily("Cascadia Mono, Consolas"),
            FontSize = 11.5,
            TextWrapping = TextWrapping.Wrap,
            IsTextSelectionEnabled = true,
            Foreground = PureNeutralTokens.Brush(p.Text),
        };
        var revBtns = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        var revBtn = new Button { Content = "Reveal Secret" };
        revBtn.Click += (_, _) =>
        {
            revealed = !revealed;
            secretBox.Text = revealed ? secret : "••••••••••••••••";
            revBtn.Content = revealed ? "Hide Secret" : "Reveal Secret";
        };
        var copySecBtn = new Button { Content = "Copy Secret" };
        copySecBtn.Click += (_, _) =>
        {
            if (string.IsNullOrEmpty(secret)) return;
            var pkg = new DataPackage();
            pkg.SetText(secret);
            Clipboard.SetContent(pkg);
            ShowToast("Copied secret to clipboard");
        };
        revBtns.Children.Add(revBtn);
        revBtns.Children.Add(copySecBtn);

        panel.Children.Add(new Border
        {
            Background = PureNeutralTokens.Brush(p.Zebra),
            BorderBrush = PureNeutralTokens.Brush(p.Border),
            BorderThickness = new Thickness(1),
            CornerRadius = new CornerRadius(6),
            Padding = new Thickness(10),
            Child = new StackPanel { Spacing = 6, Children = { secretBox, revBtns } },
        });

        var dialog = new ContentDialog
        {
            Title = label,
            Content = panel,
            PrimaryButtonText = "Edit",
            CloseButtonText = "Done",
        };
        if (await ShowDialogSafeAsync(dialog) == ContentDialogResult.Primary)
        {
            await ShowKeychainEditorDialogAsync(item);
        }
    }

    private async Task ShowKeychainEditorDialogAsync(JsonElement? existing)
    {
        var isEdit = existing is not null;
        var kid = isEdit ? GetStr(existing!.Value, "id") : Guid.NewGuid().ToString();
        var existingSecret = isEdit ? (GetVaultSecret("host-secrets", $"keychain:{kid}:secret") ?? "") : "";
        var generatedPub = isEdit ? GetStr(existing!.Value, "public_key_openssh") : "";
        var generatedFp = isEdit ? GetStr(existing!.Value, "public_key_fingerprint") : "";

        var labelBox = new TextBox { Header = "Label", PlaceholderText = "Production Ed25519 Key", Text = isEdit ? GetStr(existing!.Value, "label") : "" };
        var kindCombo = new ComboBox { Header = "Credential Type", HorizontalAlignment = HorizontalAlignment.Stretch };
        string[] kinds = ["password", "ed25519", "rsa", "ecdsa", "open_ssh_certificate"];
        var curKind = isEdit ? GetStr(existing!.Value, "kind", "password").ToLowerInvariant() : "ed25519";
        foreach (var k in kinds) kindCombo.Items.Add(new ComboBoxItem { Content = k.ToUpperInvariant(), Tag = k });
        kindCombo.SelectedIndex = Math.Max(0, Array.IndexOf(kinds, curKind));

        var userBox = new TextBox { Header = "Default Username", Text = isEdit ? GetStr(existing!.Value, "username", Environment.UserName) : Environment.UserName };
        var secretBox = new TextBox
        {
            Header = "Password or Private Key (PEM)",
            AcceptsReturn = true,
            Height = 100,
            FontFamily = new FontFamily("Cascadia Mono, Consolas"),
            FontSize = 11.5,
            Text = existingSecret,
        };
        var fpLabel = new TextBlock { Text = string.IsNullOrEmpty(generatedFp) ? "" : $"Fingerprint: {generatedFp}", Foreground = PureNeutralTokens.Brush(CurrentPalette.BrandEmerald), FontFamily = new FontFamily("Cascadia Mono, Consolas"), FontSize = 11 };

        var keyTools = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        var genBtn = new Button { Content = "Generate Ed25519 Keypair" };
        genBtn.Click += async (_, _) =>
        {
            genBtn.IsEnabled = false;
            var comment = string.IsNullOrWhiteSpace(labelBox.Text) ? "termbase" : labelBox.Text.Trim();
            var raw = await Task.Run(() => NativeBridge.ConsumeString(NativeBridge.SshKeygenEd25519Json(comment)));
            genBtn.IsEnabled = true;
            if (!string.IsNullOrWhiteSpace(raw))
            {
                try
                {
                    using var doc = JsonDocument.Parse(raw);
                    if (doc.RootElement.TryGetProperty("ok", out var ok) && ok.GetBoolean())
                    {
                        secretBox.Text = doc.RootElement.GetProperty("private_key_pem").GetString() ?? "";
                        generatedPub = doc.RootElement.GetProperty("public_key_openssh").GetString() ?? "";
                        generatedFp = doc.RootElement.GetProperty("fingerprint").GetString() ?? "";
                        fpLabel.Text = $"Generated: {generatedFp}";
                        kindCombo.SelectedIndex = 1; // ed25519
                    }
                }
                catch { }
            }
        };
        var browseBtn = new Button { Content = "Browse ~/.ssh…" };
        browseBtn.Click += async (_, _) =>
        {
            var path = await PickSingleFileAsync("*");
            if (!string.IsNullOrEmpty(path) && File.Exists(path))
            {
                secretBox.Text = File.ReadAllText(path);
                if (File.Exists(path + ".pub")) generatedPub = File.ReadAllText(path + ".pub").Trim();
            }
        };
        keyTools.Children.Add(genBtn);
        keyTools.Children.Add(browseBtn);

        var panel = new StackPanel { Spacing = 8, MinWidth = 500 };
        panel.Children.Add(labelBox);
        panel.Children.Add(kindCombo);
        panel.Children.Add(userBox);
        panel.Children.Add(keyTools);
        panel.Children.Add(secretBox);
        panel.Children.Add(fpLabel);

        var dialog = new ContentDialog
        {
            Title = isEdit ? "Edit Keychain Identity" : "New Keychain Identity",
            Content = panel,
            PrimaryButtonText = "Save",
            CloseButtonText = "Cancel",
            DefaultButton = ContentDialogButton.Primary,
        };
        if (await ShowDialogSafeAsync(dialog) != ContentDialogResult.Primary) return;

        var lbl = labelBox.Text?.Trim();
        if (string.IsNullOrEmpty(lbl)) return;
        var kindTag = (kindCombo.SelectedItem as ComboBoxItem)?.Tag as string ?? "password";
        if (!string.IsNullOrEmpty(secretBox.Text))
            SetVaultSecret("host-secrets", $"keychain:{kid}:secret", secretBox.Text);

        var vaultObj = LoadOrCreateVaultObject();
        var arr = vaultObj["keychain_items"] as JsonArray ?? new JsonArray();
        vaultObj["keychain_items"] = arr;
        var node = new JsonObject
        {
            ["id"] = kid,
            ["vault_id"] = isEdit ? GetStr(existing!.Value, "vault_id", EffectiveWriteVaultScope) : EffectiveWriteVaultScope,
            ["label"] = lbl,
            ["kind"] = kindTag,
            ["username"] = userBox.Text?.Trim() ?? "",
            ["public_key_openssh"] = string.IsNullOrEmpty(generatedPub) ? null : generatedPub,
            ["public_key_fingerprint"] = string.IsNullOrEmpty(generatedFp) ? null : generatedFp,
        };
        var replaced = false;
        for (var i = 0; i < arr.Count; i++)
        {
            if (arr[i]?["id"]?.GetValue<string>() == kid) { arr[i] = node; replaced = true; break; }
        }
        if (!replaced) arr.Add(node);
        SaveVaultAndReload(vaultObj);
        ShowToast(isEdit ? $"Updated '{lbl}'" : $"Saved '{lbl}' to Keychain");
    }

    // ─── 8. Port Forwarding Tunnel Editor & Details (-L / -R / -D) ─────────────
    private async Task ShowTunnelEditorDialogAsync(JsonElement? existing)
    {
        var isEdit = existing is not null;
        var tid = isEdit ? GetStr(existing!.Value, "id") : Guid.NewGuid().ToString();

        var labelBox = new TextBox { Header = "Tunnel Label", PlaceholderText = "Prod Postgres Forward", Text = isEdit ? GetStr(existing!.Value, "label") : "" };
        var hostCombo = new ComboBox { Header = "SSH Bastion Host", HorizontalAlignment = HorizontalAlignment.Stretch };
        var sshHosts = _hosts.Where(h => GetStr(h, "protocol", "ssh").Equals("ssh", StringComparison.OrdinalIgnoreCase)).ToList();
        var curHostId = isEdit ? GetStr(existing!.Value, "host_id") : "";
        var selHost = 0;
        for (var i = 0; i < sshHosts.Count; i++)
        {
            var hid = GetStr(sshHosts[i], "id");
            hostCombo.Items.Add(new ComboBoxItem { Content = $"{GetStr(sshHosts[i], "label")} ({GetStr(sshHosts[i], "address")})", Tag = hid });
            if (hid == curHostId) selHost = i;
        }
        if (sshHosts.Count > 0) hostCombo.SelectedIndex = selHost;

        var dirCombo = new ComboBox { Header = "Forwarding Direction", HorizontalAlignment = HorizontalAlignment.Stretch };
        string[] dirs = ["local", "remote", "dynamic"];
        string[] dirLabels = ["Local (-L) — Local port to remote target", "Remote (-R) — Remote port to local target", "Dynamic (-D) — Local SOCKS5 proxy"];
        var curDir = isEdit ? GetStr(existing!.Value, "direction", "local").ToLowerInvariant() : "local";
        for (var i = 0; i < dirs.Length; i++) dirCombo.Items.Add(new ComboBoxItem { Content = dirLabels[i], Tag = dirs[i] });
        dirCombo.SelectedIndex = Math.Max(0, Array.IndexOf(dirs, curDir));

        var bindAddrBox = new TextBox { Header = "Bind Address", Text = isEdit ? GetStr(existing!.Value, "bind_address", "127.0.0.1") : "127.0.0.1" };
        var bindPortBox = new TextBox { Header = "Bind Port", Text = isEdit ? GetInt(existing!.Value, "bind_port", 5433).ToString() : "5433" };
        var targetHostBox = new TextBox { Header = "Target Host", Text = isEdit ? GetStr(existing!.Value, "target_host", "127.0.0.1") : "127.0.0.1" };
        var targetPortBox = new TextBox { Header = "Target Port", Text = isEdit ? GetInt(existing!.Value, "target_port", 5432).ToString() : "5432" };

        void SyncDir()
        {
            var isDyn = ((dirCombo.SelectedItem as ComboBoxItem)?.Tag as string) == "dynamic";
            targetHostBox.Visibility = isDyn ? Visibility.Collapsed : Visibility.Visible;
            targetPortBox.Visibility = isDyn ? Visibility.Collapsed : Visibility.Visible;
        }
        dirCombo.SelectionChanged += (_, _) => SyncDir();
        SyncDir();

        var panel = new StackPanel { Spacing = 8, MinWidth = 460 };
        panel.Children.Add(labelBox);
        panel.Children.Add(hostCombo);
        panel.Children.Add(dirCombo);
        panel.Children.Add(bindAddrBox);
        panel.Children.Add(bindPortBox);
        panel.Children.Add(targetHostBox);
        panel.Children.Add(targetPortBox);

        var dialog = new ContentDialog
        {
            Title = isEdit ? "Edit Port Forward Rule" : "New Port Forward Rule",
            Content = panel,
            PrimaryButtonText = "Save",
            CloseButtonText = "Cancel",
            DefaultButton = ContentDialogButton.Primary,
        };
        if (await ShowDialogSafeAsync(dialog) != ContentDialogResult.Primary) return;

        var lbl = string.IsNullOrWhiteSpace(labelBox.Text) ? "Tunnel Rule" : labelBox.Text.Trim();
        var dir = (dirCombo.SelectedItem as ComboBoxItem)?.Tag as string ?? "local";
        var hidTag = (hostCombo.SelectedItem as ComboBoxItem)?.Tag as string ?? "";
        var bp = int.TryParse(bindPortBox.Text?.Trim(), out var bpv) ? bpv : 5433;
        var tp = dir == "dynamic" ? 0 : (int.TryParse(targetPortBox.Text?.Trim(), out var tpv) ? tpv : 5432);

        var vaultObj = LoadOrCreateVaultObject();
        var arr = vaultObj["tunnels"] as JsonArray ?? new JsonArray();
        vaultObj["tunnels"] = arr;
        var node = new JsonObject
        {
            ["id"] = tid,
            ["vault_id"] = EffectiveWriteVaultScope,
            ["label"] = lbl,
            ["host_id"] = hidTag,
            ["direction"] = dir,
            ["bind_address"] = bindAddrBox.Text?.Trim() ?? "127.0.0.1",
            ["bind_port"] = bp,
            ["target_host"] = dir == "dynamic" ? null : (targetHostBox.Text?.Trim() ?? "127.0.0.1"),
            ["target_port"] = tp,
        };
        var replaced = false;
        for (var i = 0; i < arr.Count; i++)
        {
            if (arr[i]?["id"]?.GetValue<string>() == tid) { arr[i] = node; replaced = true; break; }
        }
        if (!replaced) arr.Add(node);
        SaveVaultAndReload(vaultObj);
        ShowToast(isEdit ? $"Updated tunnel '{lbl}'" : $"Created tunnel '{lbl}'");
    }

    // ─── 9. Snippet Editor & Details ───────────────────────────────────────────
    private async Task ShowSnippetEditorDialogAsync(JsonElement? existing)
    {
        var isEdit = existing is not null;
        var sid = isEdit ? GetStr(existing!.Value, "id") : Guid.NewGuid().ToString();
        var nameBox = new TextBox { Header = "Snippet Name", PlaceholderText = "Restart Nginx", Text = isEdit ? GetStr(existing!.Value, "name") : "" };
        var folderBox = new TextBox { Header = "Folder", PlaceholderText = "Ops", Text = isEdit ? GetStr(existing!.Value, "folder", "Ops") : "Ops" };
        var bodyBox = new TextBox
        {
            Header = "Command Template",
            AcceptsReturn = true,
            Height = 110,
            FontFamily = new FontFamily("Cascadia Mono, Consolas"),
            Text = isEdit ? GetStr(existing!.Value, "body") : "",
        };
        var tagsBox = new TextBox { Header = "Tags (comma-separated)", Text = isEdit ? JoinTags(existing!.Value) : "" };

        var panel = new StackPanel { Spacing = 8, MinWidth = 460 };
        panel.Children.Add(nameBox);
        panel.Children.Add(folderBox);
        panel.Children.Add(bodyBox);
        panel.Children.Add(tagsBox);

        var dialog = new ContentDialog
        {
            Title = isEdit ? "Edit Snippet" : "New Snippet",
            Content = panel,
            PrimaryButtonText = "Save",
            CloseButtonText = "Cancel",
            DefaultButton = ContentDialogButton.Primary,
        };
        if (await ShowDialogSafeAsync(dialog) != ContentDialogResult.Primary) return;
        if (string.IsNullOrWhiteSpace(nameBox.Text) || string.IsNullOrWhiteSpace(bodyBox.Text)) return;

        var vaultObj = LoadOrCreateVaultObject();
        var arr = vaultObj["snippets"] as JsonArray ?? new JsonArray();
        vaultObj["snippets"] = arr;
        var node = new JsonObject
        {
            ["id"] = sid,
            ["vault_id"] = EffectiveWriteVaultScope,
            ["name"] = nameBox.Text.Trim(),
            ["folder"] = string.IsNullOrWhiteSpace(folderBox.Text) ? "Ops" : folderBox.Text.Trim(),
            ["body"] = bodyBox.Text.Trim(),
            ["tags"] = ParseTagsArray(tagsBox.Text),
        };
        var replaced = false;
        for (var i = 0; i < arr.Count; i++)
        {
            if (arr[i]?["id"]?.GetValue<string>() == sid) { arr[i] = node; replaced = true; break; }
        }
        if (!replaced) arr.Add(node);
        SaveVaultAndReload(vaultObj);
        ShowToast(isEdit ? "Snippet updated" : "Snippet saved");
    }

    // ─── 10. Workspace Editor (Primary + Secondary Split Pane) ─────────────────
    private async Task ShowWorkspaceEditorDialogAsync(JsonElement? existing)
    {
        var isEdit = existing is not null;
        var wid = isEdit ? GetStr(existing!.Value, "id") : Guid.NewGuid().ToString();
        string? curPrimary = null;
        string? curSecondary = null;
        if (isEdit && existing!.Value.TryGetProperty("layout", out var lay))
            ExtractWorkspaceHostIds(lay, ref curPrimary, ref curSecondary);

        var nameBox = new TextBox { Header = "Workspace Name", PlaceholderText = "Prod API + DB Split", Text = isEdit ? GetStr(existing!.Value, "name") : "" };
        var p1Combo = new ComboBox { Header = "Primary Pane Host", HorizontalAlignment = HorizontalAlignment.Stretch };
        var p2Combo = new ComboBox { Header = "Secondary Split Pane (optional)", HorizontalAlignment = HorizontalAlignment.Stretch };
        p2Combo.Items.Add(new ComboBoxItem { Content = "Single Pane (None)", Tag = "" });
        p2Combo.Items.Add(new ComboBoxItem { Content = "Local Shell (ConPTY)", Tag = "__local_pty__" });

        var sel1 = 0;
        var sel2 = curSecondary == "__local_pty__" ? 1 : 0;
        for (var i = 0; i < _hosts.Count; i++)
        {
            var hid = GetStr(_hosts[i], "id");
            var txt = $"{GetStr(_hosts[i], "label")} ({GetStr(_hosts[i], "address")})";
            p1Combo.Items.Add(new ComboBoxItem { Content = txt, Tag = hid });
            p2Combo.Items.Add(new ComboBoxItem { Content = txt, Tag = hid });
            if (hid == curPrimary) sel1 = i;
            if (hid == curSecondary) sel2 = i + 2;
        }
        if (_hosts.Count > 0) p1Combo.SelectedIndex = sel1;
        p2Combo.SelectedIndex = sel2;

        var panel = new StackPanel { Spacing = 8, MinWidth = 460 };
        panel.Children.Add(nameBox);
        panel.Children.Add(p1Combo);
        panel.Children.Add(p2Combo);

        var dialog = new ContentDialog
        {
            Title = isEdit ? "Edit Split Workspace" : "New Split Workspace",
            Content = panel,
            PrimaryButtonText = "Save",
            CloseButtonText = "Cancel",
            DefaultButton = ContentDialogButton.Primary,
        };
        if (await ShowDialogSafeAsync(dialog) != ContentDialogResult.Primary) return;
        if (string.IsNullOrWhiteSpace(nameBox.Text)) return;

        var h1 = (p1Combo.SelectedItem as ComboBoxItem)?.Tag as string ?? "";
        var h2 = (p2Combo.SelectedItem as ComboBoxItem)?.Tag as string ?? "";
        JsonNode layoutNode = string.IsNullOrEmpty(h2)
            ? new JsonObject { ["Leaf"] = new JsonObject { ["host_id"] = h1 } }
            : new JsonObject
            {
                ["Split"] = new JsonObject
                {
                    ["axis"] = "vertical",
                    ["ratio"] = 0.5,
                    ["first"] = new JsonObject { ["Leaf"] = new JsonObject { ["host_id"] = h1 } },
                    ["second"] = new JsonObject { ["Leaf"] = new JsonObject { ["host_id"] = h2 } },
                }
            };

        var vaultObj = LoadOrCreateVaultObject();
        var arr = vaultObj["workspaces"] as JsonArray ?? new JsonArray();
        vaultObj["workspaces"] = arr;
        var node = new JsonObject
        {
            ["id"] = wid,
            ["vault_id"] = EffectiveWriteVaultScope,
            ["name"] = nameBox.Text.Trim(),
            ["layout"] = layoutNode,
        };
        var replaced = false;
        for (var i = 0; i < arr.Count; i++)
        {
            if (arr[i]?["id"]?.GetValue<string>() == wid) { arr[i] = node; replaced = true; break; }
        }
        if (!replaced) arr.Add(node);
        SaveVaultAndReload(vaultObj);
        ShowToast(isEdit ? "Workspace updated" : "Workspace saved");
    }

    // ─── 11. Multi-Client Import Wizard (Auto-Discovery + File Picker + Checkbox Preview) ───
    private async Task ShowImportWizardDialogAsync()
    {
        var p = CurrentPalette;
        var panel = new StackPanel { Spacing = 10, MinWidth = 580 };

        // Auto-discovered local sources via Rust tb_import_discover_local_json
        var discoveredWrap = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 6 };
        var discRaw = NativeBridge.ConsumeString(NativeBridge.ImportDiscoverLocalJson());
        var payloadBox = new TextBox { Header = "File Content / Paste Config", AcceptsReturn = true, Height = 96, FontFamily = new FontFamily("Cascadia Mono, Consolas"), FontSize = 11 };
        var filePathBox = new TextBox { Header = "Source File Path (optional)", PlaceholderText = @"C:\Users\you\.ssh\config" };
        var fmtCombo = new ComboBox { Header = "Source Format", HorizontalAlignment = HorizontalAlignment.Stretch };
        fmtCombo.Items.Add(new ComboBoxItem { Content = "Auto-Detect (Recommended)", Tag = "auto" });
        var fmtsRaw = NativeBridge.ConsumeString(NativeBridge.ImportFormatsJson());
        if (!string.IsNullOrWhiteSpace(fmtsRaw))
        {
            try
            {
                using var fd = JsonDocument.Parse(fmtsRaw);
                if (fd.RootElement.TryGetProperty("formats", out var fArr) && fArr.ValueKind == JsonValueKind.Array)
                {
                    foreach (var row in fArr.EnumerateArray())
                    {
                        var fid = row.TryGetProperty("id", out var iEl) ? iEl.GetString() : null;
                        var fname = row.TryGetProperty("name", out var nEl) ? nEl.GetString() : fid;
                        if (!string.IsNullOrEmpty(fid)) fmtCombo.Items.Add(new ComboBoxItem { Content = fname, Tag = fid });
                    }
                }
            }
            catch { }
        }
        fmtCombo.SelectedIndex = 0;

        if (!string.IsNullOrWhiteSpace(discRaw))
        {
            try
            {
                using var dd = JsonDocument.Parse(discRaw);
                if (dd.RootElement.TryGetProperty("sources", out var sArr) && sArr.ValueKind == JsonValueKind.Array)
                {
                    foreach (var src in sArr.EnumerateArray())
                    {
                        var sPath = src.TryGetProperty("path", out var pEl) ? pEl.GetString() ?? "" : "";
                        var sLabel = src.TryGetProperty("format_name", out var nEl) ? nEl.GetString() ?? sPath : sPath;
                        if (string.IsNullOrEmpty(sPath) || !File.Exists(sPath)) continue;
                        var chip = new Button { Content = $"Load {sLabel}", FontSize = 11, Padding = new Thickness(8, 3, 8, 3) };
                        chip.Click += (_, _) =>
                        {
                            filePathBox.Text = sPath;
                            try { payloadBox.Text = File.ReadAllText(sPath); } catch { }
                        };
                        discoveredWrap.Children.Add(chip);
                    }
                }
            }
            catch { }
        }

        var browseBtn = new Button { Content = "Choose File…" };
        browseBtn.Click += async (_, _) =>
        {
            var path = await PickSingleFileAsync("*");
            if (!string.IsNullOrEmpty(path) && File.Exists(path))
            {
                filePathBox.Text = path;
                try { payloadBox.Text = File.ReadAllText(path); } catch { }
            }
        };

        var previewPanel = new StackPanel { Spacing = 4 };
        var previewStatus = new TextBlock { Foreground = PureNeutralTokens.Brush(p.Muted), FontSize = 11.5 };
        List<(CheckBox cb, JsonNode node)> parsedHostChecks = new();
        List<JsonNode> parsedGroups = new();
        List<JsonNode> parsedTunnels = new();

        var parseBtn = new Button { Content = "Preview Connections", Background = PureNeutralTokens.Brush(p.Panel), BorderBrush = PureNeutralTokens.Brush(p.Border) };
        parseBtn.Click += (_, _) =>
        {
            previewPanel.Children.Clear();
            parsedHostChecks.Clear();
            parsedGroups.Clear();
            parsedTunnels.Clear();
            var content = payloadBox.Text;
            var path = filePathBox.Text?.Trim();
            if (string.IsNullOrWhiteSpace(content) && !string.IsNullOrWhiteSpace(path) && File.Exists(path))
            {
                content = File.ReadAllText(path);
                payloadBox.Text = content;
            }
            if (string.IsNullOrWhiteSpace(content)) { previewStatus.Text = "Select a file or paste config content first."; return; }
            var fmt = (fmtCombo.SelectedItem as ComboBoxItem)?.Tag as string ?? "auto";
            var raw = NativeBridge.ConsumeString(NativeBridge.ImportParseJson(fmt, content, string.IsNullOrWhiteSpace(path) ? null : Path.GetFileName(path), EffectiveWriteVaultScope));
            if (string.IsNullOrWhiteSpace(raw)) { previewStatus.Text = "Parser returned empty response."; return; }
            try
            {
                var root = JsonNode.Parse(raw) as JsonObject;
                if (root is null || root["ok"]?.GetValue<bool>() != true)
                {
                    previewStatus.Text = root?["error"]?.GetValue<string>() ?? "Parse failed";
                    return;
                }
                if (root["groups"] is JsonArray ga) foreach (var g in ga) if (g is not null) parsedGroups.Add(g.DeepClone());
                if (root["tunnels"] is JsonArray ta) foreach (var t in ta) if (t is not null) parsedTunnels.Add(t.DeepClone());
                if (root["hosts"] is JsonArray ha)
                {
                    foreach (var h in ha)
                    {
                        if (h is null) continue;
                        var cb = new CheckBox
                        {
                            Content = $"{h["label"]?.GetValue<string>() ?? "Host"} — {h["address"]?.GetValue<string>() ?? ""}:{h["port"]?.GetValue<int>() ?? 22}",
                            IsChecked = true,
                            FontSize = 12,
                        };
                        parsedHostChecks.Add((cb, h.DeepClone()));
                        previewPanel.Children.Add(cb);
                    }
                }
                previewStatus.Text = $"Detected {root["detected_format_name"]?.GetValue<string>() ?? fmt}: {parsedHostChecks.Count} host(s), {parsedGroups.Count} group(s), {parsedTunnels.Count} tunnel(s).";
            }
            catch (Exception ex) { previewStatus.Text = ex.Message; }
        };

        var fileRow = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        fileRow.Children.Add(browseBtn);
        fileRow.Children.Add(parseBtn);

        if (discoveredWrap.Children.Count > 0)
        {
            panel.Children.Add(new TextBlock { Text = "Auto-discovered local configs:", Foreground = PureNeutralTokens.Brush(p.Muted), FontSize = 11.5 });
            panel.Children.Add(discoveredWrap);
        }
        panel.Children.Add(fmtCombo);
        panel.Children.Add(filePathBox);
        panel.Children.Add(fileRow);
        panel.Children.Add(payloadBox);
        panel.Children.Add(previewStatus);
        panel.Children.Add(new ScrollViewer { MaxHeight = 160, Content = previewPanel });

        var dialog = new ContentDialog
        {
            Title = "Import Connections (OpenSSH, PuTTY, MobaXterm, Termius, Tabby, RDP…)",
            Content = new ScrollViewer { Content = panel, MaxHeight = 520 },
            PrimaryButtonText = "Import Selected",
            CloseButtonText = "Cancel",
            DefaultButton = ContentDialogButton.Primary,
        };
        if (await ShowDialogSafeAsync(dialog) != ContentDialogResult.Primary) return;

        // If user clicked Import directly without clicking Preview, parse automatically
        if (parsedHostChecks.Count == 0 && (!string.IsNullOrWhiteSpace(payloadBox.Text) || (!string.IsNullOrWhiteSpace(filePathBox.Text) && File.Exists(filePathBox.Text.Trim()))))
        {
            var content = !string.IsNullOrWhiteSpace(payloadBox.Text) ? payloadBox.Text : File.ReadAllText(filePathBox.Text.Trim());
            var fmt = (fmtCombo.SelectedItem as ComboBoxItem)?.Tag as string ?? "auto";
            var raw = NativeBridge.ConsumeString(NativeBridge.ImportParseJson(fmt, content, string.IsNullOrWhiteSpace(filePathBox.Text) ? null : Path.GetFileName(filePathBox.Text.Trim()), EffectiveWriteVaultScope));
            if (!string.IsNullOrWhiteSpace(raw) && JsonNode.Parse(raw) is JsonObject r && r["ok"]?.GetValue<bool>() == true)
            {
                if (r["groups"] is JsonArray ga) foreach (var g in ga) if (g is not null) parsedGroups.Add(g.DeepClone());
                if (r["tunnels"] is JsonArray ta) foreach (var t in ta) if (t is not null) parsedTunnels.Add(t.DeepClone());
                if (r["hosts"] is JsonArray ha) foreach (var h in ha) if (h is not null) parsedHostChecks.Add((new CheckBox { IsChecked = true }, h.DeepClone()));
            }
        }

        var vaultObj = LoadOrCreateVaultObject();
        var groupsArr = vaultObj["groups"] as JsonArray ?? new JsonArray();
        var hostsArr = vaultObj["hosts"] as JsonArray ?? new JsonArray();
        var tunnelsArr = vaultObj["tunnels"] as JsonArray ?? new JsonArray();
        vaultObj["groups"] = groupsArr;
        vaultObj["hosts"] = hostsArr;
        vaultObj["tunnels"] = tunnelsArr;

        var existingG = groupsArr.Select(x => x?["id"]?.GetValue<string>() ?? "").ToHashSet();
        var existingH = hostsArr.Select(x => x?["id"]?.GetValue<string>() ?? "").ToHashSet();
        var existingT = tunnelsArr.Select(x => x?["id"]?.GetValue<string>() ?? "").ToHashSet();

        var addedG = 0;
        var addedH = 0;
        var addedT = 0;
        foreach (var g in parsedGroups)
        {
            var id = g["id"]?.GetValue<string>() ?? Guid.NewGuid().ToString();
            if (existingG.Add(id)) { groupsArr.Add(g); addedG++; }
        }
        foreach (var (cb, h) in parsedHostChecks)
        {
            if (cb.IsChecked != true) continue;
            var id = h["id"]?.GetValue<string>() ?? Guid.NewGuid().ToString();
            if (existingH.Add(id)) { hostsArr.Add(h); addedH++; }
        }
        foreach (var t in parsedTunnels)
        {
            var id = t["id"]?.GetValue<string>() ?? Guid.NewGuid().ToString();
            if (existingT.Add(id)) { tunnelsArr.Add(t); addedT++; }
        }
        SaveVaultAndReload(vaultObj);
        ShowToast($"Imported {addedH} host(s), {addedG} group(s), {addedT} tunnel(s)");
    }

    // ─── 12. Account, OAuth2 PKCE Loopback & Self-Hosted Modal (Ctrl+,) ────────
    private async Task ShowAccountModalAsync()
    {
        var p = CurrentPalette;
        var panel = new StackPanel { Spacing = 12, MinWidth = 420 };
        var signedIn = !string.IsNullOrWhiteSpace(_accessToken);
        var statusLine = new TextBlock { Foreground = PureNeutralTokens.Brush(p.Muted), FontSize = 12, TextWrapping = TextWrapping.Wrap };
        CancellationTokenSource? oauthCts = null;

        var dialog = new ContentDialog
        {
            Title = signedIn ? "TermBase Account & Sync" : "Sign in to TermBase",
            Content = panel,
            CloseButtonText = "Done",
        };

        if (signedIn)
        {
            panel.Children.Add(new Border
            {
                Background = PureNeutralTokens.Brush(p.Zebra),
                BorderBrush = PureNeutralTokens.Brush(p.Border),
                BorderThickness = new Thickness(1),
                CornerRadius = new CornerRadius(8),
                Padding = new Thickness(12),
                Child = new StackPanel
                {
                    Spacing = 4,
                    Children =
                    {
                        new TextBlock { Text = string.IsNullOrEmpty(_cachedAccountEmail) ? "Signed In" : _cachedAccountEmail, Foreground = PureNeutralTokens.Brush(p.Text), FontSize = 14, FontWeight = Microsoft.UI.Text.FontWeights.Bold },
                        new TextBlock { Text = $"Server: {_serverOrigin}", Foreground = PureNeutralTokens.Brush(p.Muted), FontFamily = new FontFamily("Cascadia Mono, Consolas"), FontSize = 11 },
                        new TextBlock { Text = $"{_orgs.Count} organization(s) · {_teams.Count} team(s) · {_invitations.Count} pending invite(s)", Foreground = PureNeutralTokens.Brush(p.BrandEmerald), FontSize = 11.5 },
                    }
                }
            });

            var syncBtn = new Button { Content = "Sync Vaults & Organizations Now", HorizontalAlignment = HorizontalAlignment.Stretch, Background = PureNeutralTokens.Brush(p.BrandEmerald), Foreground = PureNeutralTokens.Brush(p.PrimaryButtonFg), FontWeight = Microsoft.UI.Text.FontWeights.SemiBold };
            syncBtn.Click += async (_, _) => { dialog.Hide(); await RefreshCloudWorkspaceAsync(); };

            var portalUrl = _serverOrigin.Contains("api.termbase.app", StringComparison.OrdinalIgnoreCase) ? "https://account.termbase.app" : _serverOrigin.TrimEnd('/');
            var portalBtn = new Button { Content = "Open Web Account Portal ↗", HorizontalAlignment = HorizontalAlignment.Stretch };
            portalBtn.Click += async (_, _) => { if (Uri.TryCreate(portalUrl, UriKind.Absolute, out var u)) await Windows.System.Launcher.LaunchUriAsync(u); };

            var signOutBtn = new Button { Content = "Sign Out", HorizontalAlignment = HorizontalAlignment.Stretch, Foreground = PureNeutralTokens.Brush("#E5484D") };
            signOutBtn.Click += (_, _) => { dialog.Hide(); SignOutAccount(); };

            panel.Children.Add(syncBtn);
            panel.Children.Add(portalBtn);
            panel.Children.Add(signOutBtn);
        }
        else
        {
            panel.Children.Add(new TextBlock
            {
                Text = "Sync encrypted hosts, SSH keys, and team vaults across macOS, Linux, and Windows.",
                Foreground = PureNeutralTokens.Brush(p.Muted),
                FontSize = 12,
                TextWrapping = TextWrapping.Wrap,
            });

            async Task RunPkceAsync(string? prov)
            {
                oauthCts?.Cancel();
                oauthCts = new CancellationTokenSource();
                statusLine.Text = "Waiting for sign-in in your browser…";
                var res = await OAuthLoopbackService.SignInInteractiveAsync(_serverOrigin, prov, oauthCts.Token);
                if (res.Ok && !string.IsNullOrWhiteSpace(res.AccessToken))
                {
                    _accessToken = res.AccessToken;
                    SetVaultSecret("cloud", "oauth-access-token", res.AccessToken);
                    dialog.Hide();
                    await RefreshCloudWorkspaceAsync();
                    ShowToast("Signed in to TermBase");
                }
                else
                {
                    statusLine.Text = res.Error ?? "Sign-in failed.";
                }
            }

            var googleBtn = new Button
            {
                Content = "Continue with Google",
                HorizontalAlignment = HorizontalAlignment.Stretch,
                Height = 36,
                Background = PureNeutralTokens.Brush("#F5F5F5"),
                Foreground = PureNeutralTokens.Brush("#111111"),
                FontWeight = Microsoft.UI.Text.FontWeights.SemiBold,
                CornerRadius = new CornerRadius(7),
            };
            googleBtn.Click += async (_, _) => await RunPkceAsync("google");

            var emailBtn = new Button
            {
                Content = "Continue with Email or Passkey  →",
                HorizontalAlignment = HorizontalAlignment.Stretch,
                Height = 36,
                Background = PureNeutralTokens.Brush(p.Panel),
                BorderBrush = PureNeutralTokens.Brush(p.Border),
                Foreground = PureNeutralTokens.Brush(p.Text),
                FontWeight = Microsoft.UI.Text.FontWeights.SemiBold,
                CornerRadius = new CornerRadius(7),
            };
            emailBtn.Click += async (_, _) => await RunPkceAsync(null);

            var tokenBox = new PasswordBox { PlaceholderText = "Paste desktop token from account.termbase.app…" };
            var tokenBtn = new Button { Content = "Connect Token & Sync", Background = PureNeutralTokens.Brush(p.BrandEmerald), Foreground = PureNeutralTokens.Brush(p.PrimaryButtonFg), FontWeight = Microsoft.UI.Text.FontWeights.SemiBold };
            tokenBtn.Click += async (_, _) =>
            {
                var tok = tokenBox.Password?.Trim();
                if (string.IsNullOrEmpty(tok)) return;
                _accessToken = tok;
                SetVaultSecret("cloud", "oauth-access-token", tok);
                dialog.Hide();
                await RefreshCloudWorkspaceAsync();
            };
            var tokenExp = new Expander { Header = "Paste desktop token from web portal", HorizontalAlignment = HorizontalAlignment.Stretch, Content = new StackPanel { Spacing = 8, Children = { tokenBox, tokenBtn } } };

            panel.Children.Add(googleBtn);
            panel.Children.Add(emailBtn);
            panel.Children.Add(statusLine);
            panel.Children.Add(tokenExp);
        }

        // Self-hosted server selector (always available)
        var originBox = new TextBox { PlaceholderText = "https://termbase.company.internal", Text = _serverOrigin };
        var originBtns = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        var applyOriginBtn = new Button { Content = "Use Server", Background = PureNeutralTokens.Brush(p.BrandEmerald), Foreground = PureNeutralTokens.Brush(p.PrimaryButtonFg) };
        applyOriginBtn.Click += (_, _) =>
        {
            var c = originBox.Text?.Trim().TrimEnd('/') ?? "";
            if (c.StartsWith("https://", StringComparison.OrdinalIgnoreCase) || c.StartsWith("http://127.0.0.1", StringComparison.OrdinalIgnoreCase))
            {
                _serverOrigin = c;
                SavePersistedCloudCache();
                ShowToast($"Server set to {_serverOrigin}");
            }
        };
        var resetOriginBtn = new Button { Content = "Reset to TermBase Cloud" };
        resetOriginBtn.Click += (_, _) =>
        {
            _serverOrigin = "https://api.termbase.app";
            originBox.Text = _serverOrigin;
            SavePersistedCloudCache();
            ShowToast("Reset to TermBase Cloud");
        };
        originBtns.Children.Add(applyOriginBtn);
        originBtns.Children.Add(resetOriginBtn);
        panel.Children.Add(new Expander { Header = "Self-hosted server", HorizontalAlignment = HorizontalAlignment.Stretch, Content = new StackPanel { Spacing = 8, Children = { originBox, originBtns } } });

        await ShowDialogSafeAsync(dialog);
        oauthCts?.Cancel();
    }

    // ─── Helper: FileOpenPicker & Detail Rows ──────────────────────────────────
    private async Task<string?> PickSingleFileAsync(string ext)
    {
        try
        {
            var picker = new FileOpenPicker();
            picker.FileTypeFilter.Add(ext);
            InitializeWithWindow.Initialize(picker, WindowNative.GetWindowHandle(this));
            var file = await picker.PickSingleFileAsync();
            return file?.Path;
        }
        catch
        {
            return null;
        }
    }

    private UIElement MakeDetailRow(string label, string value, ThemePalette p, bool copyable = false)
    {
        var g = new Grid { ColumnSpacing = 8 };
        g.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(130) });
        g.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        g.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

        g.Children.Add(new TextBlock { Text = label, Foreground = PureNeutralTokens.Brush(p.Muted), FontSize = 12, VerticalAlignment = VerticalAlignment.Center });
        var valTxt = new TextBlock { Text = value, Foreground = PureNeutralTokens.Brush(p.Text), FontFamily = new FontFamily("Cascadia Mono, Consolas"), FontSize = 12, TextWrapping = TextWrapping.Wrap, IsTextSelectionEnabled = true, VerticalAlignment = VerticalAlignment.Center };
        Grid.SetColumn(valTxt, 1);
        g.Children.Add(valTxt);
        if (copyable && !string.IsNullOrEmpty(value))
        {
            var cpBtn = new Button { Content = "Copy", FontSize = 10.5, Padding = new Thickness(6, 2, 6, 2) };
            cpBtn.Click += (_, _) =>
            {
                var pkg = new DataPackage();
                pkg.SetText(value);
                Clipboard.SetContent(pkg);
                ShowToast($"Copied {label}");
            };
            Grid.SetColumn(cpBtn, 2);
            g.Children.Add(cpBtn);
        }
        return g;
    }

    private UIElement MakeSectionLabel(string text) => new TextBlock
    {
        Text = text,
        Foreground = PureNeutralTokens.Brush(CurrentPalette.Muted),
        FontSize = 10,
        FontWeight = Microsoft.UI.Text.FontWeights.Bold,
        Margin = new Thickness(2, 6, 0, 2),
    };

    private static string JoinTags(JsonElement el)
    {
        if (!el.TryGetProperty("tags", out var t) || t.ValueKind != JsonValueKind.Array) return "";
        return string.Join(", ", t.EnumerateArray().Where(x => x.ValueKind == JsonValueKind.String).Select(x => x.GetString()));
    }

    private static JsonArray ParseTagsArray(string? raw)
    {
        var arr = new JsonArray();
        if (string.IsNullOrWhiteSpace(raw)) return arr;
        foreach (var part in raw.Split(',', StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries))
            arr.Add(part);
        return arr;
    }
}
