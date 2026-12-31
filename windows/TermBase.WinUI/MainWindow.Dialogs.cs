using System.Diagnostics;
using System.Net.Sockets;
using System.Text.Json;
using System.Text.Json.Nodes;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Markup;
using Microsoft.UI.Xaml.Media;
using TermBase.WinUI.Interop;
using TermBase.WinUI.Models;
using TermBase.WinUI.Services;
using TermBase.WinUI.Theme;
using Windows.ApplicationModel.DataTransfer;
using Windows.Security.Credentials.UI;
using Windows.Storage.Pickers;
using Windows.System;
using WinRT.Interop;

namespace TermBase.WinUI;

public sealed partial class MainWindow
{
    private static FrameworkElement BuildTermBaseAppMark(double size)
    {
        var corner = Math.Round(size * 0.26, 1);
        var inner = Math.Round(size * 0.56, 1);
        var xaml = $"""
            <Border xmlns="http://schemas.microsoft.com/winfx/2006/xaml/presentation"
                    Width="{size}" Height="{size}" CornerRadius="{corner}"
                    BorderBrush="#7322C55E" BorderThickness="1.2">
              <Border.Background>
                <LinearGradientBrush StartPoint="0,0" EndPoint="1,1">
                  <GradientStop Color="#292929" Offset="0" />
                  <GradientStop Color="#1A1A1A" Offset="1" />
                </LinearGradientBrush>
              </Border.Background>
              <Viewbox Width="{inner}" Height="{inner}">
                <Canvas Width="24" Height="24">
                  <Path Data="M4.5,6.5 L11.5,12 L4.5,17.5" Stroke="#22C55E" StrokeThickness="2.8" StrokeStartLineCap="Round" StrokeEndLineCap="Round" StrokeLineJoin="Round" />
                  <Rectangle Canvas.Left="13" Canvas.Top="15.2" Width="7" Height="2.6" RadiusX="1.2" RadiusY="1.2" Fill="#EBEBEB" />
                </Canvas>
              </Viewbox>
            </Border>
            """;
        return (FrameworkElement)XamlReader.Load(xaml);
    }

    private static UIElement BuildGoogleLogoMark(double size)
    {
        var xaml = $"""
            <Viewbox xmlns="http://schemas.microsoft.com/winfx/2006/xaml/presentation" Width="{size}" Height="{size}">
              <Canvas Width="24" Height="24">
                <Path Fill="#4285F4" Data="M22.56,12.25 C22.56,11.47 22.49,10.72 22.36,10 L12,10 L12,14.26 L17.92,14.26 C17.66,15.63 16.88,16.79 15.71,17.57 L15.71,20.34 L19.28,20.34 C21.36,18.42 22.56,15.6 22.56,12.25 Z" />
                <Path Fill="#34A853" Data="M12,23 C14.97,23 17.46,22.02 19.28,20.34 L15.71,17.57 C14.73,18.23 13.48,18.63 12,18.63 C9.14,18.63 6.71,16.7 5.84,14.1 L2.18,14.1 L2.18,16.94 C3.99,20.53 7.7,23 12,23 Z" />
                <Path Fill="#FBBC05" Data="M5.84,14.09 C5.62,13.43 5.49,12.73 5.49,12 C5.49,11.27 5.62,10.57 5.84,9.91 L5.84,7.07 L2.18,7.07 C1.43,8.55 1,10.22 1,12 C1,13.78 1.43,15.45 2.18,16.93 L5.03,14.71 L5.84,14.09 Z" />
                <Path Fill="#EA4335" Data="M12,5.38 C13.62,5.38 15.06,5.94 16.21,7.02 L19.36,3.87 C17.45,2.09 14.97,1 12,1 C7.7,1 3.99,3.47 2.18,7.07 L5.84,9.91 C6.71,7.31 9.14,5.38 12,5.38 Z" />
              </Canvas>
            </Viewbox>
            """;
        return (UIElement)XamlReader.Load(xaml);
    }

    private static string ProtocolGlyph(string proto) => proto.ToLowerInvariant() switch
    {
        "rdp" => "\uE7F4",
        "sftp" => "\uE8B7",
        "serial" => "\uE88E",
        "mosh" => "\uE701",
        "aws_ssm" or "kubectl_exec" => "\uE753",
        _ => "\uE756",
    };

