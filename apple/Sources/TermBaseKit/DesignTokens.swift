import SwiftUI

/// Pure-neutral R=G=B structural color contract matching `docs/DESIGN_SYSTEM.md`.
/// Zero Tailwind slate, navy, or blue-tinted grays anywhere in chrome.
public enum TermBaseThemeMode: String, CaseIterable, Sendable {
    case dark
    case light
}

public struct TBRGBColor: Equatable, Sendable {
    public let r: UInt8
    public let g: UInt8
    public let b: UInt8

    public init(_ hex: UInt32) {
        self.r = UInt8((hex >> 16) & 0xFF)
        self.g = UInt8((hex >> 8) & 0xFF)
        self.b = UInt8(hex & 0xFF)
    }

    public var isPureNeutral: Bool { r == g && g == b }

    public var swiftUIColor: Color {
        Color(red: Double(r) / 255.0, green: Double(g) / 255.0, blue: Double(b) / 255.0)
    }
}

public struct TermBasePalette: Equatable, Sendable {
    public let rail: TBRGBColor
    public let toolbar: TBRGBColor
    public let canvas: TBRGBColor
    public let panel: TBRGBColor
    public let zebra: TBRGBColor
    public let hover: TBRGBColor
    public let activeTab: TBRGBColor
    public let border: TBRGBColor
    public let text: TBRGBColor
    public let muted: TBRGBColor
    public let subtle: TBRGBColor
    public let brandEmerald: TBRGBColor

    public static let dark = TermBasePalette(
        rail: TBRGBColor(0x191919),
        toolbar: TBRGBColor(0x1D1D1D),
        canvas: TBRGBColor(0x1E1E1E),
        panel: TBRGBColor(0x222222),
        zebra: TBRGBColor(0x232323),
        hover: TBRGBColor(0x2A2A2A),
        activeTab: TBRGBColor(0x2D2D2D),
        border: TBRGBColor(0x333333),
        text: TBRGBColor(0xE5E5E5),
        muted: TBRGBColor(0x8E8E8E),
        subtle: TBRGBColor(0x555555),
        brandEmerald: TBRGBColor(0x22C55E)
    )

    public static let light = TermBasePalette(
        rail: TBRGBColor(0xEBEBEB),
        toolbar: TBRGBColor(0xF2F2F2),
        canvas: TBRGBColor(0xFFFFFF),
        panel: TBRGBColor(0xF5F5F5),
        zebra: TBRGBColor(0xF9F9F9),
        hover: TBRGBColor(0xE8E8E8),
        activeTab: TBRGBColor(0xFFFFFF),
        border: TBRGBColor(0xDCDCDC),
        text: TBRGBColor(0x1A1A1A),
        muted: TBRGBColor(0x737373),
        subtle: TBRGBColor(0xA3A3A3),
        brandEmerald: TBRGBColor(0x16A34A)
    )

    public static func forMode(_ mode: TermBaseThemeMode) -> TermBasePalette {
        mode == .dark ? .dark : .light
    }

    public var structuralSurfaces: [TBRGBColor] {
        [rail, toolbar, canvas, panel, zebra, hover, activeTab, border, text, muted, subtle]
    }
}

public enum EnvironmentTier: String, CaseIterable, Codable, Sendable {
    case `default`
    case local
    case staging
    case production

    public var ffiCode: UInt8 {
        switch self {
        case .default: return 0
        case .local: return 1
        case .staging: return 2
        case .production: return 3
        }
    }

    public var bannerHex: TBRGBColor {
        switch self {
        case .production: return TBRGBColor(0x7A0909)
        case .staging: return TBRGBColor(0x78350F)
        case .local: return TBRGBColor(0x134E2A)
        case .default: return TBRGBColor(0x1D1D1D)
        }
    }

    public var accentHex: TBRGBColor {
        switch self {
        case .production: return TBRGBColor(0xE5484D)
        case .staging: return TBRGBColor(0xD97706)
        case .local, .default: return TBRGBColor(0x22C55E)
        }
    }

    public var badgeTitle: String {
        switch self {
        case .production: return "PRODUCTION"
        case .staging: return "STAGING"
        case .local: return "LOCAL"
        case .default: return "DEFAULT"
        }
    }
}
