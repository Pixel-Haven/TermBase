using Microsoft.UI.Xaml.Media;
using Windows.UI;

namespace TermBase.WinUI.Theme;

/// <summary>
/// Pure-neutral R=G=B structural color tokens matching apple/Sources/TermBaseKit/DesignTokens.swift
/// and docs/DESIGN_SYSTEM.md (zero blue-grey).
/// </summary>
public sealed class ThemePalette
{
    public bool IsDark { get; init; }
    public string Rail { get; init; } = "#191919";
    public string Toolbar { get; init; } = "#1D1D1D";
    public string Canvas { get; init; } = "#1E1E1E";
    public string Panel { get; init; } = "#222222";
    public string Zebra { get; init; } = "#232323";
    public string Hover { get; init; } = "#2A2A2A";
    public string ActiveTab { get; init; } = "#2D2D2D";
    public string Border { get; init; } = "#333333";
    public string Text { get; init; } = "#E5E5E5";
    public string Muted { get; init; } = "#8E8E8E";
    public string Subtle { get; init; } = "#555555";
    public string BrandEmerald { get; init; } = "#22C55E";
    public string PrimaryButtonFg { get; init; } = "#0D0D0D";
    public string AiButtonBg { get; init; } = "#221E33";
    public string AiButtonBorder { get; init; } = "#6D53B8";
    public string AiButtonFg { get; init; } = "#DDD6FE";

    public static readonly ThemePalette Dark = new()
    {
        IsDark = true,
        Rail = "#191919",
        Toolbar = "#1D1D1D",
        Canvas = "#1E1E1E",
        Panel = "#222222",
        Zebra = "#232323",
        Hover = "#2A2A2A",
        ActiveTab = "#2D2D2D",
        Border = "#333333",
        Text = "#E5E5E5",
        Muted = "#8E8E8E",
        Subtle = "#555555",
        BrandEmerald = "#22C55E",
        PrimaryButtonFg = "#0D0D0D",
        AiButtonBg = "#221E33",
        AiButtonBorder = "#6D53B8",
        AiButtonFg = "#DDD6FE",
    };

    public static readonly ThemePalette Light = new()
    {
        IsDark = false,
        Rail = "#EBEBEB",
        Toolbar = "#F2F2F2",
        Canvas = "#FFFFFF",
        Panel = "#F5F5F5",
        Zebra = "#F9F9F9",
        Hover = "#E8E8E8",
        ActiveTab = "#FFFFFF",
        Border = "#DCDCDC",
        Text = "#1A1A1A",
        Muted = "#737373",
        Subtle = "#A3A3A3",
        BrandEmerald = "#16A34A",
        PrimaryButtonFg = "#FFFFFF",
        AiButtonBg = "#F3EFFE",
        AiButtonBorder = "#8B5CF6",
        AiButtonFg = "#5B21B6",
    };

    public static ThemePalette ForMode(bool isDark) => isDark ? Dark : Light;
}

public static class PureNeutralTokens
{
    public const string DarkRail = "#191919";
    public const string DarkToolbar = "#1D1D1D";
    public const string DarkCanvas = "#1E1E1E";
    public const string DarkPanel = "#222222";
    public const string DarkZebra = "#232323";
    public const string DarkHover = "#2A2A2A";
    public const string DarkActiveTab = "#2D2D2D";
    public const string DarkBorder = "#333333";
    public const string DarkText = "#E5E5E5";
    public const string DarkMuted = "#8E8E8E";

    public const string LightRail = "#EBEBEB";
    public const string LightToolbar = "#F2F2F2";
    public const string LightCanvas = "#FFFFFF";
    public const string LightPanel = "#F5F5F5";
    public const string LightBorder = "#DCDCDC";
    public const string LightText = "#1A1A1A";

    public const string BrandEmerald = "#22C55E";
    public const string EnvProdBanner = "#7A0909";
    public const string EnvProdAccent = "#E5484D";
    public const string EnvStagingBanner = "#78350F";
    public const string EnvStagingAccent = "#D97706";
    public const string EnvLocalBanner = "#134E2A";

    public static SolidColorBrush Brush(string hex)
    {
        var h = hex.TrimStart('#');
        if (h.Length == 8)
        {
            return new SolidColorBrush(Color.FromArgb(
                Convert.ToByte(h[0..2], 16),
                Convert.ToByte(h[2..4], 16),
                Convert.ToByte(h[4..6], 16),
                Convert.ToByte(h[6..8], 16)));
        }
        return new SolidColorBrush(Color.FromArgb(
            255,
            Convert.ToByte(h[0..2], 16),
            Convert.ToByte(h[2..4], 16),
            Convert.ToByte(h[4..6], 16)));
    }

    public static Color ParseColor(string hex)
    {
        var h = hex.TrimStart('#');
        return Color.FromArgb(
            255,
            Convert.ToByte(h[0..2], 16),
            Convert.ToByte(h[2..4], 16),
            Convert.ToByte(h[4..6], 16));
    }

    public static uint ParseRgb24(string hex)
    {
        var h = hex.TrimStart('#');
        return Convert.ToUInt32(h[..6], 16);
    }

    public static string EnvBannerHex(string env, ThemePalette pal) => env.ToLowerInvariant() switch
    {
        "production" => EnvProdBanner,
        "staging" => EnvStagingBanner,
        "local" => EnvLocalBanner,
        _ => pal.Toolbar,
    };

    public static string EnvAccentHex(string env, ThemePalette pal) => env.ToLowerInvariant() switch
    {
        "production" => EnvProdAccent,
        "staging" => EnvStagingAccent,
        "local" => BrandEmerald,
        _ => pal.BrandEmerald,
    };

    public static string EnvBadgeLabel(string env) => env.ToLowerInvariant() switch
    {
        "production" => "PRODUCTION",
        "staging" => "STAGING",
        "local" => "LOCAL",
        _ => "DEFAULT",
    };

    public static byte EnvFfiCode(string env) => env.ToLowerInvariant() switch
    {
        "local" => 1,
        "staging" => 2,
        "production" => 3,
        _ => 0,
    };

    public static byte SafeModeFfiCode(string level) => level.ToLowerInvariant() switch
    {
        "off" => 0,
        "alert" => 1,
        _ => 2,
    };

    public static string ProtocolBadgeHex(string proto) => proto.ToLowerInvariant() switch
    {
        "ssh" => "#16A34A",
        "rdp" => "#0284C7",
        "mosh" => "#7C3AED",
        "telnet" => "#D97706",
        "serial" => "#B45309",
        "local_pty" => "#3F3F46",
        "aws_ssm" => "#EA580C",
        "kubectl_exec" => "#2563EB",
        _ => "#16A34A",
    };

    public static string ProtocolShortCode(string proto) => proto.ToLowerInvariant() switch
    {
        "ssh" => "SH",
        "rdp" => "RD",
        "mosh" => "MO",
        "telnet" => "TL",
        "serial" => "SR",
        "local_pty" => ">_",
        "aws_ssm" => "SM",
        "kubectl_exec" => "K8",
        _ => "SH",
    };
}