    private Task<ContentDialogResult> ShowOverlayModalAsync(
        string title,
        UIElement content,
        string? primaryText = null,
        string? secondaryText = null,
        string? closeText = "Cancel",
        double width = 500,
        double maxHeight = 640,
        string? subtitle = null,
        bool primaryDestructive = false,
        string? headerBannerBgHex = null,
        string? headerIconGlyph = null,
        string? headerIconFgHex = null)
    {
        var p = CurrentPalette;
        var tcs = new TaskCompletionSource<ContentDialogResult>();

        var card = new Border
        {
            Width = width,
            MaxHeight = maxHeight,
            Background = PureNeutralTokens.Brush(p.Panel),
            BorderBrush = PureNeutralTokens.Brush(p.Border),
            BorderThickness = new Thickness(1),
            CornerRadius = new CornerRadius(12),
            Shadow = new ThemeShadow(),
        };

        var shell = new Grid();
        shell.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        shell.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        shell.RowDefinitions.Add(new RowDefinition { Height = new GridLength(1, GridUnitType.Star) });
        shell.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        shell.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });

        var hasBanner = !string.IsNullOrEmpty(headerBannerBgHex);
        var hdrGrid = new Grid { Padding = new Thickness(18, 14, 14, 14), ColumnSpacing = 10 };
        if (hasBanner)
            hdrGrid.Background = PureNeutralTokens.Brush(headerBannerBgHex!);
        hdrGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        hdrGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

        var hdrLeft = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 10, VerticalAlignment = VerticalAlignment.Center };
        if (!string.IsNullOrEmpty(headerIconGlyph))
        {
            hdrLeft.Children.Add(new FontIcon
            {
                Glyph = headerIconGlyph,
                FontSize = 16,
                Foreground = PureNeutralTokens.Brush(headerIconFgHex ?? (hasBanner ? "#FFFFFF" : p.BrandEmerald)),
                VerticalAlignment = VerticalAlignment.Center,
            });
        }
        var titleStack = new StackPanel { Spacing = 2, VerticalAlignment = VerticalAlignment.Center };
        titleStack.Children.Add(new TextBlock
        {
            Text = title,
            Foreground = PureNeutralTokens.Brush(hasBanner ? "#FFFFFF" : p.Text),
            FontSize = 15,
            FontWeight = Microsoft.UI.Text.FontWeights.SemiBold,
            TextWrapping = TextWrapping.WrapWholeWords,
        });
        if (!string.IsNullOrEmpty(subtitle))
        {
            titleStack.Children.Add(new TextBlock
            {
                Text = subtitle,
                Foreground = PureNeutralTokens.Brush(hasBanner ? "#E5E5E5" : p.Muted),
                FontSize = 11.5,
                TextWrapping = TextWrapping.WrapWholeWords,
            });
        }
        hdrLeft.Children.Add(titleStack);

        var closeX = new Button
        {
            Content = new FontIcon
            {
                Glyph = "\uE711",
                FontSize = 10.5,
                Foreground = PureNeutralTokens.Brush(hasBanner ? "#FFFFFF" : p.Muted),
            },
            Background = PureNeutralTokens.Brush(hasBanner ? "#33000000" : p.Zebra),
            BorderBrush = PureNeutralTokens.Brush(hasBanner ? "#44FFFFFF" : p.Border),
            BorderThickness = new Thickness(1),
            Width = 26,
            Height = 26,
            Padding = new Thickness(0),
            CornerRadius = new CornerRadius(13),
            VerticalAlignment = VerticalAlignment.Center,
        };
        ToolTipService.SetToolTip(closeX, "Close (Esc)");
        closeX.Click += (_, _) =>
        {
            tcs.TrySetResult(ContentDialogResult.None);
            CloseFloatingOverlay();
        };

        Grid.SetColumn(hdrLeft, 0);
        Grid.SetColumn(closeX, 1);
        hdrGrid.Children.Add(hdrLeft);
        hdrGrid.Children.Add(closeX);
        Grid.SetRow(hdrGrid, 0);
        shell.Children.Add(hdrGrid);

        var topDiv = new Border { Height = 1, Background = PureNeutralTokens.Brush(p.Border) };
        Grid.SetRow(topDiv, 1);
        shell.Children.Add(topDiv);

        var bodyScroll = new ScrollViewer
        {
            VerticalScrollBarVisibility = ScrollBarVisibility.Auto,
            HorizontalScrollMode = ScrollMode.Disabled,
            HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled,
            Padding = new Thickness(18, 14, 18, 14),
            Content = content,
        };
        Grid.SetRow(bodyScroll, 2);
        shell.Children.Add(bodyScroll);

        var botDiv = new Border { Height = 1, Background = PureNeutralTokens.Brush(p.Border) };
        Grid.SetRow(botDiv, 3);
        shell.Children.Add(botDiv);

        var footerBar = new Border
        {
            Background = PureNeutralTokens.Brush(p.Rail),
            Padding = new Thickness(18, 11, 18, 11),
            CornerRadius = new CornerRadius(0, 0, 11, 11),
        };
        var footerBtns = new StackPanel
        {
            Orientation = Orientation.Horizontal,
            HorizontalAlignment = HorizontalAlignment.Right,
            Spacing = 8,
        };
        if (!string.IsNullOrEmpty(closeText))
        {
            var cBtn = new Button
            {
                Content = closeText,
                Background = PureNeutralTokens.Brush(p.Panel),
                BorderBrush = PureNeutralTokens.Brush(p.Border),
                BorderThickness = new Thickness(1),
                Foreground = PureNeutralTokens.Brush(p.Text),
                CornerRadius = new CornerRadius(7),
                Padding = new Thickness(14, 6, 14, 6),
                FontSize = 12,
            };
            cBtn.Click += (_, _) =>
            {
                tcs.TrySetResult(ContentDialogResult.None);
                CloseFloatingOverlay();
            };
            footerBtns.Children.Add(cBtn);
        }
        if (!string.IsNullOrEmpty(secondaryText))
        {
            var sBtn = new Button
            {
                Content = secondaryText,
                Background = PureNeutralTokens.Brush(p.Panel),
                BorderBrush = PureNeutralTokens.Brush(p.Border),
                BorderThickness = new Thickness(1),
                Foreground = PureNeutralTokens.Brush(p.Text),
                CornerRadius = new CornerRadius(7),
                Padding = new Thickness(14, 6, 14, 6),
                FontSize = 12,
            };
            sBtn.Click += (_, _) =>
            {
                tcs.TrySetResult(ContentDialogResult.Secondary);
                CloseFloatingOverlay();
            };
            footerBtns.Children.Add(sBtn);
        }
        if (!string.IsNullOrEmpty(primaryText))
        {
            var pBtn = new Button
            {
                Content = primaryText,
                Background = PureNeutralTokens.Brush(primaryDestructive ? "#E5484D" : p.BrandEmerald),
                BorderThickness = new Thickness(0),
                Foreground = PureNeutralTokens.Brush(primaryDestructive ? "#FFFFFF" : p.PrimaryButtonFg),
                FontWeight = Microsoft.UI.Text.FontWeights.SemiBold,
                CornerRadius = new CornerRadius(7),
                Padding = new Thickness(16, 6, 16, 6),
                FontSize = 12,
            };
            pBtn.Click += (_, _) =>
            {
                tcs.TrySetResult(ContentDialogResult.Primary);
                CloseFloatingOverlay();
            };
            footerBtns.Children.Add(pBtn);
        }
        footerBar.Child = footerBtns;
        Grid.SetRow(footerBar, 4);
        shell.Children.Add(footerBar);

        card.Child = shell;
        ShowFloatingOverlay(card, () => tcs.TrySetResult(ContentDialogResult.None));
        return tcs.Task;
    }

    // ─── 1. Floating Spotlight Command Palette (Ctrl+K — 1:1 macOS parity, ZERO ContentDialog "Esc" footer!) ───
    private Task ShowCommandPaletteAsync()
    {
        var p = CurrentPalette;
        var card = new Border
        {
            Width = 560,
            Background = PureNeutralTokens.Brush(p.Panel),
            BorderBrush = PureNeutralTokens.Brush(p.Border),
            BorderThickness = new Thickness(1),
            CornerRadius = new CornerRadius(12),
            Shadow = new ThemeShadow(),
        };

        var layout = new Grid();
        layout.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        layout.RowDefinitions.Add(new RowDefinition { Height = new GridLength(1, GridUnitType.Star) });
        layout.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });

        // Top Search Header (magnifying glass + clean borderless input + clear + subtle ESC keycap pill)
        var headerGrid = new Grid { Padding = new Thickness(14, 10, 14, 10), ColumnSpacing = 10 };
        headerGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        headerGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        headerGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        headerGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

        var searchIcon = new FontIcon { Glyph = "\uE721", FontSize = 14, Foreground = PureNeutralTokens.Brush(p.Muted), VerticalAlignment = VerticalAlignment.Center };
        var queryBox = new TextBox
        {
            PlaceholderText = "Search hosts, actions, or commands…",
            Background = new SolidColorBrush(Microsoft.UI.Colors.Transparent),
            BorderThickness = new Thickness(0),
            Foreground = PureNeutralTokens.Brush(p.Text),
            FontSize = 14,
            Padding = new Thickness(0, 4, 0, 4),
            VerticalAlignment = VerticalAlignment.Center,
        };
        var clearBtn = new Button
        {
            Content = new FontIcon { Glyph = "\uE711", FontSize = 10, Foreground = PureNeutralTokens.Brush(p.Muted) },
            Background = new SolidColorBrush(Microsoft.UI.Colors.Transparent),
            BorderThickness = new Thickness(0),
            Padding = new Thickness(4),
            Visibility = Visibility.Collapsed,
            VerticalAlignment = VerticalAlignment.Center,
        };
        var escHintPill = new Border
        {
            Background = PureNeutralTokens.Brush(p.Canvas),
            BorderBrush = PureNeutralTokens.Brush(p.Border),
            BorderThickness = new Thickness(1),
            CornerRadius = new CornerRadius(5),
            Padding = new Thickness(6, 2, 6, 2),
            VerticalAlignment = VerticalAlignment.Center,
            Child = new TextBlock { Text = "ESC", FontFamily = new FontFamily("Cascadia Mono, Consolas"), FontSize = 9.5, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold, Foreground = PureNeutralTokens.Brush(p.Muted) },
        };
        Grid.SetColumn(searchIcon, 0);
        Grid.SetColumn(queryBox, 1);
        Grid.SetColumn(clearBtn, 2);
        Grid.SetColumn(escHintPill, 3);
        headerGrid.Children.Add(searchIcon);
        headerGrid.Children.Add(queryBox);
        headerGrid.Children.Add(clearBtn);
        headerGrid.Children.Add(escHintPill);

        var headerBorder = new Border
        {
            Background = PureNeutralTokens.Brush(p.Toolbar),
            BorderBrush = PureNeutralTokens.Brush(p.Border),
            BorderThickness = new Thickness(0, 0, 0, 1),
            CornerRadius = new CornerRadius(12, 12, 0, 0),
            Child = headerGrid,
        };
        Grid.SetRow(headerBorder, 0);
        layout.Children.Add(headerBorder);

        var resultsPanel = new StackPanel { Spacing = 2, Padding = new Thickness(8) };
        var scroll = new ScrollViewer { MaxHeight = 380, Content = resultsPanel };
        Grid.SetRow(scroll, 1);
        layout.Children.Add(scroll);

        // Subtle Bottom Keyboard Hint Bar (matching macOS CommandPaletteSheet 1:1)
        var footerGrid = new Grid { Padding = new Thickness(14, 7, 14, 7) };
        footerGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        footerGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        var leftHint = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 6, VerticalAlignment = VerticalAlignment.Center };
        leftHint.Children.Add(new FontIcon { Glyph = "\uE751", FontSize = 10, Foreground = PureNeutralTokens.Brush(p.Muted) });
        leftHint.Children.Add(new TextBlock { Text = "Click or Enter to open  ·  ↑↓ to navigate", FontSize = 10.5, Foreground = PureNeutralTokens.Brush(p.Muted) });
        var rightHint = new TextBlock { Text = "Esc to dismiss", FontSize = 10.5, Foreground = PureNeutralTokens.Brush(p.Muted), VerticalAlignment = VerticalAlignment.Center };
        Grid.SetColumn(rightHint, 1);
        footerGrid.Children.Add(leftHint);
        footerGrid.Children.Add(rightHint);
        var footerBorder = new Border
        {
            Background = PureNeutralTokens.Brush(p.Toolbar),
            BorderBrush = PureNeutralTokens.Brush(p.Border),
            BorderThickness = new Thickness(0, 1, 0, 0),
            CornerRadius = new CornerRadius(0, 0, 12, 12),
            Child = footerGrid,
        };
        Grid.SetRow(footerBorder, 2);
        layout.Children.Add(footerBorder);

        card.Child = layout;

        var selectableRows = new List<(Border rowBorder, Action invoke)>();
        var selectedIdx = 0;

        void RefreshSelectionHighlight()
        {
            for (var i = 0; i < selectableRows.Count; i++)
            {
                var isSel = i == selectedIdx;
                selectableRows[i].rowBorder.Background = isSel
                    ? PureNeutralTokens.Brush(p.Hover)
                    : new SolidColorBrush(Microsoft.UI.Colors.Transparent);
                selectableRows[i].rowBorder.BorderBrush = isSel
                    ? PureNeutralTokens.Brush(p.Border)
                    : new SolidColorBrush(Microsoft.UI.Colors.Transparent);
            }
        }

        void RunAndClose(Action act)
        {
            CloseFloatingOverlay();
            act();
        }

        void Populate()
        {
            resultsPanel.Children.Clear();
            selectableRows.Clear();
            selectedIdx = 0;
            var q = queryBox.Text?.Trim().ToLowerInvariant() ?? "";
            clearBtn.Visibility = string.IsNullOrEmpty(q) ? Visibility.Collapsed : Visibility.Visible;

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
                    var port = GetInt(h, "port", 22);
                    var user = GetStr(h, "username", Environment.UserName);
                    var env = GetStr(h, "environment", "default");

                    var rowBorder = new Border
                    {
                        CornerRadius = new CornerRadius(7),
                        BorderThickness = new Thickness(1),
                        Padding = new Thickness(10, 6, 8, 6),
                    };
                    var row = new Grid { ColumnSpacing = 10 };
                    row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
                    row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
                    row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

                    var iconBox = new Border
                    {
                        Width = 26,
                        Height = 26,
                        CornerRadius = new CornerRadius(6),
                        Background = PureNeutralTokens.Brush(p.Canvas),
                        BorderBrush = PureNeutralTokens.Brush(p.Border),
                        BorderThickness = new Thickness(1),
                        Child = new FontIcon { Glyph = ProtocolGlyph(proto), FontSize = 12, Foreground = PureNeutralTokens.Brush(PureNeutralTokens.EnvAccentHex(env, p)) },
                    };
                    var info = new StackPanel { VerticalAlignment = VerticalAlignment.Center };
                    info.Children.Add(new TextBlock { Text = lbl, Foreground = PureNeutralTokens.Brush(p.Text), FontSize = 12.5, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold });
                    info.Children.Add(new TextBlock { Text = $"{user}@{addr}{(port > 0 ? $":{port}" : "")}", Foreground = PureNeutralTokens.Brush(p.Muted), FontFamily = new FontFamily("Cascadia Mono, Consolas"), FontSize = 10.5 });

                    var btns = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 4, VerticalAlignment = VerticalAlignment.Center };
                    var detB = new Button { Content = new FontIcon { Glyph = "\uE946", FontSize = 11 }, Padding = new Thickness(6, 4, 6, 4), Background = PureNeutralTokens.Brush(p.Canvas), BorderBrush = PureNeutralTokens.Brush(p.Border) };
                    ToolTipService.SetToolTip(detB, "View Host Details");
                    detB.Click += (_, _) => RunAndClose(() => _ = ShowHostDetailsDialogAsync(captured));
                    var edB = new Button { Content = new FontIcon { Glyph = "\uE70F", FontSize = 11 }, Padding = new Thickness(6, 4, 6, 4), Background = PureNeutralTokens.Brush(p.Canvas), BorderBrush = PureNeutralTokens.Brush(p.Border) };
                    ToolTipService.SetToolTip(edB, "Edit Host");
                    edB.Click += (_, _) => RunAndClose(() => _ = ShowHostEditorDialogAsync(captured));
                    var connB = new Button
                    {
                        Content = new FontIcon { Glyph = "\uE768", FontSize = 10, Foreground = PureNeutralTokens.Brush(env == "production" ? "#FFFFFF" : p.PrimaryButtonFg) },
                        Padding = new Thickness(8, 4, 8, 4),
                        Background = PureNeutralTokens.Brush(env == "production" ? "#E5484D" : p.BrandEmerald),
                    };
                    ToolTipService.SetToolTip(connB, $"Connect to {lbl}");
                    connB.Click += (_, _) => RunAndClose(() => OpenHostTab(captured));
                    btns.Children.Add(detB);
                    btns.Children.Add(edB);
                    btns.Children.Add(connB);

                    Grid.SetColumn(iconBox, 0);
                    Grid.SetColumn(info, 1);
                    Grid.SetColumn(btns, 2);
                    row.Children.Add(iconBox);
                    row.Children.Add(info);
                    row.Children.Add(btns);
                    rowBorder.Child = row;
                    var rowIdx = selectableRows.Count;
                    Action invokeHost = () => RunAndClose(() => OpenHostTab(captured));
                    rowBorder.PointerEntered += (_, _) => { selectedIdx = rowIdx; RefreshSelectionHighlight(); };
                    rowBorder.Tapped += (_, _) => invokeHost();
                    selectableRows.Add((rowBorder, invokeHost));
                    resultsPanel.Children.Add(rowBorder);
                }
            }

            var actions = new (string glyph, string accentHex, string title, string subtitle, string shortcut, Action run)[]
            {
                ("\uE756", p.BrandEmerald, "New Local Shell", "Open an interactive ConPTY terminal tab", "Ctrl+T", () => OpenLocalShellTab()),
                ("\uE710", p.BrandEmerald, "New Host Connection", "SSH, RDP, Mosh, Telnet, Serial, AWS SSM, or kubectl", "Ctrl+N", () => _ = ShowHostEditorDialogAsync(null)),
                ("\uE896", p.Text, "Import Connections…", "OpenSSH, PuTTY, MobaXterm, Termius, Tabby, RDP", "Ctrl+Shift+I", () => _ = ShowImportWizardDialogAsync()),
                ("\uE945", "#A78BFA", "AI Shell Composer", "Generate safe shell commands from natural language", "Ctrl+Shift+K", () => _ = ShowAiComposerDialogAsync(_openTabs.FirstOrDefault(t => t.Id == _activeTabId))),
                ("\uE968", p.BrandEmerald, "AI Agents & MCP Server…", "Connect Claude, Cursor, Antigravity, Codex (Never Keychain)", "", () => _ = ShowMcpServerDialogAsync()),
                ("\uE700", p.Text, "Toggle Side Panel", "Show or hide vaults navigation", "Ctrl+B", () => ToggleSidebar()),
                ("\uE89F", p.Text, "Split Active Terminal", "Open or close side-by-side split pane", "Ctrl+D", () => ToggleSplitOnActiveTab()),
                ("\uE8B7", p.Text, "Open Dual-Pane SFTP", "Transfer files between local disk and remote SSH host", "", () => OpenSftpTab(null)),
                ("\uE77B", p.BrandEmerald, "Account & Cloud Sync", string.IsNullOrEmpty(_cachedAccountEmail) ? "Sign in to sync encrypted vaults" : _cachedAccountEmail, "", () => _ = ShowAccountModalAsync()),
                ("\uE895", p.BrandEmerald, "Sync Vaults Now", string.IsNullOrWhiteSpace(_accessToken) ? "Sign in first to sync vaults" : SyncBadgeText.Text, "Ctrl+Shift+S", () => _ = TriggerManualSyncAsync()),
                (_isDarkTheme ? "\uE706" : "\uE708", p.Text, "Switch Appearance", _isDarkTheme ? "Currently Dark — switch to Light" : "Currently Light — switch to Dark", "", () => ToggleTheme()),
                ("\uE895", p.Text, "Check for Software Updates", $"Installed v{AppVersion} (build {AppBuildNumber})", "", () => OpenSoftwareUpdatesModal()),
            };
            var matchedActions = actions.Where(a => string.IsNullOrEmpty(q)
                || a.title.Contains(q, StringComparison.OrdinalIgnoreCase)
                || a.subtitle.Contains(q, StringComparison.OrdinalIgnoreCase)).ToList();

            if (matchedActions.Count > 0)
            {
                resultsPanel.Children.Add(MakeSectionLabel("ACTIONS"));
                foreach (var act in matchedActions)
                {
                    var capturedRun = act.run;
                    var rowBorder = new Border
                    {
                        CornerRadius = new CornerRadius(7),
                        BorderThickness = new Thickness(1),
                        Padding = new Thickness(10, 6, 10, 6),
                    };
                    var g = new Grid { ColumnSpacing = 10 };
                    g.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
                    g.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
                    g.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

                    var iconBox = new Border
                    {
                        Width = 26,
                        Height = 26,
                        CornerRadius = new CornerRadius(6),
                        Background = PureNeutralTokens.Brush(p.Canvas),
                        BorderBrush = PureNeutralTokens.Brush(p.Border),
                        BorderThickness = new Thickness(1),
                        Child = new FontIcon { Glyph = act.glyph, FontSize = 12, Foreground = PureNeutralTokens.Brush(act.accentHex) },
                    };
                    var info = new StackPanel { VerticalAlignment = VerticalAlignment.Center };
                    info.Children.Add(new TextBlock { Text = act.title, Foreground = PureNeutralTokens.Brush(p.Text), FontSize = 12.5, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold });
                    info.Children.Add(new TextBlock { Text = act.subtitle, Foreground = PureNeutralTokens.Brush(p.Muted), FontSize = 10.5, TextTrimming = TextTrimming.CharacterEllipsis });

                    Grid.SetColumn(iconBox, 0);
                    Grid.SetColumn(info, 1);
                    g.Children.Add(iconBox);
                    g.Children.Add(info);
                    if (!string.IsNullOrEmpty(act.shortcut))
                    {
                        var kbd = new Border
                        {
                            Background = PureNeutralTokens.Brush(p.Canvas),
                            BorderBrush = PureNeutralTokens.Brush(p.Border),
                            BorderThickness = new Thickness(1),
                            CornerRadius = new CornerRadius(5),
                            Padding = new Thickness(6, 2, 6, 2),
                            VerticalAlignment = VerticalAlignment.Center,
                            Child = new TextBlock { Text = act.shortcut, Foreground = PureNeutralTokens.Brush(p.Muted), FontFamily = new FontFamily("Cascadia Mono, Consolas"), FontSize = 10 },
                        };
                        Grid.SetColumn(kbd, 2);
                        g.Children.Add(kbd);
                    }
                    rowBorder.Child = g;
                    var rowIdx = selectableRows.Count;
                    Action invokeAct = () => RunAndClose(capturedRun);
                    rowBorder.PointerEntered += (_, _) => { selectedIdx = rowIdx; RefreshSelectionHighlight(); };
                    rowBorder.Tapped += (_, _) => invokeAct();
                    selectableRows.Add((rowBorder, invokeAct));
                    resultsPanel.Children.Add(rowBorder);
                }
            }

            if (selectableRows.Count == 0)
            {
                resultsPanel.Children.Add(new TextBlock { Text = "No matching hosts or commands.", Foreground = PureNeutralTokens.Brush(p.Muted), FontSize = 12, HorizontalAlignment = HorizontalAlignment.Center, Margin = new Thickness(0, 20, 0, 20) });
            }
            RefreshSelectionHighlight();
        }

        clearBtn.Click += (_, _) => { queryBox.Text = ""; queryBox.Focus(FocusState.Programmatic); };
        queryBox.TextChanged += (_, _) => Populate();
        queryBox.KeyDown += (_, e) =>
        {
            if (e.Key == VirtualKey.Escape)
            {
                e.Handled = true;
                CloseFloatingOverlay();
            }
            else if (e.Key == VirtualKey.Down && selectableRows.Count > 0)
            {
                e.Handled = true;
                selectedIdx = (selectedIdx + 1) % selectableRows.Count;
                RefreshSelectionHighlight();
            }
            else if (e.Key == VirtualKey.Up && selectableRows.Count > 0)
            {
                e.Handled = true;
                selectedIdx = (selectedIdx - 1 + selectableRows.Count) % selectableRows.Count;
                RefreshSelectionHighlight();
            }
            else if (e.Key == VirtualKey.Enter && selectableRows.Count > 0)
            {
                e.Handled = true;
                selectableRows[Math.Clamp(selectedIdx, 0, selectableRows.Count - 1)].invoke();
            }
        };

        Populate();
        ShowFloatingOverlay(card, null, VerticalAlignment.Top, new Thickness(0, 72, 0, 0));
        queryBox.Focus(FocusState.Programmatic);
        return Task.CompletedTask;
    }

    // ─── 1b. Frameless Software Updates Modal (1:1 macOS TermBaseUpdateSheet) ─
    private void ShowSoftwareUpdatesModal()
    {
        var p = CurrentPalette;

        var card = new Border
        {
            Width = 500,
            Background = PureNeutralTokens.Brush(p.Panel),
            BorderBrush = PureNeutralTokens.Brush(p.Border),
            BorderThickness = new Thickness(1),
            CornerRadius = new CornerRadius(12),
        };

        var root = new StackPanel();

        // Header
        var header = new Grid { Padding = new Thickness(20, 18, 20, 14), ColumnSpacing = 12 };
        header.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        header.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        header.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

        var mark = BuildTermBaseAppMark(38);
        var titles = new StackPanel { VerticalAlignment = VerticalAlignment.Center, Spacing = 2 };
        titles.Children.Add(new TextBlock
        {
            Text = "Software Updates",
            Foreground = PureNeutralTokens.Brush(p.Text),
            FontSize = 16,
            FontWeight = Microsoft.UI.Text.FontWeights.Bold,
        });
        titles.Children.Add(new TextBlock
        {
            Text = $"Installed v{AppVersion} (build {AppBuildNumber}) · {TermBaseUpdaterService.CurrentArch}",
            Foreground = PureNeutralTokens.Brush(p.Muted),
            FontFamily = new FontFamily("Cascadia Mono, Consolas"),
            FontSize = 11.5,
        });

        var closeBtn = new Button
        {
            Content = new FontIcon { Glyph = "\uE711", FontSize = 11, Foreground = PureNeutralTokens.Brush(p.Muted) },
            Width = 28,
            Height = 28,
            Padding = new Thickness(0),
            CornerRadius = new CornerRadius(14),
            Background = PureNeutralTokens.Brush(p.Hover),
            BorderBrush = PureNeutralTokens.Brush(p.Border),
            BorderThickness = new Thickness(1),
            VerticalAlignment = VerticalAlignment.Center,
        };
        ToolTipService.SetToolTip(closeBtn, "Close (Esc)");
        closeBtn.Click += (_, _) => CloseFloatingOverlay();

        Grid.SetColumn(mark, 0);
        Grid.SetColumn(titles, 1);
        Grid.SetColumn(closeBtn, 2);
        header.Children.Add(mark);
        header.Children.Add(titles);
        header.Children.Add(closeBtn);
        root.Children.Add(header);

        root.Children.Add(new Border { Height = 1, Background = PureNeutralTokens.Brush(p.Border) });

        // Body
        var body = new StackPanel { Padding = new Thickness(20), Spacing = 14 };
        _otaModalStatusHost = new Border();
        body.Children.Add(_otaModalStatusHost);

        var autoCheck = new CheckBox
        {
            Content = new TextBlock { Text = "Check for updates automatically on launch", Foreground = PureNeutralTokens.Brush(p.Muted), FontSize = 12 },
            IsChecked = _autoCheckUpdates,
        };
        autoCheck.Checked += (_, _) => { _autoCheckUpdates = true; SavePersistedCloudCache(); };
        autoCheck.Unchecked += (_, _) => { _autoCheckUpdates = false; SavePersistedCloudCache(); };
        body.Children.Add(autoCheck);
        root.Children.Add(body);

        root.Children.Add(new Border { Height = 1, Background = PureNeutralTokens.Brush(p.Border) });

        // Footer Bar
        var footerBar = new Border
        {
            Background = PureNeutralTokens.Brush(p.Canvas),
            Padding = new Thickness(20, 12, 20, 12),
            CornerRadius = new CornerRadius(0, 0, 11, 11),
        };
        var footerGrid = new Grid();
        footerGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        footerGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

        var originRow = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 6, VerticalAlignment = VerticalAlignment.Center };
        originRow.Children.Add(new FontIcon { Glyph = "\uE72E", FontSize = 11, Foreground = PureNeutralTokens.Brush(p.BrandEmerald) });
        var displayOrigin = _serverOrigin.Replace("https://", "", StringComparison.OrdinalIgnoreCase).TrimEnd('/');
        originRow.Children.Add(new TextBlock
        {
            Text = displayOrigin,
            Foreground = PureNeutralTokens.Brush(p.Subtle),
            FontFamily = new FontFamily("Cascadia Mono, Consolas"),
            FontSize = 10.5,
            TextTrimming = TextTrimming.CharacterEllipsis,
        });

        _otaModalFooterHost = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, VerticalAlignment = VerticalAlignment.Center };

        Grid.SetColumn(originRow, 0);
        Grid.SetColumn(_otaModalFooterHost, 1);
        footerGrid.Children.Add(originRow);
        footerGrid.Children.Add(_otaModalFooterHost);
        footerBar.Child = footerGrid;
        root.Children.Add(footerBar);

        card.Child = root;

        _otaModalVisible = true;
        ShowFloatingOverlay(card, onDismiss: () =>
        {
            _otaModalVisible = false;
            _otaModalStatusHost = null;
            _otaModalFooterHost = null;
            _otaDownloadBar = null;
            _otaDownloadPctText = null;
            _otaDownloadBytesText = null;
        });

        RefreshSoftwareUpdatesModalView();
    }

    private void UpdateSoftwareUpdatesDownloadProgress()
    {
        if (!_otaModalVisible) return;
        if (_otaDownloadBar is not null)
        {
            _otaDownloadBar.Value = Math.Clamp(_otaDownloadProgress * 100.0, 0.0, 100.0);
        }
        if (_otaDownloadPctText is not null)
        {
            _otaDownloadPctText.Text = $"{(int)Math.Round(_otaDownloadProgress * 100.0)}%";
        }
        if (_otaDownloadBytesText is not null)
        {
            _otaDownloadBytesText.Text = _otaTotalBytes > 0
                ? $"{TermBaseUpdaterService.FormatBytes(_otaBytesReceived)} of {TermBaseUpdaterService.FormatBytes(_otaTotalBytes)}"
                : TermBaseUpdaterService.FormatBytes(_otaBytesReceived);
        }
    }

    private void RefreshSoftwareUpdatesModalView()
    {
        if (!_otaModalVisible || _otaModalStatusHost is null || _otaModalFooterHost is null) return;
        var p = CurrentPalette;
        _otaDownloadBar = null;
        _otaDownloadPctText = null;
        _otaDownloadBytesText = null;

        var statusCard = new Border
        {
            Background = PureNeutralTokens.Brush(p.Canvas),
            BorderBrush = PureNeutralTokens.Brush(p.Border),
            BorderThickness = new Thickness(1),
            CornerRadius = new CornerRadius(10),
            Padding = new Thickness(14),
        };

        switch (_otaPhase)
        {
            case OtaUpdatePhase.Idle:
            case OtaUpdatePhase.Checking:
            {
                var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 12 };
                row.Children.Add(new ProgressRing { IsActive = true, Width = 20, Height = 20, Foreground = PureNeutralTokens.Brush(p.BrandEmerald) });
                var txt = new StackPanel { Spacing = 2, VerticalAlignment = VerticalAlignment.Center };
                txt.Children.Add(new TextBlock { Text = "Checking for updates…", Foreground = PureNeutralTokens.Brush(p.Text), FontSize = 13, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold });
                txt.Children.Add(new TextBlock { Text = $"Verifying signed release manifest against {_serverOrigin}.", Foreground = PureNeutralTokens.Brush(p.Muted), FontSize = 11.5, TextWrapping = TextWrapping.Wrap });
                row.Children.Add(txt);
                statusCard.Child = row;
                break;
            }
            case OtaUpdatePhase.UpToDate:
            {
                var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 12 };
                row.Children.Add(new Border
                {
                    Width = 34,
                    Height = 34,
                    CornerRadius = new CornerRadius(17),
                    Background = PureNeutralTokens.Brush("#2922C55E"),
                    Child = new FontIcon { Glyph = "\uE73E", FontSize = 15, Foreground = PureNeutralTokens.Brush(p.BrandEmerald) },
                });
                var txt = new StackPanel { Spacing = 3, VerticalAlignment = VerticalAlignment.Center };
                txt.Children.Add(new TextBlock { Text = "TermBase is up to date", Foreground = PureNeutralTokens.Brush(p.Text), FontSize = 13.5, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold });
                txt.Children.Add(new TextBlock { Text = $"You are running the latest verified release (v{AppVersion}, build {AppBuildNumber}).", Foreground = PureNeutralTokens.Brush(p.Muted), FontSize = 11.5, TextWrapping = TextWrapping.Wrap });
                row.Children.Add(txt);
                statusCard.Child = row;
                break;
            }
            case OtaUpdatePhase.Disabled:
            {
                var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 12 };
                row.Children.Add(new FontIcon { Glyph = "\uE72E", FontSize = 18, Foreground = PureNeutralTokens.Brush(p.Muted) });
                var txt = new StackPanel { Spacing = 3 };
                txt.Children.Add(new TextBlock { Text = "Managed by Administrator", Foreground = PureNeutralTokens.Brush(p.Text), FontSize = 13, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold });
                txt.Children.Add(new TextBlock { Text = string.IsNullOrWhiteSpace(_otaErrorMessage) ? "Updates are managed by your administrator on this server." : _otaErrorMessage, Foreground = PureNeutralTokens.Brush(p.Muted), FontSize = 11.5, TextWrapping = TextWrapping.Wrap });
                row.Children.Add(txt);
                statusCard.Child = row;
                break;
            }
            case OtaUpdatePhase.Available when _otaCheckResult is not null:
            {
                statusCard.BorderBrush = PureNeutralTokens.Brush("#5922C55E");
                var box = new StackPanel { Spacing = 10 };
                var topRow = new Grid();
                topRow.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
                topRow.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

                var verRow = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, VerticalAlignment = VerticalAlignment.Center };
                verRow.Children.Add(new TextBlock { Text = $"TermBase v{_otaCheckResult.LatestVersion}", Foreground = PureNeutralTokens.Brush(p.Text), FontSize = 14, FontWeight = Microsoft.UI.Text.FontWeights.Bold });
                verRow.Children.Add(new Border
                {
                    Background = PureNeutralTokens.Brush(p.Hover),
                    CornerRadius = new CornerRadius(10),
                    Padding = new Thickness(7, 2, 7, 2),
                    VerticalAlignment = VerticalAlignment.Center,
                    Child = new TextBlock { Text = $"build {_otaCheckResult.BuildNumber}", Foreground = PureNeutralTokens.Brush(p.Muted), FontFamily = new FontFamily("Cascadia Mono, Consolas"), FontSize = 10.5, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold },
                });
                Grid.SetColumn(verRow, 0);
                topRow.Children.Add(verRow);

                if (_otaCheckResult.SignatureVerified)
                {
                    var sigBadge = new Border
                    {
                        Background = PureNeutralTokens.Brush("#2422C55E"),
                        CornerRadius = new CornerRadius(10),
                        Padding = new Thickness(8, 3, 8, 3),
                        VerticalAlignment = VerticalAlignment.Center,
                    };
                    var sigRow = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 5 };
                    sigRow.Children.Add(new FontIcon { Glyph = "\uEA18", FontSize = 10, Foreground = PureNeutralTokens.Brush(p.BrandEmerald) });
                    sigRow.Children.Add(new TextBlock { Text = "Signature Verified", Foreground = PureNeutralTokens.Brush(p.BrandEmerald), FontSize = 10, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold });
                    sigBadge.Child = sigRow;
                    Grid.SetColumn(sigBadge, 1);
                    topRow.Children.Add(sigBadge);
                }
                box.Children.Add(topRow);

                if (!string.IsNullOrWhiteSpace(_otaCheckResult.ReleaseNotes))
                {
                    var notesBox = new Border
                    {
                        Background = PureNeutralTokens.Brush(p.Panel),
                        BorderBrush = PureNeutralTokens.Brush(p.Border),
                        BorderThickness = new Thickness(1),
                        CornerRadius = new CornerRadius(7),
                        Padding = new Thickness(10),
                        Child = new ScrollViewer
                        {
                            MaxHeight = 120,
                            Content = new TextBlock
                            {
                                Text = _otaCheckResult.ReleaseNotes.Trim(),
                                Foreground = PureNeutralTokens.Brush(p.Text),
                                FontSize = 12,
                                TextWrapping = TextWrapping.Wrap,
                            },
                        },
                    };
                    box.Children.Add(notesBox);
                }

                if (_otaCheckResult.Artifact is not null)
                {
                    var artRow = new Grid();
                    artRow.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
                    artRow.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
                    var fn = new TextBlock
                    {
                        Text = _otaCheckResult.Artifact.Filename,
                        Foreground = PureNeutralTokens.Brush(p.Muted),
                        FontFamily = new FontFamily("Cascadia Mono, Consolas"),
                        FontSize = 10.5,
                        TextTrimming = TextTrimming.CharacterEllipsis,
                    };
                    var sz = new TextBlock
                    {
                        Text = TermBaseUpdaterService.FormatBytes(_otaCheckResult.Artifact.SizeBytes),
                        Foreground = PureNeutralTokens.Brush(p.Subtle),
                        FontFamily = new FontFamily("Cascadia Mono, Consolas"),
                        FontSize = 10.5,
                    };
                    Grid.SetColumn(fn, 0);
                    Grid.SetColumn(sz, 1);
                    artRow.Children.Add(fn);
                    artRow.Children.Add(sz);
                    box.Children.Add(artRow);
                }

                statusCard.Child = box;
                break;
            }
            case OtaUpdatePhase.Downloading:
            {
                var box = new StackPanel { Spacing = 10 };
                var topRow = new Grid();
                topRow.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
                topRow.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
                var titleTxt = new TextBlock { Text = "Downloading update…", Foreground = PureNeutralTokens.Brush(p.Text), FontSize = 13, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold };
                _otaDownloadPctText = new TextBlock
                {
                    Text = $"{(int)Math.Round(_otaDownloadProgress * 100.0)}%",
                    Foreground = PureNeutralTokens.Brush(p.BrandEmerald),
                    FontFamily = new FontFamily("Cascadia Mono, Consolas"),
                    FontSize = 11.5,
                    FontWeight = Microsoft.UI.Text.FontWeights.SemiBold,
                };
                Grid.SetColumn(titleTxt, 0);
                Grid.SetColumn(_otaDownloadPctText, 1);
                topRow.Children.Add(titleTxt);
                topRow.Children.Add(_otaDownloadPctText);
                box.Children.Add(topRow);

                _otaDownloadBar = new ProgressBar
                {
                    Minimum = 0,
                    Maximum = 100,
                    Value = Math.Clamp(_otaDownloadProgress * 100.0, 0.0, 100.0),
                    Foreground = PureNeutralTokens.Brush(p.BrandEmerald),
                    Height = 6,
                };
                box.Children.Add(_otaDownloadBar);

                _otaDownloadBytesText = new TextBlock
                {
                    Text = _otaTotalBytes > 0
                        ? $"{TermBaseUpdaterService.FormatBytes(_otaBytesReceived)} of {TermBaseUpdaterService.FormatBytes(_otaTotalBytes)}"
                        : TermBaseUpdaterService.FormatBytes(_otaBytesReceived),
                    Foreground = PureNeutralTokens.Brush(p.Muted),
                    FontFamily = new FontFamily("Cascadia Mono, Consolas"),
                    FontSize = 11,
                };
                box.Children.Add(_otaDownloadBytesText);
                statusCard.Child = box;
                break;
            }
            case OtaUpdatePhase.Verifying:
            {
                var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 12 };
                row.Children.Add(new ProgressRing { IsActive = true, Width = 20, Height = 20, Foreground = PureNeutralTokens.Brush(p.BrandEmerald) });
                var txt = new StackPanel { Spacing = 2, VerticalAlignment = VerticalAlignment.Center };
                txt.Children.Add(new TextBlock { Text = "Verifying integrity & signature", Foreground = PureNeutralTokens.Brush(p.Text), FontSize = 13, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold });
                txt.Children.Add(new TextBlock { Text = string.IsNullOrWhiteSpace(_otaVerifyStage) ? "Verifying SHA-256 checksum…" : _otaVerifyStage, Foreground = PureNeutralTokens.Brush(p.Muted), FontSize = 11.5 });
                row.Children.Add(txt);
                statusCard.Child = row;
                break;
            }
            case OtaUpdatePhase.ReadyToInstall when _otaCheckResult is not null:
            {
                statusCard.BorderBrush = PureNeutralTokens.Brush("#7322C55E");
                var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 12 };
                row.Children.Add(new Border
                {
                    Width = 34,
                    Height = 34,
                    CornerRadius = new CornerRadius(17),
                    Background = PureNeutralTokens.Brush("#2E22C55E"),
                    Child = new FontIcon { Glyph = "\uE895", FontSize = 15, Foreground = PureNeutralTokens.Brush(p.BrandEmerald) },
                });
                var txt = new StackPanel { Spacing = 3, VerticalAlignment = VerticalAlignment.Center, MaxWidth = 390 };
                txt.Children.Add(new TextBlock { Text = $"Ready to install v{_otaCheckResult.LatestVersion} (build {_otaCheckResult.BuildNumber})", Foreground = PureNeutralTokens.Brush(p.Text), FontSize = 13.5, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold });
                txt.Children.Add(new TextBlock { Text = "Ed25519 manifest signature and SHA-256 checksum verified. TermBase will update silently in place and relaunch.", Foreground = PureNeutralTokens.Brush(p.Muted), FontSize = 11.5, TextWrapping = TextWrapping.Wrap });
                row.Children.Add(txt);
                statusCard.Child = row;
                break;
            }
            case OtaUpdatePhase.Failed:
            {
                statusCard.BorderBrush = PureNeutralTokens.Brush("#73E5484D");
                var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 10 };
                row.Children.Add(new FontIcon { Glyph = "\uE7BA", FontSize = 16, Foreground = PureNeutralTokens.Brush("#E5484D"), VerticalAlignment = VerticalAlignment.Top, Margin = new Thickness(0, 2, 0, 0) });
                var txt = new StackPanel { Spacing = 3, MaxWidth = 400 };
                txt.Children.Add(new TextBlock { Text = "Update Failed", Foreground = PureNeutralTokens.Brush(p.Text), FontSize = 13, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold });
                txt.Children.Add(new TextBlock { Text = string.IsNullOrWhiteSpace(_otaErrorMessage) ? "Unable to verify or install update." : _otaErrorMessage, Foreground = PureNeutralTokens.Brush(p.Muted), FontSize = 11.5, TextWrapping = TextWrapping.Wrap });
                row.Children.Add(txt);
                statusCard.Child = row;
                break;
            }
        }

        _otaModalStatusHost.Child = statusCard;

        // Footer buttons
        _otaModalFooterHost.Children.Clear();
        Button MakeOutlineBtn(string label, Action onClick)
        {
            var b = new Button
            {
                Content = label,
                Background = PureNeutralTokens.Brush(p.Panel),
                Foreground = PureNeutralTokens.Brush(p.Text),
                BorderBrush = PureNeutralTokens.Brush(p.Border),
                BorderThickness = new Thickness(1),
                CornerRadius = new CornerRadius(7),
                Padding = new Thickness(12, 6, 12, 6),
                FontSize = 12,
            };
            b.Click += (_, _) => onClick();
            return b;
        }
        Button MakeEmeraldBtn(string label, Action onClick)
        {
            var b = new Button
            {
                Content = label,
                Background = PureNeutralTokens.Brush(p.BrandEmerald),
                Foreground = PureNeutralTokens.Brush(p.PrimaryButtonFg),
                CornerRadius = new CornerRadius(7),
                Padding = new Thickness(14, 6, 14, 6),
                FontSize = 12,
                FontWeight = Microsoft.UI.Text.FontWeights.SemiBold,
            };
            b.Click += (_, _) => onClick();
            return b;
        }

        switch (_otaPhase)
        {
            case OtaUpdatePhase.Checking:
            case OtaUpdatePhase.Downloading:
            case OtaUpdatePhase.Verifying:
                _otaModalFooterHost.Children.Add(MakeOutlineBtn("Hide", CloseFloatingOverlay));
                break;

            case OtaUpdatePhase.Available when _otaCheckResult is not null:
                if (_otaCheckResult.Artifact is not null && Uri.TryCreate(_otaCheckResult.Artifact.DownloadUrl, UriKind.Absolute, out var browserUri))
                {
                    _otaModalFooterHost.Children.Add(MakeOutlineBtn("Download in Browser", () => _ = Launcher.LaunchUriAsync(browserUri)));
                }
                _otaModalFooterHost.Children.Add(MakeEmeraldBtn("Download & Verify", () => _ = DownloadAndStageUpdateAsync()));
                break;

            case OtaUpdatePhase.ReadyToInstall:
                _otaModalFooterHost.Children.Add(MakeOutlineBtn("Later", CloseFloatingOverlay));
                _otaModalFooterHost.Children.Add(MakeEmeraldBtn("Install & Relaunch", InstallStagedUpdateAndQuit));
                break;

            default:
                _otaModalFooterHost.Children.Add(MakeEmeraldBtn("Check Now", () => _ = CheckForUpdatesAsync(interactive: true)));
                break;
        }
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
                if (r.TryGetProperty("ok", out var okEl) && okEl.ValueKind == JsonValueKind.False)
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
            CloseFloatingOverlay();
        };

        panel.Children.Add(providerCombo);
        panel.Children.Add(apiKeyBox);
        panel.Children.Add(ollamaBox);
        panel.Children.Add(promptBox);
        panel.Children.Add(genBtn);
        panel.Children.Add(statusLbl);
        panel.Children.Add(resultCard);

        await ShowOverlayModalAsync(
            title: "Inline AI Shell Composer",
            subtitle: "Generate safe shell commands from natural language",
            content: panel,
            closeText: "Done",
            width: 580,
            headerIconGlyph: "\uE945",
            headerIconFgHex: "#A78BFA");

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

        if (await ShowOverlayModalAsync(
            title: "Production Safe Mode Intercepted Command",
            subtitle: $"{PureNeutralTokens.EnvBadgeLabel(envTier)} · Matched Rule: {challenge.RuleName}",
            content: panel,
            primaryText: challenge.RequiresBiometric ? "Verify with Windows Hello & Run" : "Confirm & Run",
            closeText: "Cancel",
            width: 500,
            primaryDestructive: true,
            headerBannerBgHex: "#7A0909",
            headerIconGlyph: "\uEA18",
            headerIconFgHex: "#FFFFFF") != ContentDialogResult.Primary)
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
        var curParent = isEdit ? GetStr(existing!.Value, "parent_group_id", GetStr(existing!.Value, "parent_id")) : (_activeGroupId ?? "");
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

        if (await ShowOverlayModalAsync(
            title: isEdit ? "Edit Folder / Group" : "New Folder / Group",
            content: panel,
            primaryText: isEdit ? "Save Changes" : "Create Folder",
            closeText: "Cancel",
            width: 480,
            headerIconGlyph: "\uE8B7") != ContentDialogResult.Primary) return;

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
            ["parent_group_id"] = string.IsNullOrEmpty(pTag) ? null : pTag,
            ["name"] = gName,
            ["environment"] = eTag,
            ["default_username"] = string.IsNullOrWhiteSpace(userBox.Text) ? null : userBox.Text.Trim(),
            ["jump_chain"] = new JsonArray(),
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
    // ─── 5. Native macOS-Parity Host Connection Editor (760×580 2-Column Sidebar + Settings Cards) ───
    private Task ShowHostEditorDialogAsync(JsonElement? existing)
    {
        var p = CurrentPalette;
        var isEdit = existing is not null;
        var editingId = isEdit ? GetStr(existing!.Value, "id") : null;

        // Helpers matching macOS HostEditorSheet QryBase-style rounded settings cards
        Border MakeSettingsCard(params UIElement[] rows)
        {
            var inner = new StackPanel { Spacing = 0 };
            for (var i = 0; i < rows.Length; i++)
            {
                if (i > 0)
                {
                    inner.Children.Add(new Border
                    {
                        Height = 1,
                        Background = PureNeutralTokens.Brush(p.Border),
                        Margin = new Thickness(14, 0, 14, 0),
                    });
                }
                inner.Children.Add(rows[i]);
            }
            return new Border
            {
                Background = PureNeutralTokens.Brush(p.Panel),
                BorderBrush = PureNeutralTokens.Brush(p.Border),
                BorderThickness = new Thickness(1),
                CornerRadius = new CornerRadius(10),
                Child = inner,
            };
        }

        Grid MakeSettingsRow(string labelText, FrameworkElement control)
        {
            var row = new Grid { Padding = new Thickness(14, 7, 14, 7), ColumnSpacing = 12, MinHeight = 40 };
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(148) });
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            var lbl = new TextBlock
            {
                Text = labelText,
                Foreground = PureNeutralTokens.Brush(p.Text),
                FontSize = 12.5,
                VerticalAlignment = VerticalAlignment.Center,
            };
            control.HorizontalAlignment = HorizontalAlignment.Stretch;
            control.VerticalAlignment = VerticalAlignment.Center;
            Grid.SetColumn(lbl, 0);
            Grid.SetColumn(control, 1);
            row.Children.Add(lbl);
            row.Children.Add(control);
            return row;
        }

        TextBlock MakeCardGroupHeader(string text) => new()
        {
            Text = text,
            Foreground = PureNeutralTokens.Brush(p.Muted),
            FontSize = 11,
            FontWeight = Microsoft.UI.Text.FontWeights.SemiBold,
            Margin = new Thickness(4, 12, 0, 5),
        };

        TextBlock MakeFootnote(string text) => new()
        {
            Text = text,
            Foreground = PureNeutralTokens.Brush(p.Muted),
            FontSize = 11,
            TextWrapping = TextWrapping.WrapWholeWords,
            Margin = new Thickness(4, 6, 4, 2),
        };

        // Form controls
        var labelBox = new TextBox { PlaceholderText = "e.g. prod-api-01", Text = isEdit ? GetStr(existing!.Value, "label") : "" };
        var protoCombo = new ComboBox { HorizontalAlignment = HorizontalAlignment.Stretch };
        string[] protos = ["ssh", "rdp", "local_pty", "mosh", "telnet", "serial", "aws_ssm", "kubectl_exec"];
        string[] protoLabels = ["SSHv2", "RDP (Remote Desktop)", "Local PTY Shell", "Mosh", "Telnet", "Serial Port", "AWS SSM", "kubectl exec"];
        var curProto = isEdit ? GetStr(existing!.Value, "protocol", "ssh").ToLowerInvariant() : "ssh";
        for (var i = 0; i < protos.Length; i++) protoCombo.Items.Add(new ComboBoxItem { Content = protoLabels[i], Tag = protos[i] });
        protoCombo.SelectedIndex = Math.Max(0, Array.IndexOf(protos, curProto));

        var envCombo = new ComboBox { HorizontalAlignment = HorizontalAlignment.Stretch };
        string[] envs = ["default", "local", "staging", "production"];
        var curEnv = isEdit ? GetStr(existing!.Value, "environment", "default").ToLowerInvariant() : "default";
        foreach (var ev in envs) envCombo.Items.Add(new ComboBoxItem { Content = PureNeutralTokens.EnvBadgeLabel(ev), Tag = ev });
        envCombo.SelectedIndex = Math.Max(0, Array.IndexOf(envs, curEnv));

        var groupCombo = new ComboBox { HorizontalAlignment = HorizontalAlignment.Stretch };
        groupCombo.Items.Add(new ComboBoxItem { Content = "None (All Hosts)", Tag = "" });
        var curGroup = isEdit ? GetStr(existing!.Value, "group_id") : (_activeGroupId ?? "");
        var selGrp = 0;
        for (var i = 0; i < _groups.Count; i++)
        {
            var gid = GetStr(_groups[i], "id");
            groupCombo.Items.Add(new ComboBoxItem { Content = GetStr(_groups[i], "name", "Group"), Tag = gid });
            if (gid == curGroup) selGrp = i + 1;
        }
        groupCombo.SelectedIndex = selGrp;

        var vaultCombo = new ComboBox { HorizontalAlignment = HorizontalAlignment.Stretch };
        vaultCombo.Items.Add(new ComboBoxItem { Content = "Personal Vault", Tag = "personal" });
        var curVault = isEdit ? GetStr(existing!.Value, "vault_id", "personal") : EffectiveWriteVaultScope;
        var selVault = 0;
        var vIdx = 1;
        foreach (var srv in _linkedServers.Where(s => s.IncludePersonalVault && s.SignedIn))
        {
            var tag = srv.ScopedVaultId("personal");
            vaultCombo.Items.Add(new ComboBoxItem { Content = $"Personal Vault ({srv.Label})", Tag = tag });
            if (tag == curVault) selVault = vIdx;
            vIdx++;
        }
        foreach (var o in _orgs)
        {
            var tag = o.VaultScope;
            var orgVaultLbl = string.IsNullOrWhiteSpace(o.ServerLabel) ? o.Name : $"{o.Name} ({o.ServerLabel})";
            vaultCombo.Items.Add(new ComboBoxItem { Content = orgVaultLbl, Tag = tag });
            if (tag == curVault) selVault = vIdx;
            vIdx++;
        }
        foreach (var t in _teams)
        {
            var tag = t.VaultScope;
            var teamVaultLbl = string.IsNullOrWhiteSpace(t.ServerLabel) ? $"Team: {t.Name}" : $"Team: {t.Name} ({t.ServerLabel})";
            vaultCombo.Items.Add(new ComboBoxItem { Content = teamVaultLbl, Tag = tag });
            if (tag == curVault) selVault = vIdx;
            vIdx++;
        }
        vaultCombo.SelectedIndex = selVault;

        var addrBox = new TextBox { PlaceholderText = "10.0.1.24 or server.example.com", FontFamily = new FontFamily("Cascadia Mono, Consolas"), Text = isEdit ? GetStr(existing!.Value, "address") : "" };
        var portBox = new TextBox { PlaceholderText = "22", FontFamily = new FontFamily("Cascadia Mono, Consolas"), Text = isEdit ? GetInt(existing!.Value, "port", 22).ToString() : "22" };

        var userBox = new TextBox { PlaceholderText = "ubuntu / root / Administrator", FontFamily = new FontFamily("Cascadia Mono, Consolas"), Text = isEdit ? GetStr(existing!.Value, "username", Environment.UserName) : Environment.UserName };
        var kcCombo = new ComboBox { HorizontalAlignment = HorizontalAlignment.Stretch };
        var curKcId = isEdit ? GetStr(existing!.Value, "keychain_item_id") : "";
        void RebuildHostKeychainCombo(string targetVaultScope, string? preserveKcId)
        {
            var normTarget = string.IsNullOrWhiteSpace(targetVaultScope) ? "personal" : targetVaultScope;
            kcCombo.Items.Clear();
            kcCombo.Items.Add(new ComboBoxItem { Content = "None (use direct password / key)", Tag = "" });
            var nextSel = 0;
            var addedIds = new HashSet<string>(StringComparer.Ordinal);
            if (!string.IsNullOrEmpty(preserveKcId))
            {
                var bound = _keychainItems.FirstOrDefault(k => GetStr(k, "id") == preserveKcId);
                if (bound.ValueKind == JsonValueKind.Object)
                {
                    var bVault = GetStr(bound, "vault_id", "personal");
                    var bNorm = string.IsNullOrWhiteSpace(bVault) ? "personal" : bVault;
                    if (bNorm != normTarget)
                    {
                        var klbl = GetStr(bound, "label", "Key");
                        var kkind = GetStr(bound, "kind", "password").ToUpperInvariant();
                        var kDisp = klbl.Contains($"({kkind})", StringComparison.OrdinalIgnoreCase) ? klbl : $"{klbl} ({kkind})";
                        kcCombo.Items.Add(new ComboBoxItem { Content = $"{kDisp} · {DisplayNameForVaultScope(bNorm)}", Tag = preserveKcId });
                        addedIds.Add(preserveKcId);
                        nextSel = 1;
                    }
                }
            }
            foreach (var kcItem in _keychainItems)
            {
                var kid = GetStr(kcItem, "id");
                if (string.IsNullOrEmpty(kid) || addedIds.Contains(kid)) continue;
                var kv = GetStr(kcItem, "vault_id", "personal");
                var kNorm = string.IsNullOrWhiteSpace(kv) ? "personal" : kv;
                if (normTarget != "all" && kNorm != normTarget) continue;
                var klbl = GetStr(kcItem, "label", "Key");
                var kkind = GetStr(kcItem, "kind", "password").ToUpperInvariant();
                var kDisp = klbl.Contains($"({kkind})", StringComparison.OrdinalIgnoreCase) ? klbl : $"{klbl} ({kkind})";
                kcCombo.Items.Add(new ComboBoxItem { Content = kDisp, Tag = kid });
                if (kid == preserveKcId) nextSel = kcCombo.Items.Count - 1;
            }
            kcCombo.SelectedIndex = nextSel;
        }
        RebuildHostKeychainCombo(curVault, curKcId);
        vaultCombo.SelectionChanged += (_, _) =>
        {
            var nextVault = (vaultCombo.SelectedItem as ComboBoxItem)?.Tag as string ?? "personal";
            var activeKc = (kcCombo.SelectedItem as ComboBoxItem)?.Tag as string ?? curKcId;
            RebuildHostKeychainCombo(nextVault, activeKc);
        };

        var hasLinkedKc = !string.IsNullOrEmpty(curKcId)
            && _keychainItems.Any(k => GetStr(k, "id") == curKcId);
        var curPw = (!hasLinkedKc && editingId is not null) ? ResolveHostPassword(editingId) ?? "" : "";
        var curPem = (!hasLinkedKc && editingId is not null) ? ResolveHostKeyPem(editingId) ?? "" : "";
        var passBox = new PasswordBox
        {
            PlaceholderText = hasLinkedKc ? "Using selected Keychain identity (leave blank to keep)" : "Encrypted in TermBase AES-256-GCM Vault",
            Password = curPw,
        };
        var quickUserBox = new TextBox { PlaceholderText = "ubuntu / root / Administrator", FontFamily = new FontFamily("Cascadia Mono, Consolas"), Text = userBox.Text };
        var quickPassBox = new PasswordBox { PlaceholderText = passBox.PlaceholderText, Password = passBox.Password };
        var syncingCredFields = false;
        quickUserBox.TextChanged += (_, _) => { if (!syncingCredFields) { syncingCredFields = true; userBox.Text = quickUserBox.Text; syncingCredFields = false; } };
        userBox.TextChanged += (_, _) => { if (!syncingCredFields) { syncingCredFields = true; quickUserBox.Text = userBox.Text; syncingCredFields = false; } };
        quickPassBox.PasswordChanged += (_, _) => { if (!syncingCredFields) { syncingCredFields = true; passBox.Password = quickPassBox.Password; syncingCredFields = false; } };
        passBox.PasswordChanged += (_, _) => { if (!syncingCredFields) { syncingCredFields = true; quickPassBox.Password = passBox.Password; syncingCredFields = false; } };

        var pemBox = new TextBox
        {
            PlaceholderText = hasLinkedKc ? "Using selected Keychain identity (leave blank to keep)" : "Paste OpenSSH / PEM private key or click Browse…",
            AcceptsReturn = true,
            Height = 110,
            FontFamily = new FontFamily("Cascadia Mono, Consolas"),
            FontSize = 11,
            Text = curPem,
        };
        var browseKeyBtn = new Button
        {
            Content = "Browse Private Key File…",
            Background = PureNeutralTokens.Brush(p.Zebra),
            BorderBrush = PureNeutralTokens.Brush(p.Border),
            BorderThickness = new Thickness(1),
            CornerRadius = new CornerRadius(6),
            Padding = new Thickness(10, 5, 10, 5),
            FontSize = 12,
        };
        browseKeyBtn.Click += async (_, _) =>
        {
            var picked = await PickSingleFileAsync("*");
            if (!string.IsNullOrEmpty(picked) && File.Exists(picked))
                pemBox.Text = File.ReadAllText(picked);
        };

        // RDP & Display
        var initDomain = isEdit ? GetStr(existing!.Value, "domain") : "";
        var initTls = !isEdit || !existing!.Value.TryGetProperty("rdp_enable_tls", out var tl) || tl.ValueKind != JsonValueKind.False;
        var initNla = !isEdit || !existing!.Value.TryGetProperty("rdp_enable_nla", out var nl) || nl.ValueKind != JsonValueKind.False;
        if (isEdit && existing!.Value.TryGetProperty("rdp", out var rdpEl) && rdpEl.ValueKind == JsonValueKind.Object)
        {
            if (string.IsNullOrEmpty(initDomain)) initDomain = GetStr(rdpEl, "domain");
            if (rdpEl.TryGetProperty("enable_tls", out var rt)) initTls = rt.ValueKind != JsonValueKind.False;
            if (rdpEl.TryGetProperty("enable_nla", out var rn)) initNla = rn.ValueKind != JsonValueKind.False;
        }
        var domainBox = new TextBox { PlaceholderText = "Optional (e.g. CORP)", Text = initDomain };
        var rdpTlsToggle = new ToggleSwitch { IsOn = initTls, OnContent = "On", OffContent = "Off" };
        var rdpNlaToggle = new ToggleSwitch { IsOn = initNla, OnContent = "On", OffContent = "Off" };

        // Jump & Proxy
        var jumpBox = new TextBox { PlaceholderText = "Direct or via bastion.example.com", FontFamily = new FontFamily("Cascadia Mono, Consolas"), Text = isEdit ? GetStr(existing!.Value, "jump_route") : "" };
        var agentFwdToggle = new ToggleSwitch
        {
            IsOn = isEdit && existing!.Value.TryGetProperty("agent_forwarding", out var afEl) && afEl.ValueKind == JsonValueKind.True,
            OnContent = "On",
            OffContent = "Off",
        };
        var keepaliveBox = new TextBox
        {
            PlaceholderText = "30",
            FontFamily = new FontFamily("Cascadia Mono, Consolas"),
            Text = isEdit ? GetInt(existing!.Value, "keepalive_seconds", 30).ToString() : "30",
        };

        // Safe Mode & Hooks
        var safeCombo = new ComboBox { HorizontalAlignment = HorizontalAlignment.Stretch };
        string[] safeLevels = ["off", "alert", "guarded"];
        string[] safeLabels = ["Off", "Alert (Warn before destructive)", "Guarded (Require confirmation)"];
        var curSafe = isEdit ? GetStr(existing!.Value, "safe_mode", "guarded").ToLowerInvariant() : "guarded";
        for (var i = 0; i < safeLevels.Length; i++) safeCombo.Items.Add(new ComboBoxItem { Content = safeLabels[i], Tag = safeLevels[i] });
        safeCombo.SelectedIndex = Math.Max(0, Array.IndexOf(safeLevels, curSafe));

        var preHookBox = new TextBox { PlaceholderText = "e.g. wg-quick up corp (optional)", AcceptsReturn = true, Height = 68, FontFamily = new FontFamily("Cascadia Mono, Consolas"), FontSize = 11.5, Text = isEdit ? ExtractHookCommand(existing!.Value, "pre_connect_hook") : "" };
        var postHookBox = new TextBox { PlaceholderText = "Guaranteed cleanup hook on disconnect / quit", AcceptsReturn = true, Height = 68, FontFamily = new FontFamily("Cascadia Mono, Consolas"), FontSize = 11.5, Text = isEdit ? ExtractHookCommand(existing!.Value, "post_disconnect_hook") : "" };
        var tagsBox = new TextBox { PlaceholderText = "prod, api, ap-southeast-1", Text = isEdit ? JoinTags(existing!.Value) : "" };
        var notesBox = new TextBox { PlaceholderText = "Optional operational notes", Text = isEdit ? GetStr(existing!.Value, "notes") : "" };

        // Right-pane header (updates live with label & protocol just like macOS HostEditorSheet)
        var headerTitleLbl = new TextBlock
        {
            Text = string.IsNullOrWhiteSpace(labelBox.Text) ? (isEdit ? "Edit Host Connection" : "New Host Connection") : labelBox.Text,
            Foreground = PureNeutralTokens.Brush(p.Text),
            FontSize = 15.5,
            FontWeight = Microsoft.UI.Text.FontWeights.Bold,
        };
        var headerSubLbl = new TextBlock
        {
            Text = protoLabels[Math.Max(0, protoCombo.SelectedIndex)],
            Foreground = PureNeutralTokens.Brush(p.Muted),
            FontSize = 12,
        };
        labelBox.TextChanged += (_, _) =>
        {
            headerTitleLbl.Text = string.IsNullOrWhiteSpace(labelBox.Text) ? (isEdit ? "Edit Host Connection" : "New Host Connection") : labelBox.Text.Trim();
        };
        protoCombo.SelectionChanged += (_, _) =>
        {
            var idx = Math.Max(0, protoCombo.SelectedIndex);
            headerSubLbl.Text = protoLabels[idx];
            var t = (protoCombo.SelectedItem as ComboBoxItem)?.Tag as string ?? "ssh";
            if (!isEdit)
                portBox.Text = t switch { "rdp" => "3389", "telnet" => "23", "local_pty" or "serial" => "0", _ => "22" };
        };

        // 6 Section Panels matching macOS HostEditorSheet 1:1
        var generalPane = new StackPanel { Spacing = 0 };
        generalPane.Children.Add(MakeSettingsCard(
            MakeSettingsRow("Name", labelBox),
            MakeSettingsRow("Protocol", protoCombo),
            MakeSettingsRow("Environment", envCombo),
            MakeSettingsRow("Group", groupCombo),
            MakeSettingsRow("Vault Scope", vaultCombo)));
        generalPane.Children.Add(MakeCardGroupHeader("CONNECTION"));
        generalPane.Children.Add(MakeSettingsCard(
            MakeSettingsRow("Host / IP", addrBox),
            MakeSettingsRow("Port", portBox)));
        generalPane.Children.Add(MakeCardGroupHeader("QUICK CREDENTIALS"));
        generalPane.Children.Add(MakeSettingsCard(
            MakeSettingsRow("Username", quickUserBox),
            MakeSettingsRow("Password", quickPassBox)));
        generalPane.Children.Add(MakeFootnote("Passwords and private keys are encrypted locally with AES-256-GCM inside TermBase's own self-contained vault (0600)."));

        var authPane = new StackPanel { Spacing = 0 };
        var pemBlock = new StackPanel { Spacing = 6, Padding = new Thickness(14, 10, 14, 12) };
        var pemHdrRow = new Grid();
        pemHdrRow.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        pemHdrRow.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        pemHdrRow.Children.Add(new TextBlock { Text = "SSH Private Key (PEM / OpenSSH)", Foreground = PureNeutralTokens.Brush(p.Text), FontSize = 12.5, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold, VerticalAlignment = VerticalAlignment.Center });
        Grid.SetColumn(browseKeyBtn, 1);
        pemHdrRow.Children.Add(browseKeyBtn);
        pemBlock.Children.Add(pemHdrRow);
        pemBlock.Children.Add(pemBox);
        authPane.Children.Add(MakeSettingsCard(
            MakeSettingsRow("Username", userBox),
            MakeSettingsRow("Keychain Identity", kcCombo),
            MakeSettingsRow("Password", passBox),
            pemBlock));
        authPane.Children.Add(MakeFootnote("When a Keychain identity is selected, leave Password & Private Key blank to reuse that shared Keychain entry without duplicating it."));

        var rdpPane = new StackPanel { Spacing = 0 };
        rdpPane.Children.Add(MakeSettingsCard(
            MakeSettingsRow("Windows Domain", domainBox),
            MakeSettingsRow("TLS Transport Security", rdpTlsToggle),
            MakeSettingsRow("CredSSP / NLA Auth", rdpNlaToggle)));
        rdpPane.Children.Add(MakeFootnote("Powered by pure-Rust IronRDP (tb-rdp) with strict TOFU TLS certificate fingerprint verification."));

        var jumpPane = new StackPanel { Spacing = 0 };
        jumpPane.Children.Add(MakeSettingsCard(
            MakeSettingsRow("Jump / Bastion Route", jumpBox),
            MakeSettingsRow("SSH Agent Forwarding", agentFwdToggle),
            MakeSettingsRow("Keepalive (sec)", keepaliveBox)));
        jumpPane.Children.Add(MakeFootnote("Keepalive probes prevent NAT and firewall idle disconnects on long-running SSH sessions."));

        var safePane = new StackPanel { Spacing = 0 };
        var envBannerDot = new Border { Width = 8, Height = 8, CornerRadius = new CornerRadius(4), VerticalAlignment = VerticalAlignment.Center };
        var envBannerTxt = new TextBlock { FontSize = 12, FontFamily = new FontFamily("Cascadia Mono, Consolas"), FontWeight = Microsoft.UI.Text.FontWeights.SemiBold, VerticalAlignment = VerticalAlignment.Center };
        var envBannerRow = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 7, VerticalAlignment = VerticalAlignment.Center };
        envBannerRow.Children.Add(envBannerDot);
        envBannerRow.Children.Add(envBannerTxt);
        safePane.Children.Add(MakeSettingsCard(
            MakeSettingsRow("Safe Mode Policy", safeCombo),
            MakeSettingsRow("Environment Banner", envBannerRow)));
        safePane.Children.Add(MakeFootnote("Guarded mode intercepts destructive commands (rm -rf, mkfs, DROP DATABASE, shutdown, kubectl delete) and requires explicit confirmation before reaching the remote host."));

        var hooksPane = new StackPanel { Spacing = 0 };
        var preBlock = new StackPanel { Spacing = 5, Padding = new Thickness(14, 10, 14, 10) };
        preBlock.Children.Add(new TextBlock { Text = "Pre-Connect Hook Script", Foreground = PureNeutralTokens.Brush(p.Text), FontSize = 12.5, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold });
        preBlock.Children.Add(preHookBox);
        var postBlock = new StackPanel { Spacing = 5, Padding = new Thickness(14, 10, 14, 10) };
        postBlock.Children.Add(new TextBlock { Text = "Post-Disconnect Teardown Script", Foreground = PureNeutralTokens.Brush(p.Text), FontSize = 12.5, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold });
        postBlock.Children.Add(postHookBox);
        hooksPane.Children.Add(MakeSettingsCard(preBlock, postBlock));
        hooksPane.Children.Add(MakeCardGroupHeader("METADATA"));
        hooksPane.Children.Add(MakeSettingsCard(
            MakeSettingsRow("Tags", tagsBox),
            MakeSettingsRow("Notes", notesBox)));

        var sectionHost = new ScrollViewer
        {
            VerticalScrollBarVisibility = ScrollBarVisibility.Auto,
            HorizontalScrollMode = ScrollMode.Disabled,
            HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled,
            Padding = new Thickness(0, 0, 6, 4),
            Content = generalPane,
        };

        // Left recessed sidebar rail (192px — 1:1 macOS HostEditorSheet)
        var sections = new (string key, string glyph, string title, UIElement pane)[]
        {
            ("general", "\uE713", "General", generalPane),
            ("auth", "\uE8D7", "Auth & Keys", authPane),
            ("rdp", "\uE7F4", "RDP & Display", rdpPane),
            ("jump", "\uE968", "Jump & Proxy", jumpPane),
            ("safe", "\uE72E", "Safe Mode", safePane),
            ("hooks", "\uE756", "Startup & Hooks", hooksPane),
        };
        var activeSectionKey = "general";
        var navButtons = new List<(string key, Border border, FontIcon icon, TextBlock text)>();
        var sidebarStack = new StackPanel { Spacing = 3 };

        var saveConnectBtn = new Button
        {
            Content = "Save & Connect",
            FontWeight = Microsoft.UI.Text.FontWeights.SemiBold,
            Padding = new Thickness(14, 6, 14, 6),
            CornerRadius = new CornerRadius(7),
            BorderThickness = new Thickness(0),
            FontSize = 12.5,
        };

        void RefreshEnvAccent()
        {
            var ev = (envCombo.SelectedItem as ComboBoxItem)?.Tag as string ?? "default";
            var accentHex = PureNeutralTokens.EnvAccentHex(ev, p);
            envBannerDot.Background = PureNeutralTokens.Brush(accentHex);
            envBannerTxt.Text = PureNeutralTokens.EnvBadgeLabel(ev);
            envBannerTxt.Foreground = PureNeutralTokens.Brush(accentHex);
            saveConnectBtn.Background = PureNeutralTokens.Brush(ev == "production" ? "#E5484D" : accentHex);
            saveConnectBtn.Foreground = PureNeutralTokens.Brush(ev == "production" ? "#FFFFFF" : p.PrimaryButtonFg);
            foreach (var (key, bdr, ic, txt) in navButtons)
            {
                var sel = key == activeSectionKey;
                bdr.Background = sel ? PureNeutralTokens.Brush(_isDarkTheme ? "#262626" : "#EAEAEA") : new SolidColorBrush(Microsoft.UI.Colors.Transparent);
                ic.Foreground = PureNeutralTokens.Brush(sel ? accentHex : p.Muted);
                txt.Foreground = PureNeutralTokens.Brush(sel ? accentHex : p.Text);
                txt.FontWeight = sel ? Microsoft.UI.Text.FontWeights.SemiBold : Microsoft.UI.Text.FontWeights.Normal;
            }
        }
        envCombo.SelectionChanged += (_, _) => RefreshEnvAccent();

        foreach (var sec in sections)
        {
            var capturedSec = sec;
            var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 9, VerticalAlignment = VerticalAlignment.Center };
            var ic = new FontIcon { Glyph = sec.glyph, FontSize = 12.5, VerticalAlignment = VerticalAlignment.Center };
            var txt = new TextBlock { Text = sec.title, FontSize = 13, VerticalAlignment = VerticalAlignment.Center };
            row.Children.Add(ic);
            row.Children.Add(txt);
            var navBorder = new Border
            {
                CornerRadius = new CornerRadius(7),
                Padding = new Thickness(10, 8, 10, 8),
                Child = row,
            };
            navBorder.Tapped += (_, _) =>
            {
                activeSectionKey = capturedSec.key;
                sectionHost.Content = capturedSec.pane;
                RefreshEnvAccent();
            };
            navButtons.Add((sec.key, navBorder, ic, txt));
            sidebarStack.Children.Add(navBorder);
        }
        RefreshEnvAccent();

        var sidebarBorder = new Border
        {
            Width = 192,
            Background = PureNeutralTokens.Brush(p.Rail),
            BorderBrush = PureNeutralTokens.Brush(p.Border),
            BorderThickness = new Thickness(1),
            CornerRadius = new CornerRadius(10),
            Padding = new Thickness(8),
            Child = sidebarStack,
        };

        // Test connection feedback strip (hidden until used)
        var testFeedbackBar = new Border
        {
            Visibility = Visibility.Collapsed,
            Background = PureNeutralTokens.Brush(p.Toolbar),
            BorderBrush = PureNeutralTokens.Brush(p.Border),
            BorderThickness = new Thickness(0, 1, 0, 0),
            Padding = new Thickness(16, 7, 16, 7),
        };
        var testStatus = new TextBlock { FontSize = 11.5, TextWrapping = TextWrapping.WrapWholeWords };
        testFeedbackBar.Child = testStatus;

        // Bottom Action Footer (1:1 macOS HostEditorSheet: Test Connection | Import… | Spacer | Cancel | Save | Save & Connect)
        Button MakeFooterOutlineBtn(string text) => new()
        {
            Content = text,
            Background = PureNeutralTokens.Brush(p.Panel),
            BorderBrush = PureNeutralTokens.Brush(p.Border),
            BorderThickness = new Thickness(1),
            Foreground = PureNeutralTokens.Brush(p.Text),
            CornerRadius = new CornerRadius(7),
            Padding = new Thickness(12, 6, 12, 6),
            FontSize = 12,
        };

        var testBtn = MakeFooterOutlineBtn("Test Connection");
        testBtn.Click += async (_, _) =>
        {
            testFeedbackBar.Visibility = Visibility.Visible;
            var tProto = (protoCombo.SelectedItem as ComboBoxItem)?.Tag as string ?? "ssh";
            if (tProto == "local_pty")
            {
                testStatus.Text = "✓ Local ConPTY shell ready";
                testStatus.Foreground = PureNeutralTokens.Brush(p.BrandEmerald);
                return;
            }
            var hostAddr = addrBox.Text?.Trim() ?? "";
            var hostPort = int.TryParse(portBox.Text?.Trim(), out var pt) && pt > 0 ? pt : (tProto == "rdp" ? 3389 : 22);
            if (string.IsNullOrEmpty(hostAddr))
            {
                testStatus.Text = "Enter a Host / IP address first.";
                testStatus.Foreground = PureNeutralTokens.Brush("#E5484D");
                return;
            }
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
                testStatus.Text = $"✓ TCP reachable at {hostAddr}:{hostPort} ({sw.ElapsedMilliseconds} ms)";
                testStatus.Foreground = PureNeutralTokens.Brush(p.BrandEmerald);
            }
            catch (Exception ex)
            {
                testStatus.Text = $"✕ Unreachable ({hostAddr}:{hostPort}): {ex.Message}";
                testStatus.Foreground = PureNeutralTokens.Brush("#E5484D");
            }
            finally { testBtn.IsEnabled = true; }
        };

        var importBtn = MakeFooterOutlineBtn("Import…");
        importBtn.Click += (_, _) => { CloseFloatingOverlay(); _ = ShowImportWizardDialogAsync(); };

        void CommitHost(bool connectImmediately)
        {
            var hid = editingId ?? Guid.NewGuid().ToString();
            var proto = (protoCombo.SelectedItem as ComboBoxItem)?.Tag as string ?? "ssh";
            var env = (envCombo.SelectedItem as ComboBoxItem)?.Tag as string ?? "default";
            var grpId = (groupCombo.SelectedItem as ComboBoxItem)?.Tag as string;
            var vScope = (vaultCombo.SelectedItem as ComboBoxItem)?.Tag as string ?? EffectiveWriteVaultScope;
            var kcId = (kcCombo.SelectedItem as ComboBoxItem)?.Tag as string;
            var safeLvl = (safeCombo.SelectedItem as ComboBoxItem)?.Tag as string ?? "guarded";
            var addr = addrBox.Text?.Trim() ?? (proto == "local_pty" ? "localhost" : "");
            if (proto != "local_pty" && string.IsNullOrWhiteSpace(addr))
            {
                testFeedbackBar.Visibility = Visibility.Visible;
                testStatus.Text = "Host / IP address is required.";
                testStatus.Foreground = PureNeutralTokens.Brush("#E5484D");
                return;
            }
            var lbl = string.IsNullOrWhiteSpace(labelBox.Text) ? (string.IsNullOrEmpty(addr) ? "New Host" : addr) : labelBox.Text.Trim();
            var portNum = int.TryParse(portBox.Text?.Trim(), out var pn) ? pn : (proto == "rdp" ? 3389 : 22);
            var keepaliveSecs = int.TryParse(keepaliveBox.Text?.Trim(), out var ka) && ka >= 0 ? ka : 30;

            var vaultObj = LoadOrCreateVaultObject();
            var hostsArr = vaultObj["hosts"] as JsonArray ?? new JsonArray();
            vaultObj["hosts"] = hostsArr;

            var trimmedUser = userBox.Text?.Trim() ?? "";
            if (!string.IsNullOrEmpty(passBox.Password))
            {
                var matchedKid = FindOrCreateKeychainIdentity(vaultObj, vScope, "password", trimmedUser, lbl, passBox.Password, kcId);
                if (!string.IsNullOrEmpty(matchedKid))
                {
                    kcId = matchedKid;
                    DeleteVaultSecret("host-secrets", $"host:{hid}:password");
                }
                else
                {
                    SetVaultSecret("host-secrets", $"host:{hid}:password", passBox.Password);
                }
            }
            if (!string.IsNullOrWhiteSpace(pemBox.Text))
            {
                var pemTrimmed = pemBox.Text.Trim();
                var pemKind = pemTrimmed.Contains("RSA PRIVATE KEY") ? "rsa" : (pemTrimmed.Contains("EC PRIVATE KEY") ? "ecdsa" : "ed25519");
                var matchedKid = FindOrCreateKeychainIdentity(vaultObj, vScope, pemKind, trimmedUser, lbl, pemTrimmed, kcId);
                if (!string.IsNullOrEmpty(matchedKid))
                {
                    kcId = matchedKid;
                    DeleteVaultSecret("host-secrets", $"host:{hid}:key");
                }
                else
                {
                    SetVaultSecret("host-secrets", $"host:{hid}:key", pemTrimmed);
                }
            }

            var hostNode = new JsonObject
            {
                ["id"] = hid,
                ["vault_id"] = vScope,
                ["group_id"] = string.IsNullOrEmpty(grpId) ? null : grpId,
                ["label"] = lbl,
                ["protocol"] = proto,
                ["address"] = string.IsNullOrEmpty(addr) ? "localhost" : addr,
                ["port"] = portNum,
                ["username"] = string.IsNullOrWhiteSpace(trimmedUser) ? null : trimmedUser,
                ["environment"] = env,
                ["keychain_item_id"] = string.IsNullOrEmpty(kcId) ? null : kcId,
                ["safe_mode"] = safeLvl,
                ["jump_chain"] = new JsonArray(),
                ["jump_route"] = string.IsNullOrWhiteSpace(jumpBox.Text) ? null : jumpBox.Text.Trim(),
                ["agent_forwarding"] = agentFwdToggle.IsOn,
                ["keepalive_seconds"] = keepaliveSecs,
                ["pre_connect_hook"] = string.IsNullOrWhiteSpace(preHookBox.Text) ? null : new JsonObject { ["command"] = preHookBox.Text.Trim(), ["timeout_seconds"] = 30, ["abort_on_failure"] = false },
                ["post_disconnect_hook"] = string.IsNullOrWhiteSpace(postHookBox.Text) ? null : new JsonObject { ["command"] = postHookBox.Text.Trim(), ["timeout_seconds"] = 30, ["abort_on_failure"] = false },
                ["rdp"] = proto == "rdp"
                    ? new JsonObject
                    {
                        ["domain"] = string.IsNullOrWhiteSpace(domainBox.Text) ? null : domainBox.Text.Trim(),
                        ["width"] = 1280,
                        ["height"] = 800,
                        ["color_depth"] = 32,
                        ["enable_tls"] = rdpTlsToggle.IsOn,
                        ["enable_nla"] = rdpNlaToggle.IsOn,
                        ["allow_standard_security"] = !rdpNlaToggle.IsOn,
                        ["clipboard_enabled"] = true,
                        ["dynamic_resize"] = true,
                    }
                    : null,
                ["tags"] = ParseTagsArray(tagsBox.Text),
                ["favorite"] = isEdit && existing!.Value.TryGetProperty("favorite", out var favEl) && favEl.ValueKind == JsonValueKind.True,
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

            CloseFloatingOverlay();
            SaveVaultAndReload(vaultObj);
            PromoteDirectHostSecretsIntoKeychain();
            LoadVaultHosts();
            RenderSection();
            ShowToast(isEdit ? $"Saved '{lbl}'" : $"Created '{lbl}'");

            if (connectImmediately)
            {
                var saved = _hosts.FirstOrDefault(x => GetStr(x, "id") == hid);
                if (saved.ValueKind == JsonValueKind.Object) OpenHostTab(saved);
            }
        }

        var cancelBtn = MakeFooterOutlineBtn("Cancel");
        cancelBtn.Click += (_, _) => CloseFloatingOverlay();
        var saveBtn = MakeFooterOutlineBtn("Save");
        saveBtn.Click += (_, _) => CommitHost(connectImmediately: false);
        saveConnectBtn.Click += (_, _) => CommitHost(connectImmediately: true);

        var footerLeft = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, VerticalAlignment = VerticalAlignment.Center };
        footerLeft.Children.Add(testBtn);
        footerLeft.Children.Add(importBtn);
        if (isEdit && !string.IsNullOrEmpty(editingId))
        {
            var dupBtn = MakeFooterOutlineBtn("Duplicate");
            dupBtn.Click += (_, _) => { CloseFloatingOverlay(); DuplicateHost(editingId, null, useSourceGroup: true); };
            footerLeft.Children.Add(dupBtn);
        }

        var footerRight = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, VerticalAlignment = VerticalAlignment.Center };
        footerRight.Children.Add(cancelBtn);
        footerRight.Children.Add(saveBtn);
        footerRight.Children.Add(saveConnectBtn);

        var footerGrid = new Grid { Padding = new Thickness(16, 12, 16, 12) };
        footerGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        footerGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        footerGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        Grid.SetColumn(footerLeft, 0);
        Grid.SetColumn(footerRight, 2);
        footerGrid.Children.Add(footerLeft);
        footerGrid.Children.Add(footerRight);

        var footerBorder = new Border
        {
            Background = PureNeutralTokens.Brush(p.Toolbar),
            BorderBrush = PureNeutralTokens.Brush(p.Border),
            BorderThickness = new Thickness(0, 1, 0, 0),
            Child = footerGrid,
        };

        // Right detail pane (Header + Scrollable settings cards)
        var rightHeader = new StackPanel { Spacing = 2, Margin = new Thickness(2, 2, 2, 12) };
        rightHeader.Children.Add(headerTitleLbl);
        rightHeader.Children.Add(headerSubLbl);

        var rightPane = new Grid();
        rightPane.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        rightPane.RowDefinitions.Add(new RowDefinition { Height = new GridLength(1, GridUnitType.Star) });
        Grid.SetRow(rightHeader, 0);
        Grid.SetRow(sectionHost, 1);
        rightPane.Children.Add(rightHeader);
        rightPane.Children.Add(sectionHost);

        // Main 2-column body (192px left sidebar + right detail pane)
        var bodyGrid = new Grid { Padding = new Thickness(14, 14, 14, 10), ColumnSpacing = 14 };
        bodyGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        bodyGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        Grid.SetColumn(sidebarBorder, 0);
        Grid.SetColumn(rightPane, 1);
        bodyGrid.Children.Add(sidebarBorder);
        bodyGrid.Children.Add(rightPane);

        // Outer modal card (760×580 — exact macOS HostEditorSheet proportions)
        var outerLayout = new Grid();
        outerLayout.RowDefinitions.Add(new RowDefinition { Height = new GridLength(1, GridUnitType.Star) });
        outerLayout.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        outerLayout.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        Grid.SetRow(bodyGrid, 0);
        Grid.SetRow(testFeedbackBar, 1);
        Grid.SetRow(footerBorder, 2);
        outerLayout.Children.Add(bodyGrid);
        outerLayout.Children.Add(testFeedbackBar);
        outerLayout.Children.Add(footerBorder);

        var modalCard = new Border
        {
            Width = 760,
            Height = 580,
            Background = PureNeutralTokens.Brush(p.Canvas),
            BorderBrush = PureNeutralTokens.Brush(p.Border),
            BorderThickness = new Thickness(1),
            CornerRadius = new CornerRadius(12),
            Shadow = new ThemeShadow(),
            Child = outerLayout,
        };

        ShowFloatingOverlay(modalCard);
        return Task.CompletedTask;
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

        var res = await ShowOverlayModalAsync(
            title: lbl,
            subtitle: $"{proto.ToUpperInvariant()} · {user}@{addr}:{port}",
            content: panel,
            primaryText: "Connect",
            secondaryText: "Edit",
            closeText: "Done",
            width: 540,
            primaryDestructive: env.Equals("production", StringComparison.OrdinalIgnoreCase),
            headerIconGlyph: ProtocolGlyph(proto));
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
        var user = GetStr(item, "default_username", GetStr(item, "username"));
        var pubKey = GetStr(item, "public_key_openssh");
        var fp = GetStr(item, "public_key_fingerprint");
        var secret = GetKeychainSecret(kid) ?? "";

        var panel = new StackPanel { Spacing = 8, MinWidth = 480 };
        panel.Children.Add(MakeDetailRow("Type", kind.ToUpperInvariant(), p));
        panel.Children.Add(MakeDetailRow("Default User", string.IsNullOrEmpty(user) ? "—" : user, p));
        panel.Children.Add(MakeDetailRow("Vault Scope", DisplayNameForVaultScope(GetStr(item, "vault_id", "personal")), p));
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

        if (await ShowOverlayModalAsync(
            title: label,
            subtitle: $"{kind.ToUpperInvariant()} · Keychain Identity",
            content: panel,
            primaryText: "Edit",
            closeText: "Done",
            width: 540,
            headerIconGlyph: "\uE8D7") == ContentDialogResult.Primary)
        {
            await ShowKeychainEditorDialogAsync(item);
        }
    }

    private async Task ShowKeychainEditorDialogAsync(JsonElement? existing)
    {
        var isEdit = existing is not null;
        var kid = isEdit ? GetStr(existing!.Value, "id") : Guid.NewGuid().ToString();
        var existingSecret = isEdit ? (GetKeychainSecret(kid) ?? "") : "";
        var generatedPub = isEdit ? GetStr(existing!.Value, "public_key_openssh") : "";
        var generatedFp = isEdit ? GetStr(existing!.Value, "public_key_fingerprint") : "";

        var labelBox = new TextBox { Header = "Label", PlaceholderText = "Production Ed25519 Key", Text = isEdit ? GetStr(existing!.Value, "label") : "" };
        var kindCombo = new ComboBox { Header = "Credential Type", HorizontalAlignment = HorizontalAlignment.Stretch };
        string[] kinds = ["password", "ed25519", "rsa", "ecdsa", "open_ssh_certificate"];
        var curKind = isEdit ? GetStr(existing!.Value, "kind", "password").ToLowerInvariant() : "ed25519";
        foreach (var k in kinds) kindCombo.Items.Add(new ComboBoxItem { Content = k.ToUpperInvariant(), Tag = k });
        kindCombo.SelectedIndex = Math.Max(0, Array.IndexOf(kinds, curKind));

        var userBox = new TextBox { Header = "Default Username", Text = isEdit ? GetStr(existing!.Value, "default_username", GetStr(existing!.Value, "username", Environment.UserName)) : Environment.UserName };

        var kcVaultCombo = new ComboBox { Header = "Vault Scope", HorizontalAlignment = HorizontalAlignment.Stretch };
        kcVaultCombo.Items.Add(new ComboBoxItem { Content = "Personal Vault", Tag = "personal" });
        var curKcVault = isEdit ? GetStr(existing!.Value, "vault_id", EffectiveWriteVaultScope) : EffectiveWriteVaultScope;
        if (string.IsNullOrWhiteSpace(curKcVault)) curKcVault = "personal";
        var selKcVault = 0;
        var kvIdx = 1;
        foreach (var srv in _linkedServers.Where(s => s.IncludePersonalVault && s.SignedIn))
        {
            var tag = srv.ScopedVaultId("personal");
            kcVaultCombo.Items.Add(new ComboBoxItem { Content = $"Personal Vault ({srv.Label})", Tag = tag });
            if (tag == curKcVault) selKcVault = kvIdx;
            kvIdx++;
        }
        foreach (var orgEntry in _orgs)
        {
            var tag = orgEntry.VaultScope;
            var kcOrgLbl = string.IsNullOrWhiteSpace(orgEntry.ServerLabel) ? $"Org: {orgEntry.Name}" : $"Org: {orgEntry.Name} ({orgEntry.ServerLabel})";
            kcVaultCombo.Items.Add(new ComboBoxItem { Content = kcOrgLbl, Tag = tag });
            if (tag == curKcVault) selKcVault = kvIdx;
            kvIdx++;
        }
        foreach (var teamEntry in _teams)
        {
            var tag = teamEntry.VaultScope;
            var kcTeamLbl = string.IsNullOrWhiteSpace(teamEntry.ServerLabel) ? $"Team: {teamEntry.Name}" : $"Team: {teamEntry.Name} ({teamEntry.ServerLabel})";
            kcVaultCombo.Items.Add(new ComboBoxItem { Content = kcTeamLbl, Tag = tag });
            if (tag == curKcVault) selKcVault = kvIdx;
            kvIdx++;
        }
        kcVaultCombo.SelectedIndex = selKcVault;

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
                    if (doc.RootElement.TryGetProperty("ok", out var ok) && ok.ValueKind == JsonValueKind.True)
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
        panel.Children.Add(kcVaultCombo);
        panel.Children.Add(keyTools);
        panel.Children.Add(secretBox);
        panel.Children.Add(fpLabel);

        if (await ShowOverlayModalAsync(
            title: isEdit ? "Edit Keychain Identity" : "New Keychain Identity",
            content: panel,
            primaryText: "Save",
            closeText: "Cancel",
            width: 560,
            headerIconGlyph: "\uE8D7") != ContentDialogResult.Primary) return;

        var lbl = labelBox.Text?.Trim();
        if (string.IsNullOrEmpty(lbl)) return;
        var kindTag = (kindCombo.SelectedItem as ComboBoxItem)?.Tag as string ?? "password";
        if (!string.IsNullOrEmpty(secretBox.Text))
            SetVaultSecret("host-secrets", $"keychain:{kid}:secret", secretBox.Text);

        var vaultObj = LoadOrCreateVaultObject();
        var arr = vaultObj["keychain_items"] as JsonArray ?? new JsonArray();
        vaultObj["keychain_items"] = arr;
        var chosenKcVault = (kcVaultCombo.SelectedItem as ComboBoxItem)?.Tag as string ?? EffectiveWriteVaultScope;
        var node = new JsonObject
        {
            ["id"] = kid,
            ["vault_id"] = string.IsNullOrWhiteSpace(chosenKcVault) ? "personal" : chosenKcVault,
            ["label"] = lbl,
            ["kind"] = kindTag,
            ["default_username"] = string.IsNullOrWhiteSpace(userBox.Text) ? null : userBox.Text.Trim(),
            ["public_key_openssh"] = string.IsNullOrEmpty(generatedPub) ? null : generatedPub,
            ["public_key_fingerprint"] = string.IsNullOrEmpty(generatedFp) ? null : generatedFp,
            ["hardware_backed"] = false,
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
        string[] dirs = ["local", "remote", "dynamic_socks5"];
        string[] dirLabels = ["Local (-L) — Local port to remote target", "Remote (-R) — Remote port to local target", "Dynamic (-D) — Local SOCKS5 proxy"];
        var curDir = isEdit ? GetStr(existing!.Value, "direction", "local").ToLowerInvariant() : "local";
        if (curDir == "dynamic") curDir = "dynamic_socks5";
        for (var i = 0; i < dirs.Length; i++) dirCombo.Items.Add(new ComboBoxItem { Content = dirLabels[i], Tag = dirs[i] });
        dirCombo.SelectedIndex = Math.Max(0, Array.IndexOf(dirs, curDir));

        var bindAddrBox = new TextBox { Header = "Bind Address", Text = isEdit ? GetStr(existing!.Value, "bind_address", "127.0.0.1") : "127.0.0.1" };
        var bindPortBox = new TextBox { Header = "Bind Port", Text = isEdit ? GetInt(existing!.Value, "bind_port", 5433).ToString() : "5433" };
        var targetHostBox = new TextBox { Header = "Target Host", Text = isEdit ? GetStr(existing!.Value, "target_host", "127.0.0.1") : "127.0.0.1" };
        var targetPortBox = new TextBox { Header = "Target Port", Text = isEdit ? GetInt(existing!.Value, "target_port", 5432).ToString() : "5432" };

        void SyncDir()
        {
            var isDyn = ((dirCombo.SelectedItem as ComboBoxItem)?.Tag as string) == "dynamic_socks5";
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

        if (await ShowOverlayModalAsync(
            title: isEdit ? "Edit Port Forward Rule" : "New Port Forward Rule",
            content: panel,
            primaryText: "Save",
            closeText: "Cancel",
            width: 520,
            headerIconGlyph: "\uE968") != ContentDialogResult.Primary) return;

        var lbl = string.IsNullOrWhiteSpace(labelBox.Text) ? "Tunnel Rule" : labelBox.Text.Trim();
        var dir = (dirCombo.SelectedItem as ComboBoxItem)?.Tag as string ?? "local";
        var hidTag = (hostCombo.SelectedItem as ComboBoxItem)?.Tag as string ?? "";
        var bp = int.TryParse(bindPortBox.Text?.Trim(), out var bpv) ? bpv : 5433;
        var isDynOut = dir == "dynamic_socks5";
        var tp = isDynOut ? (int?)null : (int.TryParse(targetPortBox.Text?.Trim(), out var tpv) ? tpv : 5432);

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
            ["target_host"] = isDynOut ? null : (targetHostBox.Text?.Trim() ?? "127.0.0.1"),
            ["target_port"] = tp,
            ["auto_start"] = false,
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

        if (await ShowOverlayModalAsync(
            title: isEdit ? "Edit Snippet" : "New Snippet",
            content: panel,
            primaryText: "Save",
            closeText: "Cancel",
            width: 520,
            headerIconGlyph: "\uE943") != ContentDialogResult.Primary) return;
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
            ["execute_immediately"] = false,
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
        if (isEdit && existing!.Value.TryGetProperty("root", out var rootNode))
            ExtractWorkspaceHostIds(rootNode, ref curPrimary, ref curSecondary);
        else if (isEdit && existing!.Value.TryGetProperty("layout", out var lay))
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

        if (await ShowOverlayModalAsync(
            title: isEdit ? "Edit Split Workspace" : "New Split Workspace",
            content: panel,
            primaryText: "Save",
            closeText: "Cancel",
            width: 500,
            headerIconGlyph: "\uF0E2") != ContentDialogResult.Primary) return;
        if (string.IsNullOrWhiteSpace(nameBox.Text)) return;

        var h1 = (p1Combo.SelectedItem as ComboBoxItem)?.Tag as string ?? "";
        var h2 = (p2Combo.SelectedItem as ComboBoxItem)?.Tag as string ?? "";
        JsonNode leaf0 = new JsonObject { ["node"] = "leaf", ["pane_id"] = "p0", ["host_id"] = string.IsNullOrEmpty(h1) ? null : h1, ["initial_cwd"] = null };
        JsonNode rootNodeOut = string.IsNullOrEmpty(h2)
            ? leaf0
            : new JsonObject
            {
                ["node"] = "split",
                ["axis"] = "vertical",
                ["ratio_bps"] = 5000,
                ["first"] = leaf0,
                ["second"] = new JsonObject { ["node"] = "leaf", ["pane_id"] = "p1", ["host_id"] = h2 == "__local_pty__" ? null : h2, ["initial_cwd"] = null },
            };

        var vaultObj = LoadOrCreateVaultObject();
        var arr = vaultObj["workspaces"] as JsonArray ?? new JsonArray();
        vaultObj["workspaces"] = arr;
        var node = new JsonObject
        {
            ["id"] = wid,
            ["vault_id"] = EffectiveWriteVaultScope,
            ["name"] = nameBox.Text.Trim(),
            ["root"] = rootNodeOut,
            ["auto_start_tunnel_ids"] = new JsonArray(),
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

        if (await ShowOverlayModalAsync(
            title: "Import Connections",
            subtitle: "OpenSSH, PuTTY, MobaXterm, Termius, Tabby, RDP, CSV & JSON",
            content: panel,
            primaryText: "Import Selected",
            closeText: "Cancel",
            width: 660,
            maxHeight: 640,
            headerIconGlyph: "\uE896") != ContentDialogResult.Primary) return;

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

    // ─── 12. Floating Account & Sign-In Modal (1:1 macOS AccountModal — brand mark, Google G icon, top-right ×, ZERO "Done" footer!) ───
    private Task ShowAccountModalAsync()
    {
        var p = CurrentPalette;
        var signedIn = !string.IsNullOrWhiteSpace(_accessToken);
        var statusLine = new TextBlock { Foreground = PureNeutralTokens.Brush(p.Muted), FontSize = 12, TextWrapping = TextWrapping.Wrap, HorizontalAlignment = HorizontalAlignment.Center, TextAlignment = TextAlignment.Center };
        CancellationTokenSource? oauthCts = null;

        var card = new Border
        {
            Width = signedIn ? 460 : 420,
            Background = PureNeutralTokens.Brush(p.Panel),
            BorderBrush = PureNeutralTokens.Brush(p.Border),
            BorderThickness = new Thickness(1),
            CornerRadius = new CornerRadius(14),
            Padding = new Thickness(24, 22, 24, 20),
            Shadow = new ThemeShadow(),
        };

        var hostGrid = new Grid();
        var panel = new StackPanel { Spacing = 14 };

        // Subtle top-right × close button (1:1 macOS TBModalCloseButton)
        var closeBtn = new Button
        {
            Content = new FontIcon { Glyph = "\uE711", FontSize = 11, Foreground = PureNeutralTokens.Brush(p.Muted) },
            Background = PureNeutralTokens.Brush(p.Canvas),
            BorderBrush = PureNeutralTokens.Brush(p.Border),
            BorderThickness = new Thickness(1),
            Width = 28,
            Height = 28,
            Padding = new Thickness(0),
            CornerRadius = new CornerRadius(14),
            HorizontalAlignment = HorizontalAlignment.Right,
            VerticalAlignment = VerticalAlignment.Top,
        };
        ToolTipService.SetToolTip(closeBtn, "Close (Esc)");
        closeBtn.Click += (_, _) => CloseFloatingOverlay();

        async Task RunPkceAsync(string? prov)
        {
            oauthCts?.Cancel();
            oauthCts = new CancellationTokenSource();
            statusLine.Text = "Waiting for sign-in in your browser…";
            statusLine.Visibility = Visibility.Visible;
            var res = await OAuthLoopbackService.SignInInteractiveAsync(_serverOrigin, prov, oauthCts.Token);
            if (res.Ok && !string.IsNullOrWhiteSpace(res.AccessToken))
            {
                _accessToken = res.AccessToken;
                SetVaultSecret("cloud", "oauth-access-token", res.AccessToken);
                if (!string.IsNullOrWhiteSpace(res.RefreshToken))
                {
                    _refreshToken = res.RefreshToken;
                    SetVaultSecret("cloud", "oauth-refresh-token", res.RefreshToken);
                }
                _syncState = "idle";
                _syncErrorMessage = "";
                CloseFloatingOverlay();
                await RefreshCloudWorkspaceAsync(interactive: true);
            }
            else
            {
                statusLine.Text = res.Error ?? "Sign-in failed.";
            }
        }

        if (signedIn)
        {
            var acctDisp = !string.IsNullOrWhiteSpace(_cachedAccountDisplayName)
                ? _cachedAccountDisplayName.Trim()
                : (string.IsNullOrEmpty(_cachedAccountEmail) ? "TermBase Account" : _cachedAccountEmail);
            var initials = UserInitialsFrom(acctDisp);
            var headerRow = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 12, Margin = new Thickness(0, 0, 32, 0) };
            headerRow.Children.Add(new Border
            {
                Width = 44,
                Height = 44,
                CornerRadius = new CornerRadius(22),
                Background = PureNeutralTokens.Brush("#2422C55E"),
                BorderBrush = PureNeutralTokens.Brush("#7322C55E"),
                BorderThickness = new Thickness(1.5),
                Child = new TextBlock { Text = initials, Foreground = PureNeutralTokens.Brush(p.BrandEmerald), FontSize = 15, FontWeight = Microsoft.UI.Text.FontWeights.Bold, HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center },
            });
            var titleStack = new StackPanel { Spacing = 2, VerticalAlignment = VerticalAlignment.Center };
            var nameBadgeRow = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, VerticalAlignment = VerticalAlignment.Center };
            nameBadgeRow.Children.Add(new TextBlock { Text = acctDisp, Foreground = PureNeutralTokens.Brush(p.Text), FontSize = 15.5, FontWeight = Microsoft.UI.Text.FontWeights.Bold });

            var (pillText, pillFg, pillBg) = _syncState switch
            {
                "expired" => ("● Session Expired", "#D97706", "#29D97706"),
                "error" => ("● Sync Offline", "#E5484D", "#29E5484D"),
                "syncing" => ("● Syncing…", p.BrandEmerald, "#2422C55E"),
                "synced" => ("● Synced", p.BrandEmerald, "#2422C55E"),
                _ => ("● Connecting…", p.Muted, "#248E8E8E"),
            };
            nameBadgeRow.Children.Add(new Border
            {
                Background = PureNeutralTokens.Brush(pillBg),
                CornerRadius = new CornerRadius(10),
                Padding = new Thickness(7, 2, 7, 2),
                Child = new TextBlock { Text = pillText, Foreground = PureNeutralTokens.Brush(pillFg), FontSize = 10, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold },
            });
            titleStack.Children.Add(nameBadgeRow);
            titleStack.Children.Add(new TextBlock { Text = string.IsNullOrEmpty(_cachedAccountEmail) ? "Signed In" : _cachedAccountEmail, Foreground = PureNeutralTokens.Brush(p.Muted), FontFamily = new FontFamily("Cascadia Mono, Consolas"), FontSize = 11.5 });
            headerRow.Children.Add(titleStack);
            panel.Children.Add(headerRow);

            // Surface real expired/error state with 1-click reconnect (NEVER hide behind a fake Synced badge!)
            if (_syncState is "expired" or "error")
            {
                var alertBg = _syncState == "expired" ? "#26D97706" : "#26E5484D";
                var alertBd = _syncState == "expired" ? "#73D97706" : "#73E5484D";
                var alertFg = _syncState == "expired" ? "#F59E0B" : "#F87171";
                var alertBox = new Border
                {
                    Background = PureNeutralTokens.Brush(alertBg),
                    BorderBrush = PureNeutralTokens.Brush(alertBd),
                    BorderThickness = new Thickness(1),
                    CornerRadius = new CornerRadius(10),
                    Padding = new Thickness(12, 10, 12, 10),
                };
                var alertStack = new StackPanel { Spacing = 8 };
                alertStack.Children.Add(new TextBlock
                {
                    Text = string.IsNullOrWhiteSpace(_syncErrorMessage)
                        ? "Your sign-in session expired. Reconnect to resume encrypted vault sync."
                        : _syncErrorMessage,
                    Foreground = PureNeutralTokens.Brush(alertFg),
                    FontSize = 11.5,
                    TextWrapping = TextWrapping.Wrap,
                });
                if (_syncState == "expired")
                {
                    var reconnectRow = new Grid { ColumnSpacing = 8 };
                    reconnectRow.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
                    reconnectRow.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });

                    var gReInner = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 7, HorizontalAlignment = HorizontalAlignment.Center };
                    gReInner.Children.Add(BuildGoogleLogoMark(14));
                    gReInner.Children.Add(new TextBlock { Text = "Reconnect Google", Foreground = PureNeutralTokens.Brush("#141414"), FontSize = 12, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold });
                    var gReBtn = new Button { Content = gReInner, HorizontalAlignment = HorizontalAlignment.Stretch, Height = 34, Background = PureNeutralTokens.Brush("#F5F5F5"), CornerRadius = new CornerRadius(7) };
                    gReBtn.Click += async (_, _) => await RunPkceAsync("google");

                    var eReBtn = new Button
                    {
                        Content = "Email / Passkey",
                        HorizontalAlignment = HorizontalAlignment.Stretch,
                        Height = 34,
                        Background = PureNeutralTokens.Brush(p.BrandEmerald),
                        Foreground = PureNeutralTokens.Brush(p.PrimaryButtonFg),
                        FontSize = 12,
                        FontWeight = Microsoft.UI.Text.FontWeights.SemiBold,
                        CornerRadius = new CornerRadius(7),
                    };
                    eReBtn.Click += async (_, _) => await RunPkceAsync(null);

                    Grid.SetColumn(gReBtn, 0);
                    Grid.SetColumn(eReBtn, 1);
                    reconnectRow.Children.Add(gReBtn);
                    reconnectRow.Children.Add(eReBtn);
                    alertStack.Children.Add(reconnectRow);
                    statusLine.Visibility = Visibility.Collapsed;
                    alertStack.Children.Add(statusLine);
                }
                alertBox.Child = alertStack;
                panel.Children.Add(alertBox);
            }

            // 3-Column Metrics Strip (matching macOS signedInBody 1:1)
            var metrics = new Grid { ColumnSpacing = 8 };
            metrics.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            metrics.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            metrics.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            Border MakeStatTile(string glyph, string val, string label) => new()
            {
                Background = PureNeutralTokens.Brush(p.Canvas),
                BorderBrush = PureNeutralTokens.Brush(p.Border),
                BorderThickness = new Thickness(1),
                CornerRadius = new CornerRadius(9),
                Padding = new Thickness(10, 8, 10, 8),
                Child = new StackPanel
                {
                    Spacing = 2,
                    Children =
                    {
                        new StackPanel { Orientation = Orientation.Horizontal, Spacing = 5, Children = { new FontIcon { Glyph = glyph, FontSize = 11, Foreground = PureNeutralTokens.Brush(p.BrandEmerald) }, new TextBlock { Text = label, Foreground = PureNeutralTokens.Brush(p.Muted), FontSize = 10.5 } } },
                        new TextBlock { Text = val, Foreground = PureNeutralTokens.Brush(p.Text), FontSize = 14, FontWeight = Microsoft.UI.Text.FontWeights.Bold },
                    }
                }
            };
            var m0 = MakeStatTile("\uE731", _orgs.Count.ToString(), "Orgs");
            var m1 = MakeStatTile("\uE716", _teams.Count.ToString(), "Teams");
            var m2 = MakeStatTile("\uE753", _serverOrigin.Contains("api.termbase.app", StringComparison.OrdinalIgnoreCase) ? "Cloud" : "Self-Hosted", "Server");
            Grid.SetColumn(m0, 0); Grid.SetColumn(m1, 1); Grid.SetColumn(m2, 2);
            metrics.Children.Add(m0); metrics.Children.Add(m1); metrics.Children.Add(m2);
            panel.Children.Add(metrics);

            // Grouped Action Rows
            var groupBox = new Border
            {
                Background = PureNeutralTokens.Brush(p.Canvas),
                BorderBrush = PureNeutralTokens.Brush(p.Border),
                BorderThickness = new Thickness(1),
                CornerRadius = new CornerRadius(10),
            };
            var groupList = new StackPanel();
            Button MakeActionRow(string glyph, string title, bool danger, Action onClick)
            {
                var fg = danger ? "#E5484D" : p.Text;
                var b = new Button
                {
                    HorizontalAlignment = HorizontalAlignment.Stretch,
                    HorizontalContentAlignment = HorizontalAlignment.Stretch,
                    Background = new SolidColorBrush(Microsoft.UI.Colors.Transparent),
                    BorderThickness = new Thickness(0),
                    Padding = new Thickness(12, 9, 12, 9),
                };
                var rg = new Grid { ColumnSpacing = 10 };
                rg.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
                rg.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
                rg.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
                rg.Children.Add(new FontIcon { Glyph = glyph, FontSize = 13, Foreground = PureNeutralTokens.Brush(danger ? "#E5484D" : p.BrandEmerald) });
                var t = new TextBlock { Text = title, Foreground = PureNeutralTokens.Brush(fg), FontSize = 12.5, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold, VerticalAlignment = VerticalAlignment.Center };
                var ch = new FontIcon { Glyph = "\uE76C", FontSize = 10, Foreground = PureNeutralTokens.Brush(p.Muted), VerticalAlignment = VerticalAlignment.Center };
                Grid.SetColumn(t, 1); Grid.SetColumn(ch, 2);
                rg.Children.Add(t); rg.Children.Add(ch);
                b.Content = rg;
                b.Click += (_, _) => onClick();
                return b;
            }
            groupList.Children.Add(MakeActionRow("\uE895", "Sync Vaults & Organizations Now", false, () => { CloseFloatingOverlay(); _ = RefreshCloudWorkspaceAsync(interactive: true); }));
            groupList.Children.Add(new Border { Height = 1, Background = PureNeutralTokens.Brush(p.Border) });
            var portalUrl = _serverOrigin.Contains("api.termbase.app", StringComparison.OrdinalIgnoreCase) ? "https://account.termbase.app" : _serverOrigin.TrimEnd('/');
            groupList.Children.Add(MakeActionRow("\uE8A7", "Open Web Account Portal", false, () => { if (Uri.TryCreate(portalUrl, UriKind.Absolute, out var u)) _ = Windows.System.Launcher.LaunchUriAsync(u); }));
            groupList.Children.Add(new Border { Height = 1, Background = PureNeutralTokens.Brush(p.Border) });
            groupList.Children.Add(MakeActionRow("\uF3B1", "Sign Out", true, () => { CloseFloatingOverlay(); SignOutAccount(); }));
            groupBox.Child = groupList;
            panel.Children.Add(groupBox);
        }
        else
        {
            // Centered Brand Hero (1:1 macOS signedOutBody: 48px TermBase App Mark + bold title + centered subtitle)
            var hero = new StackPanel { Spacing = 10, HorizontalAlignment = HorizontalAlignment.Center, Margin = new Thickness(0, 4, 0, 2) };
            var mark = BuildTermBaseAppMark(48);
            mark.HorizontalAlignment = HorizontalAlignment.Center;
            hero.Children.Add(mark);
            hero.Children.Add(new TextBlock { Text = "Sign in to TermBase", Foreground = PureNeutralTokens.Brush(p.Text), FontSize = 20, FontWeight = Microsoft.UI.Text.FontWeights.Bold, HorizontalAlignment = HorizontalAlignment.Center });
            hero.Children.Add(new TextBlock
            {
                Text = "Sync encrypted hosts, SSH keys, and team vaults across all your devices.",
                Foreground = PureNeutralTokens.Brush(p.Muted),
                FontSize = 12,
                TextWrapping = TextWrapping.Wrap,
                TextAlignment = TextAlignment.Center,
                MaxWidth = 340,
            });
            panel.Children.Add(hero);

            // Continue with Google (authentic 4-color Google "G" SVG mark!)
            var googleInner = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 10, HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center };
            googleInner.Children.Add(BuildGoogleLogoMark(16));
            googleInner.Children.Add(new TextBlock { Text = "Continue with Google", Foreground = PureNeutralTokens.Brush("#141414"), FontSize = 13.5, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold, VerticalAlignment = VerticalAlignment.Center });
            var googleBtn = new Button
            {
                Content = googleInner,
                HorizontalAlignment = HorizontalAlignment.Stretch,
                Height = 40,
                Background = PureNeutralTokens.Brush("#F5F5F5"),
                BorderBrush = PureNeutralTokens.Brush(_isDarkTheme ? "#F5F5F5" : p.Border),
                CornerRadius = new CornerRadius(9),
            };
            googleBtn.Click += async (_, _) => await RunPkceAsync("google");

            // ─── or ─── divider
            var orGrid = new Grid { ColumnSpacing = 10, Margin = new Thickness(0, 2, 0, 2) };
            orGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            orGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            orGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            orGrid.Children.Add(new Border { Height = 1, Background = PureNeutralTokens.Brush(p.Border), VerticalAlignment = VerticalAlignment.Center });
            var orTxt = new TextBlock { Text = "or", Foreground = PureNeutralTokens.Brush(p.Muted), FontSize = 11 };
            var orR = new Border { Height = 1, Background = PureNeutralTokens.Brush(p.Border), VerticalAlignment = VerticalAlignment.Center };
            Grid.SetColumn(orTxt, 1); Grid.SetColumn(orR, 2);
            orGrid.Children.Add(orTxt); orGrid.Children.Add(orR);

            // Continue with Email or Passkey (emerald envelope icon + right arrow)
            var emailGrid = new Grid { ColumnSpacing = 10 };
            emailGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            emailGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            emailGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            emailGrid.Children.Add(new FontIcon { Glyph = "\uE715", FontSize = 13, Foreground = PureNeutralTokens.Brush(p.BrandEmerald), VerticalAlignment = VerticalAlignment.Center });
            var emailTxt = new TextBlock { Text = "Continue with Email or Passkey", Foreground = PureNeutralTokens.Brush(p.Text), FontSize = 13, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold, VerticalAlignment = VerticalAlignment.Center };
            var emailArr = new FontIcon { Glyph = "\uE72A", FontSize = 11, Foreground = PureNeutralTokens.Brush(p.Muted), VerticalAlignment = VerticalAlignment.Center };
            Grid.SetColumn(emailTxt, 1); Grid.SetColumn(emailArr, 2);
            emailGrid.Children.Add(emailTxt); emailGrid.Children.Add(emailArr);
            var emailBtn = new Button
            {
                Content = emailGrid,
                HorizontalAlignment = HorizontalAlignment.Stretch,
                HorizontalContentAlignment = HorizontalAlignment.Stretch,
                Height = 40,
                Padding = new Thickness(14, 0, 14, 0),
                Background = PureNeutralTokens.Brush(p.Canvas),
                BorderBrush = PureNeutralTokens.Brush(p.Border),
                CornerRadius = new CornerRadius(9),
            };
            emailBtn.Click += async (_, _) => await RunPkceAsync(null);

            // Create free account link
            var regRow = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 5, HorizontalAlignment = HorizontalAlignment.Center };
            regRow.Children.Add(new TextBlock { Text = "New to TermBase?", Foreground = PureNeutralTokens.Brush(p.Muted), FontSize = 11.5, VerticalAlignment = VerticalAlignment.Center });
            var regLink = new HyperlinkButton
            {
                Content = "Create a free account",
                NavigateUri = new Uri("https://account.termbase.app/?mode=register"),
                Foreground = PureNeutralTokens.Brush(p.BrandEmerald),
                FontSize = 11.5,
                FontWeight = Microsoft.UI.Text.FontWeights.SemiBold,
                Padding = new Thickness(0),
            };
            regRow.Children.Add(regLink);

            // Collapsible Desktop Token fallback (with key icon)
            var tokenBox = new PasswordBox { PlaceholderText = "Paste bearer token from account.termbase.app…" };
            var tokenBtn = new Button { Content = "Connect Token & Sync", Background = PureNeutralTokens.Brush(p.BrandEmerald), Foreground = PureNeutralTokens.Brush(p.PrimaryButtonFg), FontWeight = Microsoft.UI.Text.FontWeights.SemiBold };
            tokenBtn.Click += async (_, _) =>
            {
                var tok = tokenBox.Password?.Trim();
                if (string.IsNullOrEmpty(tok)) return;
                _accessToken = tok;
                _refreshToken = null;
                DeleteVaultSecret("cloud", "oauth-refresh-token");
                SetVaultSecret("cloud", "oauth-access-token", tok);
                _syncState = "idle";
                _syncErrorMessage = "";
                CloseFloatingOverlay();
                await RefreshCloudWorkspaceAsync(interactive: true);
            };
            var tokenHdr = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
            tokenHdr.Children.Add(new FontIcon { Glyph = "\uE8D7", FontSize = 12, Foreground = PureNeutralTokens.Brush(p.Muted) });
            tokenHdr.Children.Add(new TextBlock { Text = "Paste desktop token from web portal", Foreground = PureNeutralTokens.Brush(p.Muted), FontSize = 12 });
            var tokenExp = new Expander { Header = tokenHdr, HorizontalAlignment = HorizontalAlignment.Stretch, Content = new StackPanel { Spacing = 8, Children = { tokenBox, tokenBtn } } };

            statusLine.Visibility = Visibility.Collapsed;
            panel.Children.Add(googleBtn);
            panel.Children.Add(orGrid);
            panel.Children.Add(emailBtn);
            panel.Children.Add(regRow);
            panel.Children.Add(statusLine);
            panel.Children.Add(tokenExp);
        }

        // Self-hosted server selector (with server icon)
        var originBox = new TextBox { PlaceholderText = "https://termbase.company.internal", Text = _serverOrigin };
        var originBtns = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        var applyOriginBtn = new Button { Content = "Use Server", Background = PureNeutralTokens.Brush(p.BrandEmerald), Foreground = PureNeutralTokens.Brush(p.PrimaryButtonFg), FontWeight = Microsoft.UI.Text.FontWeights.SemiBold };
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
        var shHdr = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        shHdr.Children.Add(new FontIcon { Glyph = "\uE968", FontSize = 12, Foreground = PureNeutralTokens.Brush(p.Muted) });
        shHdr.Children.Add(new TextBlock { Text = "Self-hosted server", Foreground = PureNeutralTokens.Brush(p.Muted), FontSize = 12 });
        panel.Children.Add(new Expander { Header = shHdr, HorizontalAlignment = HorizontalAlignment.Stretch, Content = new StackPanel { Spacing = 8, Children = { originBox, originBtns } } });

        // Brand E2EE Footer (lock icon + "End-to-end encrypted · Built by Pixel Haven")
        var brandFooter = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 6, HorizontalAlignment = HorizontalAlignment.Center, Margin = new Thickness(0, 4, 0, 0) };
        brandFooter.Children.Add(new FontIcon { Glyph = "\uE72E", FontSize = 10.5, Foreground = PureNeutralTokens.Brush(p.BrandEmerald) });
        brandFooter.Children.Add(new TextBlock { Text = "End-to-end encrypted · Built by Pixel Haven", Foreground = PureNeutralTokens.Brush(p.Muted), FontSize = 11 });
        panel.Children.Add(brandFooter);

        hostGrid.Children.Add(panel);
        hostGrid.Children.Add(closeBtn);
        card.Child = hostGrid;

        ShowFloatingOverlay(card, () => oauthCts?.Cancel());
        return Task.CompletedTask;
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

    // ─── AI Agents & Local MCP Server Setup Modal (Zero Keychain Access) ───────
    private Task ShowMcpServerDialogAsync()
    {
        var p = CurrentPalette;
        var bundledCli = Path.Combine(AppContext.BaseDirectory, "cli", "termbase.exe");
        var installedCli = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Programs", "TermBase", "cli", "termbase.exe");
        var binPath = File.Exists(bundledCli) ? bundledCli : (File.Exists(installedCli) ? installedCli : "termbase.exe");
        var jsonBinPath = binPath.Replace("\\", "\\\\");

        var root = new StackPanel { Spacing = 12, MinWidth = 540, MaxWidth = 600 };

        // Zero-Keychain Security Banner
        var secCard = new Border
        {
            CornerRadius = new CornerRadius(8),
            BorderThickness = new Thickness(1),
            BorderBrush = PureNeutralTokens.Brush("#1F6B3B"),
            Background = PureNeutralTokens.Brush(_isDarkTheme ? "#12261A" : "#EAF7EF"),
            Padding = new Thickness(12, 10, 12, 10),
        };
        var secStack = new StackPanel { Spacing = 3 };
        secStack.Children.Add(new TextBlock
        {
            Text = "Zero Keychain Access — Enforced in Rust Core",
            FontWeight = Microsoft.UI.Text.FontWeights.SemiBold,
            FontSize = 12.5,
            Foreground = PureNeutralTokens.Brush(p.Text),
        });
        secStack.Children.Add(new TextBlock
        {
            Text = "Keychain items, SSH private keys, passwords, passphrases, and OAuth tokens are NEVER exposed to MCP clients. SSH & SFTP commands authenticate locally inside TermBase and enforce Production Safe Mode.",
            FontSize = 11.5,
            Foreground = PureNeutralTokens.Brush(p.Muted),
            TextWrapping = TextWrapping.WrapWholeWords,
        });
        secCard.Child = secStack;
        root.Children.Add(secCard);

        var clientCombo = new ComboBox { Header = "AI Agent / MCP Client", HorizontalAlignment = HorizontalAlignment.Stretch };
        string[] clients = ["Claude Code", "Claude Desktop", "Cursor", "Antigravity", "Codex", "VS Code"];
        foreach (var c in clients) clientCombo.Items.Add(c);
        clientCombo.SelectedIndex = 0;

        var mutatingCheck = new CheckBox
        {
            Content = "Allow non-destructive mutating commands (--allow-mutating)",
            IsChecked = false,
        };

        var hintText = new TextBlock
        {
            FontFamily = new FontFamily("Cascadia Mono, Consolas"),
            FontSize = 11,
            Foreground = PureNeutralTokens.Brush(p.Muted),
            TextWrapping = TextWrapping.WrapWholeWords,
        };

        var configBox = new TextBox
        {
            IsReadOnly = true,
            AcceptsReturn = true,
            FontFamily = new FontFamily("Cascadia Mono, Consolas"),
            FontSize = 11.5,
            MinHeight = 132,
            TextWrapping = TextWrapping.Wrap,
        };

        void RefreshSnippet()
        {
            var allowMut = mutatingCheck.IsChecked == true;
            var argsJson = allowMut ? "\"mcp\", \"serve\", \"--allow-mutating\"" : "\"mcp\", \"serve\"";
            var argsCli = allowMut ? "mcp serve --allow-mutating" : "mcp serve";
            switch (clientCombo.SelectedIndex)
            {
                case 0: // Claude Code
                    hintText.Text = "Run in PowerShell or Terminal to register globally for Claude Code:";
                    configBox.Text = $"claude mcp add termbase -- \"{binPath}\" {argsCli}";
                    break;
                case 1: // Claude Desktop
                    hintText.Text = @"%APPDATA%\Claude\claude_desktop_config.json";
                    configBox.Text = "{\n  \"mcpServers\": {\n    \"termbase\": {\n      \"command\": \"" + jsonBinPath + "\",\n      \"args\": [" + argsJson + "]\n    }\n  }\n}";
                    break;
                case 2: // Cursor
                    hintText.Text = @"%USERPROFILE%\.cursor\mcp.json";
                    configBox.Text = "{\n  \"mcpServers\": {\n    \"termbase\": {\n      \"command\": \"" + jsonBinPath + "\",\n      \"args\": [" + argsJson + "]\n    }\n  }\n}";
                    break;
                case 3: // Antigravity
                    hintText.Text = @"%USERPROFILE%\.gemini\antigravity\mcp_config.json";
                    configBox.Text = "{\n  \"mcpServers\": {\n    \"termbase\": {\n      \"command\": \"" + jsonBinPath + "\",\n      \"args\": [" + argsJson + "]\n    }\n  }\n}";
                    break;
                case 4: // Codex
                    hintText.Text = @"%USERPROFILE%\.codex\config.toml";
                    configBox.Text = $"[mcp_servers.termbase]\ncommand = \"{jsonBinPath}\"\nargs = [{argsJson}]";
                    break;
                default: // VS Code
                    hintText.Text = ".vscode\\mcp.json";
                    configBox.Text = "{\n  \"servers\": {\n    \"termbase\": {\n      \"type\": \"stdio\",\n      \"command\": \"" + jsonBinPath + "\",\n      \"args\": [" + argsJson + "]\n    }\n  }\n}";
                    break;
            }
        }

        clientCombo.SelectionChanged += (_, _) => RefreshSnippet();
        mutatingCheck.Checked += (_, _) => RefreshSnippet();
        mutatingCheck.Unchecked += (_, _) => RefreshSnippet();
        RefreshSnippet();

        root.Children.Add(clientCombo);
        root.Children.Add(mutatingCheck);
        root.Children.Add(hintText);
        root.Children.Add(configBox);

        root.Children.Add(new TextBlock
        {
            Text = "Available tools (14): list_vaults, list_groups, list_hosts, get_host, list_snippets, list_tunnels, list_workspaces, list_known_hosts, check_safemode, test_connection, ssh_exec, sftp_list, sftp_read, sftp_stat.\nStrictly blocked: Keychain entries, private keys, passwords, OAuth tokens, hosts with ai_policy=never, and destructive commands.",
            FontSize = 11,
            Foreground = PureNeutralTokens.Brush(p.Muted),
            TextWrapping = TextWrapping.WrapWholeWords,
        });

        var copyBtn = new Button
        {
            Content = "Copy Config",
            Background = PureNeutralTokens.Brush(p.BrandEmerald),
            Foreground = PureNeutralTokens.Brush(p.PrimaryButtonFg),
            FontWeight = Microsoft.UI.Text.FontWeights.SemiBold,
            CornerRadius = new CornerRadius(7),
            BorderThickness = new Thickness(0),
            Padding = new Thickness(14, 6, 14, 6),
        };
        copyBtn.Click += (_, _) =>
        {
            var pkg = new DataPackage();
            pkg.SetText(configBox.Text);
            Clipboard.SetContent(pkg);
            ShowToast("Copied MCP config to clipboard");
        };
        var doneBtn = new Button
        {
            Content = "Done",
            Background = PureNeutralTokens.Brush(p.Panel),
            BorderBrush = PureNeutralTokens.Brush(p.Border),
            BorderThickness = new Thickness(1),
            Foreground = PureNeutralTokens.Brush(p.Text),
            CornerRadius = new CornerRadius(7),
            Padding = new Thickness(14, 6, 14, 6),
        };
        doneBtn.Click += (_, _) => CloseFloatingOverlay();

        var hdrGrid = new Grid();
        hdrGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        hdrGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        var hdrTitle = new StackPanel { Spacing = 2 };
        hdrTitle.Children.Add(new TextBlock { Text = "AI Agents & MCP Server", Foreground = PureNeutralTokens.Brush(p.Text), FontSize = 16, FontWeight = Microsoft.UI.Text.FontWeights.Bold });
        hdrTitle.Children.Add(new TextBlock { Text = "Let any MCP-compatible AI agent use your TermBase vaults, hosts, SSH, and SFTP.", Foreground = PureNeutralTokens.Brush(p.Muted), FontSize = 12 });
        Grid.SetColumn(hdrTitle, 0);
        Grid.SetColumn(doneBtn, 1);
        hdrGrid.Children.Add(hdrTitle);
        hdrGrid.Children.Add(doneBtn);

        var outerStack = new StackPanel { Spacing = 14, Padding = new Thickness(20) };
        outerStack.Children.Add(hdrGrid);
        outerStack.Children.Add(root);
        var actRow = new StackPanel { Orientation = Orientation.Horizontal, HorizontalAlignment = HorizontalAlignment.Right, Spacing = 8 };
        actRow.Children.Add(copyBtn);
        outerStack.Children.Add(actRow);

        var card = new Border
        {
            Width = 660,
            MaxHeight = 620,
            Background = PureNeutralTokens.Brush(p.Canvas),
            BorderBrush = PureNeutralTokens.Brush(p.Border),
            BorderThickness = new Thickness(1),
            CornerRadius = new CornerRadius(12),
            Shadow = new ThemeShadow(),
            Child = new ScrollViewer { Content = outerStack },
        };
        ShowFloatingOverlay(card);
        return Task.CompletedTask;
    }
}
