#if os(macOS)
import AppKit
import CTermBaseFFI
import SwiftUI
import TermBaseKit
import UniformTypeIdentifiers

// MARK: - Shared 2026 Pure-Neutral Chrome Primitives

struct TBOutlineButtonStyle: ButtonStyle {
    let palette: TermBasePalette

    func makeBody(configuration: Configuration) -> some View {
        TBOutlineButtonBody(configuration: configuration, palette: palette)
    }

    private struct TBOutlineButtonBody: View {
        let configuration: Configuration
        let palette: TermBasePalette
        @State private var isHovered = false

        var body: some View {
            configuration.label
                .font(.system(size: 12, weight: .medium))
                .lineLimit(1)
                .fixedSize(horizontal: true, vertical: false)
                .foregroundStyle(palette.text.swiftUIColor)
                .padding(.horizontal, 10)
                .padding(.vertical, 5)
                .background(
                    configuration.isPressed
                        ? palette.activeTab.swiftUIColor
                        : (isHovered ? palette.hover.swiftUIColor : palette.panel.swiftUIColor)
                )
                .overlay(
                    RoundedRectangle(cornerRadius: 7, style: .continuous)
                        .stroke(isHovered ? palette.subtle.swiftUIColor : palette.border.swiftUIColor, lineWidth: 1)
                )
                .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
                .onHover { isHovered = $0 }
                .focusEffectDisabled()
        }
    }
}

struct TBPrimaryEmeraldButtonStyle: ButtonStyle {
    var accent: Color = Color(red: 0x22 / 255.0, green: 0xC5 / 255.0, blue: 0x5E / 255.0)
    var foreground: Color = Color(red: 0x0D / 255.0, green: 0x0D / 255.0, blue: 0x0D / 255.0)

    func makeBody(configuration: Configuration) -> some View {
        TBPrimaryButtonBody(configuration: configuration, accent: accent, foreground: foreground)
    }

    private struct TBPrimaryButtonBody: View {
        let configuration: Configuration
        let accent: Color
        let foreground: Color
        @State private var isHovered = false

        var body: some View {
            configuration.label
                .font(.system(size: 12, weight: .semibold))
                .lineLimit(1)
                .fixedSize(horizontal: true, vertical: false)
                .foregroundStyle(foreground)
                .padding(.horizontal, 12)
                .padding(.vertical, 5.5)
                .background(accent.opacity(configuration.isPressed ? 0.80 : (isHovered ? 0.92 : 1.0)))
                .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
                .onHover { isHovered = $0 }
                .focusEffectDisabled()
        }
    }
}

struct TBModalCloseButton: View {
    let palette: TermBasePalette
    let action: () -> Void
    @State private var isHovered = false

    var body: some View {
        Button(action: action) {
            Image(systemName: "xmark")
                .font(.system(size: 10.5, weight: .semibold))
                .foregroundStyle(isHovered ? palette.text.swiftUIColor : palette.muted.swiftUIColor)
                .frame(width: 26, height: 26)
                .background(isHovered ? palette.hover.swiftUIColor : palette.toolbar.swiftUIColor.opacity(0.85))
                .overlay(Circle().stroke(palette.border.swiftUIColor.opacity(isHovered ? 0.95 : 0.6), lineWidth: 1))
                .clipShape(Circle())
        }
        .buttonStyle(.plain)
        .focusEffectDisabled()
        .keyboardShortcut(.cancelAction)
        .onHover { isHovered = $0 }
        .help("Close (Esc)")
    }
}

struct TBGoogleLogoMark: View {
    var size: CGFloat = 15

    var body: some View {
        Canvas { ctx, canvasSize in
            let s = min(canvasSize.width, canvasSize.height) / 24.0
            let ox = (canvasSize.width - 24 * s) / 2
            let oy = (canvasSize.height - 24 * s) / 2
            let cx = ox + 12 * s
            let cy = oy + 12 * s
            let radius = 8.4 * s
            let strokeW = 3.7 * s

            func arc(_ startDeg: Double, _ endDeg: Double, color: Color) {
                var p = Path()
                p.addArc(
                    center: CGPoint(x: cx, y: cy),
                    radius: radius,
                    startAngle: .degrees(startDeg),
                    endAngle: .degrees(endDeg),
                    clockwise: false
                )
                ctx.stroke(p, with: .color(color), style: StrokeStyle(lineWidth: strokeW, lineCap: .butt))
            }

            // Authentic 4-color Google "G" arcs + horizontal bar
            arc(-42, 42, color: Color(red: 0.259, green: 0.522, blue: 0.957))   // Blue
            arc(42, 152, color: Color(red: 0.204, green: 0.659, blue: 0.325))   // Green
            arc(152, 215, color: Color(red: 0.984, green: 0.737, blue: 0.020))  // Yellow
            arc(215, 318, color: Color(red: 0.918, green: 0.263, blue: 0.208))  // Red

            var bar = Path()
            bar.addRect(CGRect(x: cx, y: cy - strokeW * 0.48, width: radius + strokeW * 0.48, height: strokeW * 0.96))
            ctx.fill(bar, with: .color(Color(red: 0.259, green: 0.522, blue: 0.957)))
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }
}

struct TBTerminalAppMark: View {
    var size: CGFloat = 46

    var body: some View {
        ZStack {
            RoundedRectangle(cornerRadius: size * 0.26, style: .continuous)
                .fill(
                    LinearGradient(
                        colors: [Color(white: 0.16), Color(white: 0.10)],
                        startPoint: .topLeading,
                        endPoint: .bottomTrailing
                    )
                )
                .overlay(
                    RoundedRectangle(cornerRadius: size * 0.26, style: .continuous)
                        .stroke(Color(red: 0x22 / 255.0, green: 0xC5 / 255.0, blue: 0x5E / 255.0).opacity(0.45), lineWidth: 1.2)
                )
                .shadow(color: Color(red: 0x22 / 255.0, green: 0xC5 / 255.0, blue: 0x5E / 255.0).opacity(0.18), radius: 10, y: 3)
            HStack(spacing: size * 0.06) {
                Image(systemName: "chevron.right")
                    .font(.system(size: size * 0.34, weight: .bold))
                    .foregroundStyle(Color(red: 0x22 / 255.0, green: 0xC5 / 255.0, blue: 0x5E / 255.0))
                RoundedRectangle(cornerRadius: 1.5)
                    .fill(Color.white.opacity(0.9))
                    .frame(width: size * 0.22, height: size * 0.075)
                    .offset(y: size * 0.12)
            }
        }
        .frame(width: size, height: size)
    }
}

struct TBSelectMenu<MenuContent: View>: View {
    let title: String
    var icon: String? = nil
    let palette: TermBasePalette
    var width: CGFloat? = nil
    @ViewBuilder let menuContent: () -> MenuContent
    @State private var isHovered = false

    var body: some View {
        Menu {
            menuContent()
        } label: {
            HStack(spacing: 6) {
                if let icon {
                    Image(systemName: icon)
                        .font(.system(size: 11))
                        .foregroundStyle(palette.muted.swiftUIColor)
                }
                Text(title)
                    .font(.system(size: 12, weight: .medium))
                    .foregroundStyle(palette.text.swiftUIColor)
                    .lineLimit(1)
                Spacer(minLength: 4)
                Image(systemName: "chevron.up.chevron.down")
                    .font(.system(size: 9, weight: .semibold))
                    .foregroundStyle(palette.muted.swiftUIColor)
            }
            .padding(.horizontal, 10)
            .frame(height: 30)
            .frame(maxWidth: width == nil ? .infinity : width)
            .background(isHovered ? palette.hover.swiftUIColor : palette.canvas.swiftUIColor)
            .overlay(
                RoundedRectangle(cornerRadius: 7, style: .continuous)
                    .stroke(isHovered ? palette.subtle.swiftUIColor : palette.border.swiftUIColor, lineWidth: 1)
            )
            .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
        }
        .menuStyle(.borderlessButton)
        .menuIndicator(.hidden)
        .focusEffectDisabled()
        .frame(width: width)
        .onHover { isHovered = $0 }
    }
}

struct TBTextInputField: View {
    let placeholder: String
    @Binding var text: String
    var icon: String? = nil
    var isSecure: Bool = false
    var mono: Bool = false
    let palette: TermBasePalette
    var onSubmit: (() -> Void)? = nil
    @FocusState private var isFocused: Bool

    var body: some View {
        HStack(spacing: 8) {
            if let icon {
                Image(systemName: icon)
                    .font(.system(size: 11.5))
                    .foregroundStyle(isFocused ? palette.brandEmerald.swiftUIColor : palette.muted.swiftUIColor)
            }
            Group {
                if isSecure {
                    SecureField(placeholder, text: $text)
                } else {
                    TextField(placeholder, text: $text)
                }
            }
            .textFieldStyle(.plain)
            .font(.system(size: 12.5, design: mono ? .monospaced : .default))
            .foregroundStyle(palette.text.swiftUIColor)
            .focused($isFocused)
            .onSubmit { onSubmit?() }
        }
        .padding(.horizontal, 10)
        .frame(height: 34)
        .background(palette.canvas.swiftUIColor)
        .overlay(
            RoundedRectangle(cornerRadius: 8, style: .continuous)
                .stroke(
                    isFocused ? palette.brandEmerald.swiftUIColor.opacity(0.85) : palette.border.swiftUIColor,
                    lineWidth: isFocused ? 1.5 : 1
                )
        )
        .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
    }
}

struct TBVioletAiButtonStyle: ButtonStyle {
    let isDark: Bool
    var isActive: Bool = false

    func makeBody(configuration: Configuration) -> some View {
        let fg = isDark
            ? Color(red: 0xDD / 255.0, green: 0xD6 / 255.0, blue: 0xFE / 255.0)
            : Color(red: 0x5B / 255.0, green: 0x21 / 255.0, blue: 0xB6 / 255.0)
        let violet = Color(red: 0xA7 / 255.0, green: 0x8B / 255.0, blue: 0xFA / 255.0)
        let bgAlpha: Double = configuration.isPressed ? 0.28 : (isActive ? 0.24 : (isDark ? 0.14 : 0.09))
        let borderAlpha: Double = isActive ? 0.8 : (isDark ? 0.45 : 0.35)
        return configuration.label
            .font(.system(size: 11.5, weight: .semibold))
            .lineLimit(1)
            .fixedSize(horizontal: true, vertical: false)
            .foregroundStyle(fg)
            .frame(minWidth: 26, minHeight: 26)
            .background(violet.opacity(bgAlpha))
            .overlay(
                RoundedRectangle(cornerRadius: 6, style: .continuous)
                    .stroke(violet.opacity(borderAlpha), lineWidth: 1)
            )
            .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
            .focusEffectDisabled()
    }
}

/// Uniform tactile icon-only button for toolbars, titlebar chrome, and host cards (zero text clutter).
struct TBChromeIconButton: View {
    let systemImage: String
    let tooltip: String
    let palette: TermBasePalette
    var isActive: Bool = false
    var accent: Color? = nil
    var width: CGFloat = 28
    var height: CGFloat = 26
    var iconSize: CGFloat = 12
    let action: () -> Void

    @State private var isHovered = false

    var body: some View {
        let resolvedFg: Color = {
            if let accent {
                return accent
            }
            if isActive {
                return palette.brandEmerald.swiftUIColor
            }
            return isHovered ? palette.text.swiftUIColor : palette.muted.swiftUIColor
        }()
        Button(action: action) {
            Image(systemName: systemImage)
                .font(.system(size: iconSize, weight: isActive ? .semibold : .medium))
                .foregroundStyle(resolvedFg)
                .frame(width: width, height: height)
                .background(
                    isActive
                        ? palette.activeTab.swiftUIColor
                        : (isHovered ? palette.hover.swiftUIColor : palette.toolbar.swiftUIColor)
                )
                .overlay(
                    RoundedRectangle(cornerRadius: 6, style: .continuous)
                        .stroke(
                            isHovered || isActive ? palette.subtle.swiftUIColor.opacity(0.85) : palette.border.swiftUIColor,
                            lineWidth: 1
                        )
                )
                .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .focusEffectDisabled()
        .onHover { isHovered = $0 }
        .help(tooltip)
        .accessibilityLabel(tooltip)
    }
}

/// Compact emerald/accent icon-only primary action button (never wraps text).
struct TBAccentIconButton: View {
    let systemImage: String
    let tooltip: String
    var accent: Color = Color(red: 0x22 / 255.0, green: 0xC5 / 255.0, blue: 0x5E / 255.0)
    var foreground: Color = Color(red: 0x0D / 255.0, green: 0x0D / 255.0, blue: 0x0D / 255.0)
    var width: CGFloat = 30
    var height: CGFloat = 26
    var iconSize: CGFloat = 11.5
    let action: () -> Void

    @State private var isHovered = false

    var body: some View {
        Button(action: action) {
            Image(systemName: systemImage)
                .font(.system(size: iconSize, weight: .bold))
                .foregroundStyle(foreground)
                .frame(width: width, height: height)
                .background(accent.opacity(isHovered ? 0.90 : 1.0))
                .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .focusEffectDisabled()
        .onHover { isHovered = $0 }
        .help(tooltip)
        .accessibilityLabel(tooltip)
    }
}

/// Invisible AppKit hit region enabling native window dragging inside our frameless unified top bar.
private struct TBTitlebarDragRegion: NSViewRepresentable {
    final class DragView: NSView {
        override var mouseDownCanMoveWindow: Bool { true }
    }
    func makeNSView(context: Context) -> DragView { DragView() }
    func updateNSView(_ nsView: DragView, context: Context) {}
}

struct TBProtocolBadge: View {
    let proto: ConnectionProtocol
    var size: CGFloat = 24

    private var badgeColor: Color {
        let hex = proto.badgeColorHex
        return Color(
            red: Double((hex >> 16) & 0xFF) / 255.0,
            green: Double((hex >> 8) & 0xFF) / 255.0,
            blue: Double(hex & 0xFF) / 255.0
        )
    }

    var body: some View {
        ZStack {
            RoundedRectangle(cornerRadius: size * 0.24, style: .continuous)
                .fill(badgeColor)
                .frame(width: size, height: size)
            Text(proto.badgeCode)
                .font(.system(size: size * 0.43, weight: .bold, design: .monospaced))
                .foregroundStyle(.white)
        }
    }
}

private struct TBWorkspaceTabPill: View {
    let title: String
    let icon: String
    let isActive: Bool
    let accent: Color
    let closeable: Bool
    let palette: TermBasePalette
    let isDark: Bool
    let onSelect: () -> Void
    let onClose: (() -> Void)?

    @State private var isHovered = false

    var body: some View {
        HStack(spacing: 6) {
            Image(systemName: icon)
                .font(.system(size: 10.5, weight: isActive ? .semibold : .regular))
                .foregroundStyle(isActive ? accent : palette.muted.swiftUIColor.opacity(0.9))
            Text(title)
                .font(.system(size: 11.5, weight: isActive ? .semibold : .regular))
                .foregroundStyle(
                    isActive
                        ? (isDark ? Color.white : Color.black)
                        : (isHovered ? palette.text.swiftUIColor : palette.muted.swiftUIColor)
                )
                .lineLimit(1)
            if closeable, let onClose {
                Button(action: onClose) {
                    Image(systemName: "xmark")
                        .font(.system(size: 8.5, weight: .semibold))
                        .foregroundStyle(
                            isActive
                                ? palette.text.swiftUIColor.opacity(0.65)
                                : palette.muted.swiftUIColor.opacity(isHovered ? 0.9 : 0.5)
                        )
                        .frame(width: 14, height: 14)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .focusEffectDisabled()
                .help("Close Tab")
            }
        }
        .padding(.horizontal, 10)
        .frame(height: 26)
        .background(
            isActive
                ? (isDark ? palette.panel.swiftUIColor : Color.white)
                : (isHovered ? palette.hover.swiftUIColor : Color.clear)
        )
        .overlay(alignment: .bottom) {
            if isActive {
                Rectangle()
                    .fill(accent)
                    .frame(height: 2)
            }
        }
        .overlay(
            RoundedRectangle(cornerRadius: 7, style: .continuous)
                .stroke(isActive ? palette.border.swiftUIColor : Color.clear, lineWidth: 1)
        )
        .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
        .contentShape(Rectangle())
        .onHover { isHovered = $0 }
        .onTapGesture(perform: onSelect)
    }
}

private struct TBHostDropDelegate: DropDelegate {
    @Binding var isTargeted: Bool
    @Binding var isCopying: Bool
    let onDropHost: @MainActor (String, Bool) -> Void

    static func isControlHeld() -> Bool {
        CGEventSource.flagsState(.combinedSessionState).contains(.maskControl)
            || NSEvent.modifierFlags.contains(.control)
    }

    func validateDrop(info: DropInfo) -> Bool {
        info.hasItemsConforming(to: [.plainText])
    }

    func dropEntered(info: DropInfo) {
        isTargeted = true
        isCopying = Self.isControlHeld()
    }

    func dropUpdated(info: DropInfo) -> DropProposal? {
        let copying = Self.isControlHeld()
        if isCopying != copying { isCopying = copying }
        return DropProposal(operation: copying ? .copy : .move)
    }

    func dropExited(info: DropInfo) {
        isTargeted = false
        isCopying = false
    }

    func performDrop(info: DropInfo) -> Bool {
        let shouldCopy = Self.isControlHeld()
        isTargeted = false
        isCopying = false
        let providers = info.itemProviders(for: [.plainText])
        guard let provider = providers.first else { return false }
        let callback = onDropHost
        provider.loadItem(forTypeIdentifier: UTType.plainText.identifier, options: nil) { item, _ in
            let text: String?
            if let data = item as? Data {
                text = String(data: data, encoding: .utf8)
            } else if let str = item as? String {
                text = str
            } else if let nsStr = item as? NSString {
                text = nsStr as String
            } else {
                text = nil
            }
            guard let text, text.hasPrefix("termbase-host:") else { return }
            let hostId = String(text.dropFirst("termbase-host:".count))
            guard !hostId.isEmpty else { return }
            Task { @MainActor in
                callback(hostId, shouldCopy)
            }
        }
        return true
    }
}

private struct TBBreadcrumbDropTarget<Label: View>: View {
    let palette: TermBasePalette
    let onTap: () -> Void
    let onDropHost: @MainActor (String, Bool) -> Void
    @ViewBuilder let label: () -> Label

    @State private var isTargeted = false
    @State private var isCopying = false

    var body: some View {
        Button(action: onTap) {
            HStack(spacing: 4) {
                label()
                if isTargeted {
                    Text(isCopying ? "+ Copy" : "Move")
                        .font(.system(size: 9.5, weight: .bold))
                        .foregroundStyle(palette.brandEmerald.swiftUIColor)
                }
            }
            .padding(.horizontal, isTargeted ? 6 : 2)
            .padding(.vertical, 2)
            .background(
                RoundedRectangle(cornerRadius: 5, style: .continuous)
                    .fill(isTargeted ? palette.brandEmerald.swiftUIColor.opacity(0.16) : Color.clear)
            )
            .overlay(
                RoundedRectangle(cornerRadius: 5, style: .continuous)
                    .stroke(isTargeted ? palette.brandEmerald.swiftUIColor : Color.clear, lineWidth: 1)
            )
        }
        .buttonStyle(.plain)
        .focusEffectDisabled()
        .onDrop(
            of: [.plainText],
            delegate: TBHostDropDelegate(
                isTargeted: $isTargeted,
                isCopying: $isCopying,
                onDropHost: onDropHost
            )
        )
    }
}

private struct TBGroupCard: View {
    let group: SavedGroup
    let hostCount: Int
    let subgroupCount: Int
    let palette: TermBasePalette
    let onOpen: () -> Void
    let onNewHost: () -> Void
    let onNewSubgroup: () -> Void
    let onEdit: () -> Void
    let onDelete: () -> Void
    let onDropHost: @MainActor (String, Bool) -> Void

    @State private var isHovered = false
    @State private var isDropTargeted = false
    @State private var isDropCopying = false

    private var accentColor: Color {
        group.environment?.accentHex.swiftUIColor ?? palette.brandEmerald.swiftUIColor
    }

    var body: some View {
        HStack(spacing: 12) {
            ZStack {
                RoundedRectangle(cornerRadius: 9, style: .continuous)
                    .fill(accentColor.opacity(isDropTargeted ? 0.30 : (isHovered ? 0.22 : 0.14)))
                    .frame(width: 38, height: 38)
                Image(systemName: isDropTargeted ? (isDropCopying ? "plus.rectangle.on.folder.fill" : "folder.fill.badge.plus") : "folder.fill")
                    .font(.system(size: 16, weight: .semibold))
                    .foregroundStyle(isDropTargeted ? palette.brandEmerald.swiftUIColor : accentColor)
            }

            VStack(alignment: .leading, spacing: 3) {
                HStack(alignment: .top, spacing: 6) {
                    Text(group.name)
                        .font(.system(size: 13.5, weight: .semibold))
                        .foregroundStyle(palette.text.swiftUIColor)
                        .fixedSize(horizontal: false, vertical: true)
                    if let env = group.environment, env != .default {
                        Circle()
                            .fill(env.accentHex.swiftUIColor)
                            .frame(width: 6, height: 6)
                            .padding(.top, 5)
                    }
                }
                Text(isDropTargeted ? (isDropCopying ? "Release to duplicate here (Ctrl)" : "Release to move here (hold Ctrl to duplicate)") : subtitleText)
                    .font(.system(size: 11.5))
                    .foregroundStyle(isDropTargeted ? palette.brandEmerald.swiftUIColor : palette.muted.swiftUIColor)
                    .fixedSize(horizontal: false, vertical: true)
            }

            Spacer(minLength: 4)

            if isDropTargeted {
                HStack(spacing: 4) {
                    Image(systemName: isDropCopying ? "doc.on.doc.fill" : "arrow.down.to.line")
                        .font(.system(size: 10, weight: .bold))
                    Text(isDropCopying ? "Duplicate" : "Move")
                        .font(.system(size: 10, weight: .bold))
                }
                .foregroundStyle(palette.brandEmerald.swiftUIColor)
                .padding(.horizontal, 8)
                .padding(.vertical, 3)
                .background(palette.brandEmerald.swiftUIColor.opacity(0.16))
                .clipShape(Capsule())
            } else if isHovered {
                HStack(spacing: 4) {
                    TBChromeIconButton(
                        systemImage: "slider.horizontal.3",
                        tooltip: "Edit Group Settings",
                        palette: palette,
                        width: 24,
                        height: 22,
                        iconSize: 10.5,
                        action: onEdit
                    )
                    TBChromeIconButton(
                        systemImage: "trash",
                        tooltip: "Delete Group",
                        palette: palette,
                        accent: EnvironmentTier.production.accentHex.swiftUIColor,
                        width: 24,
                        height: 22,
                        iconSize: 10.5,
                        action: onDelete
                    )
                }
            } else {
                Image(systemName: "chevron.right")
                    .font(.system(size: 10.5, weight: .semibold))
                    .foregroundStyle(palette.subtle.swiftUIColor)
            }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 12)
        .background(
            isDropTargeted
                ? palette.brandEmerald.swiftUIColor.opacity(0.10)
                : (isHovered ? palette.hover.swiftUIColor : palette.panel.swiftUIColor)
        )
        .overlay(
            RoundedRectangle(cornerRadius: 11, style: .continuous)
                .stroke(
                    isDropTargeted
                        ? palette.brandEmerald.swiftUIColor
                        : (isHovered ? palette.subtle.swiftUIColor : palette.border.swiftUIColor),
                    lineWidth: isDropTargeted ? 2 : 1
                )
        )
        .clipShape(RoundedRectangle(cornerRadius: 11, style: .continuous))
        .contentShape(Rectangle())
        .onHover { isHovered = $0 }
        .onTapGesture(perform: onOpen)
        .onDrop(
            of: [.plainText],
            delegate: TBHostDropDelegate(
                isTargeted: $isDropTargeted,
                isCopying: $isDropCopying,
                onDropHost: onDropHost
            )
        )
        .contextMenu {
            Button("Open Folder") { onOpen() }
            Button("New Connection in Folder…") { onNewHost() }
            Button("New Subfolder…") { onNewSubgroup() }
            Button("Edit Folder…") { onEdit() }
            Divider()
            Button("Delete Folder", role: .destructive) { onDelete() }
        }
    }

    private var subtitleText: String {
        let hostWord = hostCount == 1 ? "1 host" : "\(hostCount) hosts"
        if subgroupCount > 0 {
            let subWord = subgroupCount == 1 ? "1 group" : "\(subgroupCount) groups"
            return "\(hostWord) · \(subWord)"
        }
        return hostWord
    }
}

private struct TBHostGridCard: View {
    let host: SavedHost
    let groupLabel: String?
    let allGroups: [SavedGroup]
    let isSelected: Bool
    let isConnected: Bool
    let palette: TermBasePalette
    let onSelect: () -> Void
    let onDetails: () -> Void
    let onConnect: () -> Void
    let onSftp: () -> Void
    let onEdit: () -> Void
    let onDuplicate: () -> Void
    let onMoveToGroup: (String?) -> Void
    let onDuplicateToGroup: (String?) -> Void
    let onDelete: () -> Void

    @State private var isHovered = false

    private var portSuffix: String {
        host.port > 0 ? ":\(String(host.port))" : ""
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 11) {
            // Top Row: Protocol Badge + Full Un-truncated Name & Endpoint + Top-aligned Environment Pill
            HStack(alignment: .top, spacing: 10) {
                ZStack(alignment: .bottomTrailing) {
                    TBProtocolBadge(proto: host.protocolKind, size: 34)
                    if isConnected {
                        Circle()
                            .fill(palette.brandEmerald.swiftUIColor)
                            .frame(width: 9, height: 9)
                            .overlay(Circle().stroke(palette.panel.swiftUIColor, lineWidth: 1.5))
                            .offset(x: 2, y: 2)
                    }
                }

                VStack(alignment: .leading, spacing: 3) {
                    Text(host.label)
                        .font(.system(size: 13.5, weight: .semibold))
                        .foregroundStyle(palette.text.swiftUIColor)
                        .fixedSize(horizontal: false, vertical: true)
                        .multilineTextAlignment(.leading)
                    Text("\(host.username.isEmpty ? NSUserName() : host.username)@\(host.address)\(portSuffix)")
                        .font(.system(size: 11, design: .monospaced))
                        .foregroundStyle(palette.muted.swiftUIColor)
                        .fixedSize(horizontal: false, vertical: true)
                        .multilineTextAlignment(.leading)
                }
                .layoutPriority(1)

                Spacer(minLength: 6)

                HStack(spacing: 4) {
                    Circle()
                        .fill(host.environment.accentHex.swiftUIColor)
                        .frame(width: 5.5, height: 5.5)
                    Text(host.environment.badgeTitle)
                        .font(.system(size: 8.5, weight: .bold, design: .monospaced))
                        .lineLimit(1)
                        .foregroundStyle(host.environment == .default ? palette.muted.swiftUIColor : host.environment.accentHex.swiftUIColor)
                }
                .fixedSize()
                .padding(.horizontal, 6)
                .padding(.vertical, 2)
                .background(
                    host.environment == .default
                        ? palette.toolbar.swiftUIColor
                        : host.environment.accentHex.swiftUIColor.opacity(0.14)
                )
                .overlay(
                    Capsule().stroke(
                        host.environment == .default
                            ? palette.border.swiftUIColor
                            : host.environment.accentHex.swiftUIColor.opacity(0.32),
                        lineWidth: 1
                    )
                )
                .clipShape(Capsule())
            }

            Rectangle().fill(palette.border.swiftUIColor.opacity(0.65)).frame(height: 1)

            // Bottom Row: Protocol / Group Metadata + Explicit Connect / Details / Edit / Duplicate / Delete Actions
            HStack(spacing: 6) {
                HStack(spacing: 4) {
                    Text(host.protocolKind.rawValue)
                        .font(.system(size: 10, weight: .semibold, design: .monospaced))
                        .foregroundStyle(palette.subtle.swiftUIColor)
                        .fixedSize()
                    Text("·")
                        .foregroundStyle(palette.subtle.swiftUIColor)
                    Text(groupLabel ?? host.jumpSummary)
                        .font(.system(size: 10.5))
                        .foregroundStyle(palette.muted.swiftUIColor)
                        .fixedSize(horizontal: false, vertical: true)
                }
                .layoutPriority(0)

                Spacer(minLength: 4)

                HStack(spacing: 4) {
                    TBChromeIconButton(
                        systemImage: "info.circle",
                        tooltip: "View Host Details",
                        palette: palette,
                        width: 26,
                        height: 26,
                        iconSize: 11,
                        action: onDetails
                    )

                    TBChromeIconButton(
                        systemImage: "slider.horizontal.3",
                        tooltip: "Edit Host Settings",
                        palette: palette,
                        width: 26,
                        height: 26,
                        iconSize: 11,
                        action: onEdit
                    )

                    TBChromeIconButton(
                        systemImage: "doc.on.doc",
                        tooltip: "Duplicate Connection",
                        palette: palette,
                        width: 26,
                        height: 26,
                        iconSize: 10.5,
                        action: onDuplicate
                    )

                    if host.protocolKind == .ssh {
                        TBChromeIconButton(
                            systemImage: "folder",
                            tooltip: "Open Dual-Pane SFTP Browser",
                            palette: palette,
                            width: 26,
                            height: 26,
                            iconSize: 10.5,
                            action: onSftp
                        )
                    }

                    TBChromeIconButton(
                        systemImage: "trash",
                        tooltip: "Delete Connection",
                        palette: palette,
                        accent: EnvironmentTier.production.accentHex.swiftUIColor,
                        width: 26,
                        height: 26,
                        iconSize: 10.5,
                        action: onDelete
                    )

                    TBAccentIconButton(
                        systemImage: isConnected ? "arrow.up.right" : "play.fill",
                        tooltip: isConnected ? "Focus Active Session (\(host.label))" : "Connect to \(host.label)",
                        accent: host.environment == .production
                            ? host.environment.accentHex.swiftUIColor
                            : palette.brandEmerald.swiftUIColor,
                        foreground: (host.environment == .production || palette.brandEmerald.g < 0xB0) ? .white : Color(red: 0x0D / 255.0, green: 0x0D / 255.0, blue: 0x0D / 255.0),
                        width: 28,
                        height: 26,
                        iconSize: 10.5,
                        action: onConnect
                    )
                }
                .fixedSize()
            }
        }
        .padding(14)
        .background(isSelected ? palette.activeTab.swiftUIColor : (isHovered ? palette.hover.swiftUIColor : palette.panel.swiftUIColor))
        .overlay(
            RoundedRectangle(cornerRadius: 11, style: .continuous)
                .stroke(
                    isSelected
                        ? palette.brandEmerald.swiftUIColor
                        : (isConnected
                            ? palette.brandEmerald.swiftUIColor.opacity(0.42)
                            : (isHovered ? palette.subtle.swiftUIColor : palette.border.swiftUIColor)),
                    lineWidth: isSelected ? 1.5 : 1
                )
        )
        .clipShape(RoundedRectangle(cornerRadius: 11, style: .continuous))
        .contentShape(Rectangle())
        .onHover { isHovered = $0 }
        .onTapGesture(perform: onSelect)
        .onDrag {
            NSItemProvider(object: "termbase-host:\(host.id)" as NSString)
        }
        .contextMenu {
            Button("Connect") { onConnect() }
            Button("View Details…") { onDetails() }
            if host.protocolKind == .ssh {
                Button("Open SFTP Browser") { onSftp() }
            }
            Button("Edit Connection…") { onEdit() }
            Button("Duplicate Connection") { onDuplicate() }
            Menu("Move to Folder") {
                Button("All Hosts (Top Level)") { onMoveToGroup(nil) }
                if !allGroups.isEmpty {
                    Divider()
                    ForEach(allGroups.sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending }) { grp in
                        Button(grp.name) { onMoveToGroup(grp.id) }
                    }
                }
            }
            Menu("Duplicate into Folder") {
                Button("All Hosts (Top Level)") { onDuplicateToGroup(nil) }
                if !allGroups.isEmpty {
                    Divider()
                    ForEach(allGroups.sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending }) { grp in
                        Button(grp.name) { onDuplicateToGroup(grp.id) }
                    }
                }
            }
            Divider()
            Button("Delete Connection", role: .destructive) { onDelete() }
        }
    }
}

private struct TBHostDirectoryCard: View {
    let host: SavedHost
    let groupLabel: String
    let allGroups: [SavedGroup]
    let isSelected: Bool
    let isConnected: Bool
    let palette: TermBasePalette
    let onSelect: () -> Void
    let onDetails: () -> Void
    let onConnect: () -> Void
    let onSftp: () -> Void
    let onEdit: () -> Void
    let onDuplicate: () -> Void
    let onMoveToGroup: (String?) -> Void
    let onDuplicateToGroup: (String?) -> Void
    let onDelete: () -> Void

    @State private var isHovered = false

    var body: some View {
        HStack(spacing: 12) {
            ZStack(alignment: .bottomTrailing) {
                TBProtocolBadge(proto: host.protocolKind, size: 32)
                if isConnected {
                    Circle()
                        .fill(palette.brandEmerald.swiftUIColor)
                        .frame(width: 9, height: 9)
                        .overlay(Circle().stroke(palette.panel.swiftUIColor, lineWidth: 1.5))
                        .offset(x: 2, y: 2)
                }
            }

            VStack(alignment: .leading, spacing: 3) {
                HStack(alignment: .top, spacing: 6) {
                    Text(host.label)
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundStyle(palette.text.swiftUIColor)
                        .fixedSize(horizontal: false, vertical: true)
                    if !groupLabel.isEmpty {
                        Text(groupLabel)
                            .font(.system(size: 10, weight: .medium))
                            .foregroundStyle(palette.muted.swiftUIColor)
                            .padding(.horizontal, 6)
                            .padding(.vertical, 1.5)
                            .background(palette.toolbar.swiftUIColor)
                            .overlay(Capsule().stroke(palette.border.swiftUIColor, lineWidth: 0.75))
                            .clipShape(Capsule())
                            .fixedSize()
                    }
                }
                Text("\(host.username.isEmpty ? NSUserName() : host.username)@\(host.address)\(host.port > 0 ? ":\(String(host.port))" : "") · \(host.jumpSummary)")
                    .font(.system(size: 11.5, design: .monospaced))
                    .foregroundStyle(palette.muted.swiftUIColor)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .layoutPriority(1)

            Spacer(minLength: 10)

            HStack(spacing: 5) {
                HStack(spacing: 4) {
                    Circle()
                        .fill(host.environment.accentHex.swiftUIColor)
                        .frame(width: 6, height: 6)
                    Text(host.environment.badgeTitle)
                        .font(.system(size: 9.5, weight: .bold, design: .monospaced))
                        .foregroundStyle(host.environment == .default ? palette.muted.swiftUIColor : host.environment.accentHex.swiftUIColor)
                }
                .padding(.horizontal, 7)
                .padding(.vertical, 3)
                .background(
                    host.environment == .default
                        ? palette.toolbar.swiftUIColor
                        : host.environment.accentHex.swiftUIColor.opacity(0.14)
                )
                .overlay(
                    Capsule().stroke(
                        host.environment == .default
                            ? palette.border.swiftUIColor
                            : host.environment.accentHex.swiftUIColor.opacity(0.35),
                        lineWidth: 1
                    )
                )
                .clipShape(Capsule())
                .fixedSize()

                TBChromeIconButton(
                    systemImage: "info.circle",
                    tooltip: "View Host Details",
                    palette: palette,
                    width: 28,
                    height: 26,
                    iconSize: 11.5,
                    action: onDetails
                )

                TBChromeIconButton(
                    systemImage: "slider.horizontal.3",
                    tooltip: "Edit Host Settings",
                    palette: palette,
                    width: 28,
                    height: 26,
                    iconSize: 11,
                    action: onEdit
                )

                TBChromeIconButton(
                    systemImage: "doc.on.doc",
                    tooltip: "Duplicate Connection",
                    palette: palette,
                    width: 28,
                    height: 26,
                    iconSize: 11,
                    action: onDuplicate
                )

                if host.protocolKind == .ssh {
                    TBChromeIconButton(
                        systemImage: "folder",
                        tooltip: "Open Dual-Pane SFTP Browser",
                        palette: palette,
                        width: 28,
                        height: 26,
                        iconSize: 11,
                        action: onSftp
                    )
                }

                TBChromeIconButton(
                    systemImage: "trash",
                    tooltip: "Delete Connection",
                    palette: palette,
                    accent: EnvironmentTier.production.accentHex.swiftUIColor,
                    width: 28,
                    height: 26,
                    iconSize: 11,
                    action: onDelete
                )

                TBAccentIconButton(
                    systemImage: isConnected ? "arrow.up.right" : "play.fill",
                    tooltip: isConnected ? "Focus Active Session (\(host.label))" : "Connect to \(host.label)",
                    accent: host.environment == .production
                        ? host.environment.accentHex.swiftUIColor
                        : palette.brandEmerald.swiftUIColor,
                    foreground: (host.environment == .production || palette.brandEmerald.g < 0xB0) ? .white : Color(red: 0x0D / 255.0, green: 0x0D / 255.0, blue: 0x0D / 255.0),
                    width: 30,
                    height: 26,
                    iconSize: 10.5,
                    action: onConnect
                )
            }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 10)
        .background(isSelected ? palette.activeTab.swiftUIColor : (isHovered ? palette.hover.swiftUIColor : palette.panel.swiftUIColor))
        .overlay(
            RoundedRectangle(cornerRadius: 9, style: .continuous)
                .stroke(isSelected ? palette.brandEmerald.swiftUIColor : (isHovered ? palette.subtle.swiftUIColor : palette.border.swiftUIColor), lineWidth: isSelected ? 1.5 : 1)
        )
        .clipShape(RoundedRectangle(cornerRadius: 9, style: .continuous))
        .contentShape(Rectangle())
        .onHover { isHovered = $0 }
        .onTapGesture(perform: onSelect)
        .onDrag {
            NSItemProvider(object: "termbase-host:\(host.id)" as NSString)
        }
        .contextMenu {
            Button("Connect") { onConnect() }
            Button("View Details…") { onDetails() }
            if host.protocolKind == .ssh {
                Button("Open SFTP Browser") { onSftp() }
            }
            Button("Edit Connection…") { onEdit() }
            Button("Duplicate Connection") { onDuplicate() }
            Menu("Move to Folder") {
                Button("All Hosts (Top Level)") { onMoveToGroup(nil) }
                if !allGroups.isEmpty {
                    Divider()
                    ForEach(allGroups.sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending }) { grp in
                        Button(grp.name) { onMoveToGroup(grp.id) }
                    }
                }
            }
            Menu("Duplicate into Folder") {
                Button("All Hosts (Top Level)") { onDuplicateToGroup(nil) }
                if !allGroups.isEmpty {
                    Divider()
                    ForEach(allGroups.sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending }) { grp in
                        Button(grp.name) { onDuplicateToGroup(grp.id) }
                    }
                }
            }
            Divider()
            Button("Delete Connection", role: .destructive) { onDelete() }
        }
    }
}

private struct TBSidebarHostRow: View {
    let host: SavedHost
    let isSelected: Bool
    let isConnected: Bool
    let palette: TermBasePalette
    let onSelect: () -> Void
    let onConnect: () -> Void
    let onDetails: () -> Void
    let onEdit: () -> Void
    let onDuplicate: () -> Void
    let onDelete: () -> Void

    @State private var isHovered = false

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(alignment: .top, spacing: 6) {
                Circle()
                    .fill(isConnected ? palette.brandEmerald.swiftUIColor : host.environment.accentHex.swiftUIColor.opacity(0.65))
                    .frame(width: 6, height: 6)
                    .padding(.top, 5)
                Text(host.label)
                    .font(.system(size: 11.5, weight: (isSelected || isConnected) ? .semibold : .regular))
                    .foregroundStyle((isSelected || isConnected) ? palette.text.swiftUIColor : palette.muted.swiftUIColor)
                    .fixedSize(horizontal: false, vertical: true)
                    .multilineTextAlignment(.leading)
                Spacer(minLength: 2)
                if !(isHovered || isSelected) {
                    Text(host.protocolKind.badgeCode)
                        .font(.system(size: 9, weight: .bold, design: .monospaced))
                        .foregroundStyle(palette.subtle.swiftUIColor)
                        .padding(.top, 2)
                }
            }
            if isHovered || isSelected {
                HStack(spacing: 4) {
                    Spacer(minLength: 0)
                    Button(action: onDetails) {
                        Image(systemName: "info.circle")
                            .font(.system(size: 10.5))
                            .foregroundStyle(palette.muted.swiftUIColor)
                            .frame(width: 20, height: 18)
                    }
                    .buttonStyle(.plain)
                    .focusEffectDisabled()
                    .help("View Details")

                    Button(action: onEdit) {
                        Image(systemName: "slider.horizontal.3")
                            .font(.system(size: 10))
                            .foregroundStyle(palette.muted.swiftUIColor)
                            .frame(width: 20, height: 18)
                    }
                    .buttonStyle(.plain)
                    .focusEffectDisabled()
                    .help("Edit Connection")

                    Button(action: onDelete) {
                        Image(systemName: "trash")
                            .font(.system(size: 10))
                            .foregroundStyle(EnvironmentTier.production.accentHex.swiftUIColor)
                            .frame(width: 20, height: 18)
                    }
                    .buttonStyle(.plain)
                    .focusEffectDisabled()
                    .help("Delete Connection")

                    Button(action: onConnect) {
                        Image(systemName: isConnected ? "arrow.up.right" : "play.fill")
                            .font(.system(size: 9.5, weight: .bold))
                            .foregroundStyle(Color(red: 0x0D / 255.0, green: 0x0D / 255.0, blue: 0x0D / 255.0))
                            .frame(width: 22, height: 18)
                            .background(palette.brandEmerald.swiftUIColor)
                            .clipShape(RoundedRectangle(cornerRadius: 4, style: .continuous))
                    }
                    .buttonStyle(.plain)
                    .focusEffectDisabled()
                    .help(isConnected ? "Focus Active Session" : "Connect to \(host.label)")
                }
            }
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 5)
        .background(
            RoundedRectangle(cornerRadius: 5, style: .continuous)
                .fill(isSelected ? palette.activeTab.swiftUIColor : (isHovered ? palette.hover.swiftUIColor.opacity(0.75) : Color.clear))
        )
        .contentShape(Rectangle())
        .onHover { isHovered = $0 }
        .onTapGesture(perform: onSelect)
        .contextMenu {
            Button("Connect") { onConnect() }
            Button("View Details…") { onDetails() }
            Button("Edit Connection…") { onEdit() }
            Button("Duplicate Connection") { onDuplicate() }
            Divider()
            Button("Delete Connection", role: .destructive) { onDelete() }
        }
    }
}

// MARK: - App Delegate & Entrypoint

@MainActor
final class TermBaseAppDelegate: NSObject, NSApplicationDelegate {
    static weak var shared: TermBaseAppDelegate?
    weak var state: TermBaseAppState?

    override init() {
        super.init()
        Self.shared = self
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        Self.shared = self
        let args = CommandLine.arguments
        if let snapIdx = args.firstIndex(of: "--render-snapshots"), snapIdx + 1 < args.count {
            let outDir = args[snapIdx + 1]
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.1) {
                TermBaseMacApp.renderVerificationSnapshots(to: outDir)
            }
        }
    }

    @MainActor
    func quitApplication(force: Bool = false) {
        guard force else {
            NSApp.terminate(nil)
            return
        }
        state?.isInstallingUpdate = true
        state?.dismissAllModals()
        state?.teardownAllRuntimeResources()
        if NSApp.modalWindow != nil {
            NSApp.abortModal()
        }
        for window in NSApp.windows {
            for sheet in window.sheets {
                window.endSheet(sheet, returnCode: .cancel)
                sheet.orderOut(nil)
            }
            if let attached = window.attachedSheet {
                window.endSheet(attached, returnCode: .cancel)
                attached.orderOut(nil)
            }
        }
        DispatchQueue.main.async {
            for window in NSApp.windows {
                for sheet in window.sheets {
                    window.endSheet(sheet, returnCode: .cancel)
                    sheet.orderOut(nil)
                }
                if let attached = window.attachedSheet {
                    window.endSheet(attached, returnCode: .cancel)
                    attached.orderOut(nil)
                }
                window.orderOut(nil)
            }
            NSApp.terminate(nil)
            // Guarantee exit during OTA swap even if AppKit defers termination on a dismissing SwiftUI sheet.
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.8) {
                Darwin.exit(0)
            }
        }
    }

    func application(_ application: NSApplication, open urls: [URL]) {
        for url in urls where url.scheme == "app.termbase" || url.scheme == "termbase" {
            Task { @MainActor in
                state?.completeOAuthCallback(url: url)
            }
        }
    }

    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        if !flag {
            for w in sender.windows { w.makeKeyAndOrderFront(nil) }
        }
        return true
    }

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        guard let state else { return .terminateNow }
        if state.isInstallingUpdate {
            return .terminateNow
        }
        if state.hasActiveRemoteSessions {
            let alert = NSAlert()
            alert.messageText = "Close Active Remote Sessions & Tunnels?"
            alert.informativeText = "Post-disconnect teardown hooks and active SSH tunnels will close cleanly."
            alert.addButton(withTitle: "Disconnect & Quit")
            alert.addButton(withTitle: "Cancel")
            if alert.runModal() == .alertSecondButtonReturn {
                return .terminateCancel
            }
        }
        state.teardownAllRuntimeResources()
        return .terminateNow
    }
}

private struct TBWindowCloseGuard: NSViewRepresentable {
    let state: TermBaseAppState

    func makeCoordinator() -> Coordinator {
        Coordinator(state: state)
    }

    func makeNSView(context: Context) -> NSView {
        let view = NSView()
        DispatchQueue.main.async {
            Self.configureWindow(view.window, coordinator: context.coordinator)
        }
        return view
    }

    func updateNSView(_ nsView: NSView, context: Context) {
        context.coordinator.state = state
        DispatchQueue.main.async {
            Self.configureWindow(nsView.window, coordinator: context.coordinator)
        }
    }

    @MainActor
    private static func configureWindow(_ window: NSWindow?, coordinator: Coordinator) {
        guard let window else { return }
        if !window.styleMask.contains(.fullSizeContentView) {
            window.styleMask.insert(.fullSizeContentView)
        }
        window.titleVisibility = .hidden
        window.titlebarAppearsTransparent = true
        window.isMovableByWindowBackground = false
        if window.delegate !== coordinator {
            coordinator.previousDelegate = window.delegate
            window.delegate = coordinator
        }
    }

    final class Coordinator: NSObject, NSWindowDelegate {
        var state: TermBaseAppState
        weak var previousDelegate: NSWindowDelegate?

        init(state: TermBaseAppState) {
            self.state = state
        }

        func windowShouldClose(_ sender: NSWindow) -> Bool {
            if state.isInstallingUpdate {
                return true
            }
            if state.hasActiveRemoteSessions {
                let alert = NSAlert()
                alert.messageText = "Close TermBase Window?"
                alert.informativeText = "Active remote sessions, tunnels, and post-disconnect hooks will close cleanly."
                alert.addButton(withTitle: "Close Window")
                alert.addButton(withTitle: "Cancel")
                if alert.runModal() == .alertSecondButtonReturn {
                    return false
                }
            }
            state.teardownAllRuntimeResources()
            return previousDelegate?.windowShouldClose?(sender) ?? true
        }
    }
}

@main
struct TermBaseMacApp: App {
    @NSApplicationDelegateAdaptor(TermBaseAppDelegate.self) private var delegate
    @State private var appState = TermBaseAppState()

    var body: some Scene {
        WindowGroup("TermBase") {
            MacWorkspaceRootView(state: appState)
                .frame(minWidth: 1120, minHeight: 700)
                .onAppear {
                    delegate.state = appState
                    if CommandLine.arguments.contains("--render-snapshots") {
                        return
                    }
                    appState.refreshAuthProviders()
                    if appState.accessToken != nil {
                        appState.refreshCloudAccount()
                    }
                    Task {
                        while !Task.isCancelled {
                            try? await Task.sleep(for: .seconds(60))
                            if appState.isSignedIn && !appState.syncSessionExpired && !appState.cloudLoading {
                                appState.refreshCloudAccount()
                            }
                        }
                    }
                    if appState.autoCheckUpdates {
                        Task {
                            try? await Task.sleep(for: .seconds(1.2))
                            await appState.checkForUpdatesAsync(silent: true)
                        }
                    }
                }
        }
        .windowStyle(.hiddenTitleBar)
        .commands {
            CommandGroup(after: .appInfo) {
                Button("Check for Updates…") {
                    appState.updateSheetVisible = true
                    Task { await appState.checkForUpdatesAsync(silent: false) }
                }
            }
            CommandMenu("TermBase") {
                Button("Toggle Side Panel") { appState.sidebarVisible.toggle() }
                    .keyboardShortcut("b", modifiers: .command)
                Button("New Local Shell") { appState.openLocalShellTab() }
                    .keyboardShortcut("t", modifiers: .command)
                Button("New Host Connection…") {
                    appState.editingHost = nil
                    appState.newHostSheetVisible = true
                }
                .keyboardShortcut("n", modifiers: .command)
                Button("Import Connections…") {
                    appState.importSheetVisible = true
                }
                .keyboardShortcut("i", modifiers: [.command, .shift])
                Divider()
                Button("Command Palette") { appState.commandPaletteVisible.toggle() }
                    .keyboardShortcut("k", modifiers: .command)
                Button("Inline AI Shell Composer") { appState.aiComposerVisible.toggle() }
                    .keyboardShortcut("k", modifiers: [.command, .shift])
                Button("AI Agents & MCP Server…") { appState.mcpSheetVisible = true }
                Button("Split Active Terminal") { appState.toggleSplitOnActiveTab() }
                    .keyboardShortcut("d", modifiers: .command)
                Button("Vaults Launcher") { appState.activeTabID = "vaults" }
                    .keyboardShortcut("1", modifiers: .command)
                Divider()
                Button("Account, Orgs & Sync…") { appState.accountModalVisible = true }
                    .keyboardShortcut(",", modifiers: .command)
                Button("Close Active Tab") { appState.closeActiveTab() }
                    .keyboardShortcut("w", modifiers: .command)
            }
        }
    }

    @MainActor
    static func renderVerificationSnapshots(to directoryPath: String) {
        let outDir = URL(fileURLWithPath: directoryPath, isDirectory: true)
        try? FileManager.default.createDirectory(at: outDir, withIntermediateDirectories: true)

        let tmpVault = outDir.appendingPathComponent("_snapshot_vault.json").path
        let demoState = TermBaseAppState(vaultPath: tmpVault)
        demoState.groups = [
            SavedGroup(id: "grp-prod", name: "Production Cluster", environment: .production),
            SavedGroup(id: "grp-office", name: "Office Workstations", environment: .local),
        ]
        demoState.hosts = [
            SavedHost(id: "local-shell", label: "Local Shell", username: NSUserName(), address: "localhost", port: 0, protocolKind: .localPty, environment: .local, safeMode: .off, groupName: "Local", jumpSummary: "Unix openpty"),
            SavedHost(id: "orbit-rdp", label: "Orbit", username: "mhdnashath@hotmail.com", address: "124.195.201.14", port: 58422, protocolKind: .rdp, environment: .local, safeMode: .off, groupName: "General", jumpSummary: "Direct", rdpConfig: RdpHostConfig()),
            SavedHost(id: "api-prod", label: "api-prod-01", username: "deploy", address: "10.0.14.22", port: 22, protocolKind: .ssh, environment: .production, safeMode: .guarded, groupName: "General", jumpSummary: "via bastion-sg"),
        ]
        demoState.account = CloudAccountInfo(id: "u1", email: "masigning@gmail.com", displayName: "Mohamed Nashath")
        demoState.accessToken = "snapshot"
        demoState.updateStatus = .upToDate(version: "0.1.0", build: 7)

        func capture(mode: TermBaseThemeMode, filename: String) {
            demoState.themeMode = mode
            let size = CGSize(width: 1280, height: 780)
            let rootView = MacWorkspaceRootView(state: demoState)
                .frame(width: size.width, height: size.height)
                .preferredColorScheme(mode == .dark ? .dark : .light)
            let hosting = NSHostingView(rootView: rootView)
            hosting.frame = CGRect(origin: .zero, size: size)
            let win = NSWindow(
                contentRect: CGRect(origin: CGPoint(x: -4000, y: -4000), size: size),
                styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
                backing: .buffered,
                defer: false
            )
            win.titleVisibility = .hidden
            win.titlebarAppearsTransparent = true
            win.isMovableByWindowBackground = false
            win.contentView = hosting
            win.orderFront(nil)
            hosting.layoutSubtreeIfNeeded()
            RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.2))
            hosting.layoutSubtreeIfNeeded()
            let targetView = win.contentView?.superview ?? hosting
            if let rep = targetView.bitmapImageRepForCachingDisplay(in: targetView.bounds) {
                targetView.cacheDisplay(in: targetView.bounds, to: rep)
                if let data = rep.representation(using: .png, properties: [:]) {
                    try? data.write(to: outDir.appendingPathComponent(filename))
                }
            }
            win.orderOut(nil)
        }

        capture(mode: .dark, filename: "termbase_macos_dark.png")
        capture(mode: .light, filename: "termbase_macos_light.png")
        try? FileManager.default.removeItem(atPath: tmpVault)
        exit(0)
    }
}

@MainActor
private final class TerminalBackendStore {
    var backends: [String: LiveTerminalBackend] = [:]
    var rdpSessions: [String: NativeRDPSession] = [:]

    func backend(for key: String, host: SavedHost, password: String?, keyPem: String?) -> LiveTerminalBackend {
        if let existing = backends[key] { return existing }
        let created = LiveTerminalBackend(host: host, password: password, keyPem: keyPem, cols: 120, rows: 36)
        backends[key] = created
        return created
    }

    func rdpSession(for key: String, host: SavedHost, password: String?, overrideNla: Bool? = nil) -> NativeRDPSession? {
        if let existing = rdpSessions[key] { return existing }
        let cfg = host.rdpConfig ?? RdpHostConfig()
        guard let created = NativeRDPSession(
            host: host.address,
            port: host.port == 0 ? 3389 : host.port,
            domain: cfg.domain.isEmpty ? nil : cfg.domain,
            username: host.username,
            password: password,
            width: cfg.width,
            height: cfg.height,
            enableTls: cfg.enableTls,
            enableNla: overrideNla ?? cfg.enableNla
        ) else { return nil }
        rdpSessions[key] = created
        return created
    }

    func remove(key: String) {
        backends.removeValue(forKey: key)
        rdpSessions.removeValue(forKey: key)
    }

    func removeAll() {
        backends.removeAll()
        rdpSessions.removeAll()
    }
}

// MARK: - Main Workspace Root (Persistent Sidebar Always ON by Default)

struct MacWorkspaceRootView: View {
    @Bindable var state: TermBaseAppState
    @State private var backendStore = TerminalBackendStore()
    @State private var fingerprints: [String: String] = [:]
    @State private var closedErrors: [String: String] = [:]
    @State private var rdpConnected: [String: Bool] = [:]
    @State private var rdpClosed: [String: Bool] = [:]
    @State private var rdpErrors: [String: String] = [:]
    @State private var rdpNlaOverrides: [String: Bool] = [:]
    @State private var rdpReconnectToken: [String: Int] = [:]
    @State private var paneDimensions: [String: String] = [:]
    @State private var commandInput: String = ""
    @State private var showVaultPopover: Bool = false
    @State private var showUserPopover: Bool = false

    private var isDark: Bool { state.themeMode == .dark }

    var body: some View {
        let p = state.palette
        VStack(spacing: 0) {
            topTabBar(p: p)

            if let toast = state.statusToast {
                HStack(spacing: 8) {
                    Image(systemName: "checkmark.circle.fill")
                        .font(.system(size: 11))
                        .foregroundStyle(p.brandEmerald.swiftUIColor)
                    Text(toast)
                        .font(.system(size: 11.5))
                        .foregroundStyle(p.text.swiftUIColor)
                    Spacer()
                }
                .padding(.horizontal, 14)
                .padding(.vertical, 5)
                .background(p.toolbar.swiftUIColor)
                .overlay(Rectangle().frame(height: 1).foregroundStyle(p.border.swiftUIColor), alignment: .bottom)
            }

            // Persistent 2-Pane Split: Left Side Panel (ON by default across ALL tabs) + Active Canvas
            HStack(spacing: 0) {
                if state.sidebarVisible {
                    persistentSidebar(p: p)
                }
                activeMainBody
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .ignoresSafeArea(.all, edges: .top)
        .background(p.canvas.swiftUIColor)
        .foregroundStyle(p.text.swiftUIColor)
        .tint(p.brandEmerald.swiftUIColor)
        .preferredColorScheme(isDark ? .dark : .light)
        .sheet(isPresented: $state.newHostSheetVisible) {
            HostEditorSheet(state: state, existing: state.editingHost)
        }
        .sheet(item: $state.inspectingHost) { host in
            HostDetailsSheet(state: state, host: host)
        }
        .sheet(isPresented: $state.newGroupSheetVisible) {
            GroupEditorSheet(state: state, existing: state.editingGroup)
        }
        .sheet(isPresented: $state.keychainEditorVisible) {
            KeychainEditorSheet(state: state, existing: state.editingKeychainItem, initialKind: state.preselectedKeychainKind)
        }
        .sheet(item: $state.inspectingKeychainItem) { item in
            KeychainDetailsSheet(state: state, item: item)
        }
        .sheet(isPresented: $state.tunnelEditorVisible) {
            TunnelEditorSheet(state: state, existing: state.editingTunnel)
        }
        .sheet(item: $state.inspectingTunnel) { rule in
            TunnelDetailsSheet(state: state, rule: rule)
        }
        .sheet(isPresented: $state.snippetEditorVisible) {
            SnippetEditorSheet(state: state, existing: state.editingSnippet)
        }
        .sheet(item: $state.inspectingSnippet) { snippet in
            SnippetDetailsSheet(state: state, snippet: snippet)
        }
        .sheet(isPresented: $state.workspaceEditorVisible) {
            WorkspaceEditorSheet(state: state, existing: state.editingWorkspace)
        }
        .sheet(item: $state.inspectingWorkspace) { ws in
            WorkspaceDetailsSheet(state: state, workspace: ws)
        }
        .sheet(item: $state.inspectingKnownHost) { kh in
            KnownHostDetailsSheet(state: state, item: kh)
        }
        .sheet(isPresented: $state.importSheetVisible) {
            ImportConnectionsSheet(state: state)
        }
        .sheet(isPresented: $state.commandPaletteVisible) {
            CommandPaletteSheet(state: state)
        }
        .sheet(isPresented: $state.aiComposerVisible) {
            let activeHost = activeTerminalHost()
            AiComposerSheet(state: state, activeHost: activeHost) { cmd in
                dispatchCommand(cmd, to: activeHost)
            }
        }
        .sheet(isPresented: $state.mcpSheetVisible) {
            McpServerSheet(state: state)
        }
        .sheet(isPresented: $state.accountModalVisible) {
            AccountModalSheet(state: state)
        }
        .sheet(isPresented: $state.updateSheetVisible) {
            TermBaseUpdateSheet(state: state)
        }
        .background(TBWindowCloseGuard(state: state))
        .sheet(item: Binding(
            get: { state.pendingSafeModeChallenge.map { SafeModeSheetItem(info: $0) } },
            set: { if $0 == nil { state.pendingSafeModeChallenge = nil; state.pendingSafeModeAction = nil } }
        )) { item in
            VStack(alignment: .leading, spacing: 0) {
                HStack(spacing: 8) {
                    Image(systemName: "shield.lefthalf.filled.trianglebadge.exclamationmark")
                        .font(.system(size: 15, weight: .semibold))
                        .foregroundStyle(.white)
                    Text("Production Safe Mode Intercepted Command")
                        .font(.system(size: 14, weight: .semibold))
                        .foregroundStyle(.white)
                    Spacer()
                }
                .padding(14)
                .background(EnvironmentTier.production.bannerHex.swiftUIColor)

                VStack(alignment: .leading, spacing: 10) {
                    Text("Matched Rule: \(item.info.ruleName)")
                        .font(.system(size: 12.5, weight: .semibold))
                        .foregroundStyle(EnvironmentTier.production.accentHex.swiftUIColor)
                    Text(item.info.command)
                        .font(.system(size: 13, design: .monospaced))
                        .padding(10)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(p.canvas.swiftUIColor)
                        .overlay(RoundedRectangle(cornerRadius: 6).stroke(p.border.swiftUIColor, lineWidth: 1))
                        .clipShape(RoundedRectangle(cornerRadius: 6))
                    HStack {
                        Spacer()
                        Button("Cancel") {
                            state.pendingSafeModeChallenge = nil
                            state.pendingSafeModeAction = nil
                        }
                        .buttonStyle(TBOutlineButtonStyle(palette: p))
                        Button(item.info.requiresBiometric ? "Touch ID · Authenticate & Run" : "Confirm & Run") {
                            state.approveSafeModeChallenge(item.info)
                        }
                        .buttonStyle(TBPrimaryEmeraldButtonStyle(accent: EnvironmentTier.production.accentHex.swiftUIColor, foreground: .white))
                    }
                }
                .padding(16)
            }
            .frame(width: 480)
            .background(p.panel.swiftUIColor)
        }
        .alert("Close Active Remote Sessions?", isPresented: $state.showCloseWindowConfirm) {
            Button("Cancel", role: .cancel) {}
            Button("Disconnect & Close", role: .destructive) {
                state.teardownAllRuntimeResources()
                backendStore.removeAll()
                closedErrors.removeAll()
                state.openTabs.removeAll()
                state.activeTabID = "vaults"
            }
        } message: {
            Text("Post-disconnect teardown hooks and active SSH tunnels will close cleanly.")
        }
    }

    // MARK: - Unified Frameless Top Tab Strip (40px Pure Neutral, Traffic Lights Inline — 1:1 QryBase)

    private func topTabBar(p: TermBasePalette) -> some View {
        ZStack {
            TBTitlebarDragRegion()

            HStack(spacing: 6) {
                // Clearance for macOS inline window traffic lights (red / yellow / green)
                Spacer().frame(width: 68)

                TBChromeIconButton(
                    systemImage: "sidebar.left",
                    tooltip: state.sidebarVisible ? "Hide Side Panel (⌘B)" : "Show Side Panel (⌘B)",
                    palette: p,
                    isActive: state.sidebarVisible,
                    width: 28,
                    height: 26,
                    iconSize: 12.5
                ) {
                    withAnimation(.easeInOut(duration: 0.14)) {
                        state.sidebarVisible.toggle()
                    }
                }

                TBWorkspaceTabPill(
                    title: "Vaults",
                    icon: "square.grid.2x2",
                    isActive: state.activeTabID == "vaults",
                    accent: p.brandEmerald.swiftUIColor,
                    closeable: false,
                    palette: p,
                    isDark: isDark,
                    onSelect: { state.activeTabID = "vaults" },
                    onClose: nil
                )

                Rectangle()
                    .fill(p.border.swiftUIColor)
                    .frame(width: 1, height: 16)
                    .padding(.horizontal, 2)

                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 4) {
                        ForEach(state.openTabs) { tab in
                            TBWorkspaceTabPill(
                                title: tab.title,
                                icon: iconForTab(tab),
                                isActive: state.activeTabID == tab.id,
                                accent: tab.environment.accentHex.swiftUIColor,
                                closeable: true,
                                palette: p,
                                isDark: isDark,
                                onSelect: { state.activeTabID = tab.id },
                                onClose: { closeTabAndCleanup(id: tab.id) }
                            )
                        }

                        TBChromeIconButton(
                            systemImage: "plus",
                            tooltip: "New Local Shell Tab (⌘T)",
                            palette: p,
                            width: 26,
                            height: 26,
                            iconSize: 11
                        ) {
                            state.openLocalShellTab()
                        }
                    }
                }

                Spacer(minLength: 8)

                HStack(spacing: 6) {
                    Button {
                        state.aiComposerVisible.toggle()
                    } label: {
                        Image(systemName: "sparkles")
                            .font(.system(size: 11.5, weight: .semibold))
                            .frame(width: 28, height: 26)
                    }
                    .buttonStyle(TBVioletAiButtonStyle(isDark: isDark, isActive: state.aiComposerVisible))
                    .help("Inline AI Shell Composer (⌘⇧K)")
                    .accessibilityLabel("Inline AI Shell Composer")

                    TBChromeIconButton(
                        systemImage: "point.3.connected.trianglepath.dotted",
                        tooltip: "AI Agents & MCP Server (Zero Keychain Access)",
                        palette: p,
                        width: 28,
                        height: 26,
                        iconSize: 11.5
                    ) {
                        state.mcpSheetVisible = true
                    }

                    TBChromeIconButton(
                        systemImage: "magnifyingglass",
                        tooltip: "Command Palette (⌘K)",
                        palette: p,
                        width: 28,
                        height: 26,
                        iconSize: 11.5
                    ) {
                        state.commandPaletteVisible.toggle()
                    }

                    TBChromeIconButton(
                        systemImage: isDark ? "sun.max" : "moon",
                        tooltip: isDark ? "Switch to Pure-Neutral Light Mode" : "Switch to Pure-Neutral Dark Mode",
                        palette: p,
                        width: 28,
                        height: 26,
                        iconSize: 12
                    ) {
                        state.themeMode = isDark ? .light : .dark
                    }
                }
            }
            .padding(.horizontal, 10)
        }
        .frame(height: 40)
        .background(p.rail.swiftUIColor)
        .overlay(Rectangle().frame(height: 1).foregroundStyle(p.border.swiftUIColor), alignment: .bottom)
    }

    // MARK: - Persistent Left Side Panel (ON by default, Team/Org Switcher + User/Login/SignUp at Bottom)

    private func persistentSidebar(p: TermBasePalette) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            // Brand Header
            HStack(spacing: 8) {
                ZStack {
                    RoundedRectangle(cornerRadius: 7, style: .continuous)
                        .fill(isDark ? Color(red: 0x16 / 255.0, green: 0x16 / 255.0, blue: 0x16 / 255.0) : Color.white)
                        .overlay(
                            RoundedRectangle(cornerRadius: 7, style: .continuous)
                                .stroke(p.border.swiftUIColor, lineWidth: 1)
                        )
                        .frame(width: 26, height: 26)
                    Text(">_")
                        .font(.system(size: 11, weight: .bold, design: .monospaced))
                        .foregroundStyle(p.brandEmerald.swiftUIColor)
                }
                VStack(alignment: .leading, spacing: 1) {
                    Text("TermBase")
                        .font(.system(size: 13, weight: .bold))
                        .foregroundStyle(p.text.swiftUIColor)
                    Button {
                        if let url = URL(string: "https://pixelhaven.mv/") {
                            NSWorkspace.shared.open(url)
                        }
                    } label: {
                        HStack(spacing: 4) {
                            PixelHavenLogoMark().frame(width: 10, height: 10)
                            Text("by Pixel Haven")
                                .font(.system(size: 9.5, weight: .medium))
                                .foregroundStyle(p.muted.swiftUIColor)
                        }
                    }
                    .buttonStyle(.plain)
                    .focusEffectDisabled()
                    .help("Visit pixelhaven.mv")
                }
                Spacer()
                TBChromeIconButton(
                    systemImage: "plus",
                    tooltip: "New Host Connection (⌘N)",
                    palette: p,
                    width: 26,
                    height: 26,
                    iconSize: 11
                ) {
                    state.editingHost = nil
                    state.newHostSheetVisible = true
                }
            }
            .padding(.horizontal, 12)
            .padding(.top, 12)
            .padding(.bottom, 10)

            Rectangle().fill(p.border.swiftUIColor).frame(height: 1)

            // Navigation & Quick Connect Scroll Area
            ScrollView {
                VStack(alignment: .leading, spacing: 3) {
                    Text("Vault")
                        .font(.system(size: 11, weight: .semibold))
                        .foregroundStyle(p.muted.swiftUIColor)
                        .padding(.horizontal, 8)
                        .padding(.top, 8)
                        .padding(.bottom, 2)

                    ForEach(SidebarSection.allCases) { sec in
                        let isSelected = (state.activeTabID == "vaults" && state.activeSection == sec)
                        Button {
                            state.activeSection = sec
                            state.activeTabID = "vaults"
                        } label: {
                            HStack(spacing: 8) {
                                Image(systemName: sec.systemImage)
                                    .font(.system(size: 11.5, weight: isSelected ? .semibold : .regular))
                                    .foregroundStyle(isSelected ? p.brandEmerald.swiftUIColor : p.muted.swiftUIColor)
                                    .frame(width: 16)
                                Text(sec.rawValue)
                                    .font(.system(size: 12, weight: isSelected ? .semibold : .regular))
                                    .foregroundStyle(isSelected ? p.text.swiftUIColor : p.muted.swiftUIColor)
                                    .lineLimit(1)
                                Spacer()
                                if sec == .hosts {
                                    Text("\(state.scopedHosts.count)")
                                        .font(.system(size: 10, design: .monospaced))
                                        .foregroundStyle(p.subtle.swiftUIColor)
                                } else if sec == .keychain && !state.scopedKeychainItems.isEmpty {
                                    Text("\(state.scopedKeychainItems.count)")
                                        .font(.system(size: 10, design: .monospaced))
                                        .foregroundStyle(p.subtle.swiftUIColor)
                                } else if sec == .portForwarding && state.scopedTunnels.contains(where: { $0.active }) {
                                    Circle()
                                        .fill(p.brandEmerald.swiftUIColor)
                                        .frame(width: 6, height: 6)
                                } else if sec == .orgsAndTeams && !state.incomingInvitations.isEmpty {
                                    Text("\(state.incomingInvitations.count)")
                                        .font(.system(size: 9.5, weight: .bold))
                                        .padding(.horizontal, 5)
                                        .padding(.vertical, 1)
                                        .background(p.brandEmerald.swiftUIColor)
                                        .foregroundStyle(.black)
                                        .clipShape(Capsule())
                                }
                            }
                            .padding(.horizontal, 8)
                            .padding(.vertical, 6)
                            .background(
                                RoundedRectangle(cornerRadius: 6, style: .continuous)
                                    .fill(isSelected ? p.activeTab.swiftUIColor : Color.clear)
                            )
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .focusEffectDisabled()
                    }

                    // Saved Hosts right inside the persistent sidebar (click selects; explicit Connect / Details / Edit / Delete buttons)
                    HStack {
                        Text("Saved Hosts")
                            .font(.system(size: 11, weight: .semibold))
                            .foregroundStyle(p.muted.swiftUIColor)
                        Spacer()
                        Button {
                            state.openLocalShellTab()
                        } label: {
                            Image(systemName: "terminal")
                                .font(.system(size: 11, weight: .semibold))
                                .foregroundStyle(p.brandEmerald.swiftUIColor)
                                .frame(width: 22, height: 20)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .focusEffectDisabled()
                        .help("Open New Local Shell (⌘T)")
                    }
                    .padding(.horizontal, 8)
                    .padding(.top, 12)
                    .padding(.bottom, 3)

                    ForEach(state.scopedHosts.prefix(12)) { host in
                        TBSidebarHostRow(
                            host: host,
                            isSelected: state.selectedHostID == host.id,
                            isConnected: isHostConnected(host.id),
                            palette: p,
                            onSelect: {
                                state.selectedHostID = host.id
                                state.activeSection = .hosts
                                state.activeTabID = "vaults"
                                state.activeGroupId = state.resolvedGroupId(for: host)
                            },
                            onConnect: { state.openHostTab(host) },
                            onDetails: { state.inspectingHost = host },
                            onEdit: {
                                state.editingHost = host
                                state.newHostSheetVisible = true
                            },
                            onDuplicate: { state.duplicateHost(host.id) },
                            onDelete: { state.deleteHost(id: host.id) }
                        )
                    }
                }
                .padding(.horizontal, 8)
                .padding(.bottom, 10)
            }

            // ALWAYS-DISPLAYED BOTTOM FOOTER: Team/Org Switcher + User / Login / Sign Up + Version/OTA
            VStack(spacing: 8) {
                Rectangle().fill(p.border.swiftUIColor).frame(height: 1)

                // 1. Team / Org / Vault Switcher
                sidebarVaultSwitcher(p: p)

                // 2. Always-Displayed User / Sign In / Sign Up Panel
                sidebarUserPanel(p: p)

                // 3. Compact Version & Signed OTA Indicator
                HStack(spacing: 6) {
                    otaCompactIndicator(p: p)
                    Spacer()
                    Button {
                        state.updateSheetVisible = true
                        switch state.updateStatus {
                        case .available, .downloading, .verifying, .readyToInstall:
                            break
                        default:
                            Task { await state.checkForUpdatesAsync(silent: false) }
                        }
                    } label: {
                        Image(systemName: "arrow.down.circle")
                            .font(.system(size: 11.5))
                            .foregroundStyle(p.muted.swiftUIColor)
                    }
                    .buttonStyle(.plain)
                    .focusEffectDisabled()
                    .help("Check for Software Updates")
                }
                .padding(.horizontal, 2)
            }
            .padding(.horizontal, 10)
            .padding(.bottom, 10)
            .padding(.top, 2)
            .background(p.rail.swiftUIColor.opacity(isDark ? 0.55 : 0.45))
        }
        .frame(width: 248)
        .background(p.panel.swiftUIColor)
        .overlay(Rectangle().frame(width: 1).foregroundStyle(p.border.swiftUIColor), alignment: .trailing)
    }

    private func sidebarVaultSwitcher(p: TermBasePalette) -> some View {
        Button {
            showVaultPopover.toggle()
            if showVaultPopover && state.isSignedIn && !state.cloudLoading {
                state.refreshCloudAccount()
            }
        } label: {
            HStack(spacing: 8) {
                ZStack {
                    RoundedRectangle(cornerRadius: 6, style: .continuous)
                        .fill(p.brandEmerald.swiftUIColor.opacity(0.16))
                        .frame(width: 24, height: 24)
                    Image(systemName: state.activeVaultScope == "all" ? "square.stack.3d.up" : ((state.activeVaultScope.hasPrefix("org:") || state.activeVaultScope.contains("::org:")) ? "building.2" : ((state.activeVaultScope.hasPrefix("team:") || state.activeVaultScope.contains("::team:")) ? "person.3" : "lock.shield")))
                        .font(.system(size: 11, weight: .semibold))
                        .foregroundStyle(p.brandEmerald.swiftUIColor)
                }
                VStack(alignment: .leading, spacing: 1) {
                    Text(state.activeVaultName)
                        .font(.system(size: 11.5, weight: .semibold))
                        .foregroundStyle(p.text.swiftUIColor)
                        .lineLimit(1)
                    Text(state.orgs.isEmpty ? "\(state.activeVaultRole.rawValue) · Vault Scope" : "\(state.orgs.count) org · \(state.allTeams.count) team")
                        .font(.system(size: 9.5))
                        .foregroundStyle(p.muted.swiftUIColor)
                        .lineLimit(1)
                }
                Spacer(minLength: 4)
                Image(systemName: "chevron.up.chevron.down")
                    .font(.system(size: 9.5, weight: .semibold))
                    .foregroundStyle(p.muted.swiftUIColor)
            }
            .padding(.horizontal, 8)
            .padding(.vertical, 6)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(p.canvas.swiftUIColor)
            .overlay(RoundedRectangle(cornerRadius: 8, style: .continuous).stroke(p.border.swiftUIColor, lineWidth: 1))
            .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .focusEffectDisabled()
        .help("Switch Personal, Organization, or Nested Team Vault")
        .popover(isPresented: $showVaultPopover, arrowEdge: .trailing) {
            ScrollView {
                VStack(alignment: .leading, spacing: 4) {
                    Text("SWITCH VAULT")
                        .font(.system(size: 10, weight: .semibold))
                        .foregroundStyle(p.subtle.swiftUIColor)
                        .padding(.horizontal, 8)
                        .padding(.top, 4)

                    popoverActionRow(
                        title: "All Vaults",
                        icon: "square.stack.3d.up",
                        selected: state.activeVaultScope == "all",
                        palette: p
                    ) {
                        state.selectWorkspace(scope: "all", name: "All Vaults", role: .owner)
                        showVaultPopover = false
                    }

                    // Group 1: Primary Server (owns Personal Vault, AI & OTA)
                    Rectangle().fill(p.border.swiftUIColor).frame(height: 1).padding(.vertical, 3)
                    HStack(spacing: 5) {
                        Circle()
                            .fill(state.syncSessionExpired ? EnvironmentTier.staging.accentHex.swiftUIColor : p.brandEmerald.swiftUIColor)
                            .frame(width: 5, height: 5)
                        Text(state.primaryServerDisplayName.uppercased())
                            .font(.system(size: 9.5, weight: .bold))
                            .foregroundStyle(p.subtle.swiftUIColor)
                            .lineLimit(1)
                        Spacer()
                        Text("PRIMARY")
                            .font(.system(size: 8.5, weight: .semibold))
                            .foregroundStyle(p.brandEmerald.swiftUIColor)
                    }
                    .padding(.horizontal, 8)

                    popoverActionRow(
                        title: "Personal Vault",
                        icon: "person.crop.circle",
                        selected: state.activeVaultScope == "personal",
                        palette: p
                    ) {
                        state.selectWorkspace(scope: "personal", name: "Personal Vault", role: .owner)
                        showVaultPopover = false
                    }

                    let primaryOrgs = state.orgs.filter { $0.serverId == nil }
                    let primaryTeams = (state.allTeams.isEmpty ? state.orgTeams : state.allTeams).filter { $0.serverId == nil }
                    ForEach(primaryOrgs) { org in
                        let scope = org.vaultScope
                        let role = VaultRole(rawValue: org.role.capitalized) ?? .member
                        popoverActionRow(
                            title: "\(org.name) (\(org.role))",
                            icon: "building.2",
                            selected: state.activeVaultScope == scope,
                            palette: p
                        ) {
                            state.selectWorkspace(scope: scope, name: org.name, role: role)
                            showVaultPopover = false
                        }
                        ForEach(primaryTeams.filter { $0.organizationId == org.id }) { team in
                            let tScope = team.vaultScope
                            let tRole = VaultRole(rawValue: team.role.capitalized) ?? role
                            popoverActionRow(
                                title: "  ↳ \(team.name)",
                                icon: "person.3",
                                selected: state.activeVaultScope == tScope,
                                palette: p
                            ) {
                                state.selectWorkspace(scope: tScope, name: team.name, role: tRole)
                                showVaultPopover = false
                            }
                        }
                    }

                    // Group 2..N: Account-Synced Self-Hosted Servers
                    ForEach(state.linkedServers) { srv in
                        Rectangle().fill(p.border.swiftUIColor).frame(height: 1).padding(.vertical, 3)
                        HStack(spacing: 5) {
                            Circle()
                                .fill(srv.reachable && srv.signedIn ? p.brandEmerald.swiftUIColor : EnvironmentTier.staging.accentHex.swiftUIColor)
                                .frame(width: 5, height: 5)
                            Text(srv.label.uppercased())
                                .font(.system(size: 9.5, weight: .bold))
                                .foregroundStyle(p.subtle.swiftUIColor)
                                .lineLimit(1)
                            Spacer()
                            Text(srv.reachable ? (srv.signedIn ? "ONLINE" : "SIGN IN") : "PRIVATE")
                                .font(.system(size: 8.5, weight: .semibold))
                                .foregroundStyle(srv.reachable && srv.signedIn ? p.brandEmerald.swiftUIColor : EnvironmentTier.staging.accentHex.swiftUIColor)
                        }
                        .padding(.horizontal, 8)

                        if !srv.reachable {
                            Text("\(srv.reachabilityLabel) · VPN or LAN may be required")
                                .font(.system(size: 10))
                                .foregroundStyle(EnvironmentTier.staging.accentHex.swiftUIColor)
                                .padding(.horizontal, 8)
                                .padding(.vertical, 2)
                        } else if !srv.signedIn {
                            popoverActionRow(
                                title: "Sign in to \(srv.label)…",
                                icon: "person.badge.key",
                                selected: false,
                                palette: p
                            ) {
                                if let url = state.beginOAuthSignIn(provider: nil, serverId: srv.id) {
                                    NSWorkspace.shared.open(url)
                                }
                                showVaultPopover = false
                            }
                        }

                        if srv.includePersonalVault && srv.signedIn {
                            let pScope = srv.scopedVaultId("personal")
                            popoverActionRow(
                                title: "Personal Vault (\(srv.label))",
                                icon: "person.crop.circle",
                                selected: state.activeVaultScope == pScope,
                                palette: p
                            ) {
                                state.selectWorkspace(scope: pScope, name: "Personal (\(srv.label))", role: .owner)
                                showVaultPopover = false
                            }
                        }

                        let srvOrgs = state.orgs.filter { $0.serverId == srv.id }
                        let srvTeams = state.allTeams.filter { $0.serverId == srv.id }
                        ForEach(srvOrgs) { org in
                            let scope = org.vaultScope
                            let role = VaultRole(rawValue: org.role.capitalized) ?? .member
                            popoverActionRow(
                                title: "\(org.name) (\(org.role))",
                                icon: "building.2",
                                selected: state.activeVaultScope == scope,
                                palette: p
                            ) {
                                state.selectWorkspace(scope: scope, name: org.name, role: role)
                                showVaultPopover = false
                            }
                            ForEach(srvTeams.filter { $0.organizationId == org.id }) { team in
                                let tScope = team.vaultScope
                                let tRole = VaultRole(rawValue: team.role.capitalized) ?? role
                                popoverActionRow(
                                    title: "  ↳ \(team.name)",
                                    icon: "person.3",
                                    selected: state.activeVaultScope == tScope,
                                    palette: p
                                ) {
                                    state.selectWorkspace(scope: tScope, name: team.name, role: tRole)
                                    showVaultPopover = false
                                }
                            }
                        }
                    }

                    Rectangle().fill(p.border.swiftUIColor).frame(height: 1).padding(.vertical, 3)
                    popoverActionRow(title: "Connect Self-Hosted Server…", icon: "server.rack", selected: false, palette: p) {
                        state.activeSection = .orgsAndTeams
                        state.activeTabID = "vaults"
                        showVaultPopover = false
                    }
                    popoverActionRow(title: "Manage Orgs & Teams…", icon: "slider.horizontal.3", selected: false, palette: p) {
                        state.activeSection = .orgsAndTeams
                        state.activeTabID = "vaults"
                        showVaultPopover = false
                    }
                    popoverActionRow(title: state.isSignedIn ? "Account & Sync…" : "Sign In for Team Vaults…", icon: "person.badge.key", selected: false, palette: p) {
                        state.accountModalVisible = true
                        showVaultPopover = false
                    }
                }
                .padding(8)
            }
            .frame(width: 270)
            .frame(maxHeight: 480)
            .background(p.panel.swiftUIColor)
        }
    }

    @ViewBuilder
    private func sidebarUserPanel(p: TermBasePalette) -> some View {
        if let acct = state.account {
            Button {
                showUserPopover.toggle()
            } label: {
                HStack(spacing: 8) {
                    ZStack {
                        Circle()
                            .fill(p.brandEmerald.swiftUIColor.opacity(0.20))
                            .frame(width: 26, height: 26)
                        Text(userInitials(from: acct.displayName.isEmpty ? acct.email : acct.displayName))
                            .font(.system(size: 10.5, weight: .bold))
                            .foregroundStyle(p.brandEmerald.swiftUIColor)
                    }
                    VStack(alignment: .leading, spacing: 2) {
                        HStack(alignment: .top, spacing: 4) {
                            Text(acct.displayName.isEmpty ? acct.email : acct.displayName)
                                .font(.system(size: 11.5, weight: .semibold))
                                .foregroundStyle(p.text.swiftUIColor)
                                .fixedSize(horizontal: false, vertical: true)
                            Circle()
                                .fill(state.syncSessionExpired ? EnvironmentTier.staging.accentHex.swiftUIColor : p.brandEmerald.swiftUIColor)
                                .frame(width: 5, height: 5)
                                .padding(.top, 4)
                        }
                        Text(state.syncSessionExpired ? "Session expired · Sign in" : acct.email)
                            .font(.system(size: 9.5, design: .monospaced))
                            .foregroundStyle(state.syncSessionExpired ? EnvironmentTier.staging.accentHex.swiftUIColor : p.muted.swiftUIColor)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    Spacer(minLength: 2)
                    Button {
                        state.refreshCloudAccount(interactive: true)
                    } label: {
                        Image(systemName: "arrow.triangle.2.circlepath")
                            .font(.system(size: 10.5, weight: .semibold))
                            .foregroundStyle(state.syncSessionExpired ? EnvironmentTier.staging.accentHex.swiftUIColor : p.brandEmerald.swiftUIColor)
                    }
                    .buttonStyle(.plain)
                    .help("Sync Vaults Now")
                    Image(systemName: "ellipsis")
                        .font(.system(size: 11))
                        .foregroundStyle(p.muted.swiftUIColor)
                }
                .padding(.horizontal, 8)
                .padding(.vertical, 6)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(p.canvas.swiftUIColor)
                .overlay(RoundedRectangle(cornerRadius: 8, style: .continuous).stroke(p.border.swiftUIColor, lineWidth: 1))
                .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .focusEffectDisabled()
            .popover(isPresented: $showUserPopover, arrowEdge: .trailing) {
                VStack(alignment: .leading, spacing: 4) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(acct.displayName.isEmpty ? acct.email : acct.displayName)
                            .font(.system(size: 12.5, weight: .semibold))
                            .foregroundStyle(p.text.swiftUIColor)
                        Text(acct.email)
                            .font(.system(size: 10.5, design: .monospaced))
                            .foregroundStyle(p.muted.swiftUIColor)
                    }
                    .padding(.horizontal, 8)
                    .padding(.vertical, 4)

                    Rectangle().fill(p.border.swiftUIColor).frame(height: 1).padding(.vertical, 2)

                    popoverActionRow(title: "Account & Server Settings…", icon: "gearshape", selected: false, palette: p) {
                        state.accountModalVisible = true
                        showUserPopover = false
                    }
                    popoverActionRow(title: "Sync Vaults & Organizations", icon: "arrow.clockwise", selected: false, palette: p) {
                        state.refreshCloudAccount(interactive: true)
                        showUserPopover = false
                    }
                    popoverActionRow(title: "Open Web Account Portal ↗", icon: "safari", selected: false, palette: p) {
                        let portalURL = state.isSelfHosted ? state.serverOrigin : "https://account.termbase.app"
                        if let u = URL(string: portalURL) { NSWorkspace.shared.open(u) }
                        showUserPopover = false
                    }
                    Rectangle().fill(p.border.swiftUIColor).frame(height: 1).padding(.vertical, 2)
                    popoverActionRow(title: "Sign Out", icon: "rectangle.portrait.and.arrow.right", selected: false, destructive: true, palette: p) {
                        state.signOut()
                        showUserPopover = false
                    }
                }
                .padding(8)
                .frame(width: 230)
                .background(p.panel.swiftUIColor)
            }
        } else if state.isSignedIn {
            HStack(spacing: 8) {
                ProgressView().controlSize(.mini)
                Text("Syncing session…")
                    .font(.system(size: 11))
                    .foregroundStyle(p.muted.swiftUIColor)
                Spacer()
                Button {
                    state.accountModalVisible = true
                } label: {
                    Image(systemName: "gearshape")
                        .font(.system(size: 11))
                        .foregroundStyle(p.muted.swiftUIColor)
                }
                .buttonStyle(.plain)
                .focusEffectDisabled()
            }
            .padding(.horizontal, 8)
            .padding(.vertical, 7)
            .background(p.canvas.swiftUIColor)
            .overlay(RoundedRectangle(cornerRadius: 7, style: .continuous).stroke(p.border.swiftUIColor, lineWidth: 1))
            .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
        } else {
            VStack(alignment: .leading, spacing: 7) {
                HStack(spacing: 7) {
                    ZStack {
                        Circle()
                            .fill(p.toolbar.swiftUIColor)
                            .frame(width: 24, height: 24)
                        Image(systemName: "person")
                            .font(.system(size: 11, weight: .medium))
                            .foregroundStyle(p.muted.swiftUIColor)
                    }
                    VStack(alignment: .leading, spacing: 1) {
                        Text("Not signed in")
                            .font(.system(size: 11.5, weight: .semibold))
                            .foregroundStyle(p.text.swiftUIColor)
                        Text(state.syncStatusText)
                            .font(.system(size: 9.5, design: .monospaced))
                            .foregroundStyle(p.muted.swiftUIColor)
                    }
                    Spacer()
                }
                HStack(spacing: 6) {
                    Button {
                        state.accountModalVisible = true
                    } label: {
                        Text("Sign In")
                            .frame(maxWidth: .infinity)
                    }
                    .buttonStyle(TBPrimaryEmeraldButtonStyle())

                    Button {
                        let portalURL = state.isSelfHosted ? "\(state.serverOrigin)/portal" : "https://account.termbase.app/?mode=register"
                        if let u = URL(string: portalURL) {
                            NSWorkspace.shared.open(u)
                        } else {
                            state.accountModalVisible = true
                        }
                    } label: {
                        Text("Sign Up")
                            .frame(maxWidth: .infinity)
                    }
                    .buttonStyle(TBOutlineButtonStyle(palette: p))
                }
            }
            .padding(8)
            .background(p.canvas.swiftUIColor)
            .overlay(RoundedRectangle(cornerRadius: 8, style: .continuous).stroke(p.border.swiftUIColor, lineWidth: 1))
            .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
        }
    }

    @ViewBuilder
    private func otaCompactIndicator(p: TermBasePalette) -> some View {
        switch state.updateStatus {
        case .idle:
            Button {
                state.updateSheetVisible = true
                Task { await state.checkForUpdatesAsync(silent: false) }
            } label: {
                Text("v\(TermBaseUpdater.currentAppVersion) · b\(TermBaseUpdater.currentAppBuild)")
                    .font(.system(size: 10, design: .monospaced))
                    .foregroundStyle(p.muted.swiftUIColor)
            }
            .buttonStyle(.plain)
            .focusEffectDisabled()
            .help("Open Software Updates")
        case .checking:
            HStack(spacing: 5) {
                ProgressView().controlSize(.mini).scaleEffect(0.75)
                Text("Checking…")
                    .font(.system(size: 10))
                    .foregroundStyle(p.muted.swiftUIColor)
            }
        case let .upToDate(ver, bld):
            Button {
                state.updateSheetVisible = true
            } label: {
                Text("✓ v\(ver) (b\(bld))")
                    .font(.system(size: 10, design: .monospaced))
                    .foregroundStyle(p.brandEmerald.swiftUIColor)
            }
            .buttonStyle(.plain)
            .focusEffectDisabled()
            .help("TermBase is up to date")
        case .disabled:
            Button {
                state.updateSheetVisible = true
            } label: {
                Text("v\(TermBaseUpdater.currentAppVersion) · Managed")
                    .font(.system(size: 10, design: .monospaced))
                    .foregroundStyle(p.muted.swiftUIColor)
            }
            .buttonStyle(.plain)
            .focusEffectDisabled()
        case let .available(resp, _):
            Button {
                state.updateSheetVisible = true
            } label: {
                HStack(spacing: 4) {
                    Circle()
                        .fill(p.brandEmerald.swiftUIColor)
                        .frame(width: 6, height: 6)
                    Text("Update v\(resp.latest_version) (b\(resp.build_number))")
                        .font(.system(size: 10, weight: .semibold))
                        .foregroundStyle(p.brandEmerald.swiftUIColor)
                }
                .padding(.horizontal, 7)
                .padding(.vertical, 2.5)
                .background(p.brandEmerald.swiftUIColor.opacity(0.14))
                .clipShape(Capsule())
            }
            .buttonStyle(.plain)
            .focusEffectDisabled()
            .help("Click to download and install update")
        case let .downloading(progress, _, _):
            Button {
                state.updateSheetVisible = true
            } label: {
                HStack(spacing: 5) {
                    ProgressView().controlSize(.mini).scaleEffect(0.7)
                    Text("Downloading \(Int((progress * 100).rounded()))%…")
                        .font(.system(size: 10, design: .monospaced))
                        .foregroundStyle(p.brandEmerald.swiftUIColor)
                }
            }
            .buttonStyle(.plain)
            .focusEffectDisabled()
        case .verifying:
            Button {
                state.updateSheetVisible = true
            } label: {
                HStack(spacing: 5) {
                    ProgressView().controlSize(.mini).scaleEffect(0.7)
                    Text("Verifying…")
                        .font(.system(size: 10))
                        .foregroundStyle(p.brandEmerald.swiftUIColor)
                }
            }
            .buttonStyle(.plain)
            .focusEffectDisabled()
        case let .readyToInstall(_, ver, _):
            Button {
                state.updateSheetVisible = true
            } label: {
                HStack(spacing: 4) {
                    Image(systemName: "arrow.triangle.2.circlepath")
                        .font(.system(size: 9.5, weight: .bold))
                    Text("Install v\(ver)")
                        .font(.system(size: 10, weight: .semibold))
                }
                .foregroundStyle(Color(red: 0x0D / 255.0, green: 0x0D / 255.0, blue: 0x0D / 255.0))
                .padding(.horizontal, 7)
                .padding(.vertical, 2.5)
                .background(p.brandEmerald.swiftUIColor)
                .clipShape(Capsule())
            }
            .buttonStyle(.plain)
            .focusEffectDisabled()
            .help("Install verified update and relaunch TermBase")
        case .failed:
            Button {
                state.updateSheetVisible = true
                Task { await state.checkForUpdatesAsync(silent: false) }
            } label: {
                Text("Update check failed")
                    .font(.system(size: 10))
                    .foregroundStyle(EnvironmentTier.production.accentHex.swiftUIColor)
                    .lineLimit(1)
            }
            .buttonStyle(.plain)
            .focusEffectDisabled()
            .help("Click to retry update check")
        }
    }

    // MARK: - Active Main Body

    @ViewBuilder
    private var activeMainBody: some View {
        if state.activeTabID == "vaults" {
            vaultsContentPanel
        } else if let tab = state.openTabs.first(where: { $0.id == state.activeTabID }) {
            switch tab.kind {
            case .vaults:
                vaultsContentPanel
            case let .sftp(hostID):
                SftpBrowserPanel(state: state, initialHostId: hostID)
            case .portForwarding:
                PortForwardingPanel(state: state)
            case let .terminal(hostID):
                terminalWorkspaceView(tab: tab, primaryHostID: hostID)
            }
        } else {
            vaultsContentPanel
        }
    }

    @ViewBuilder
    private var vaultsContentPanel: some View {
        switch state.activeSection {
        case .hosts:
            hostsDirectoryPanel
        case .sftp:
            SftpBrowserPanel(state: state, initialHostId: nil)
        case .portForwarding:
            PortForwardingPanel(state: state)
        case .keychain:
            KeychainPanel(state: state)
        case .snippets:
            SnippetsPanel(state: state)
        case .workspaces:
            WorkspacesPanel(state: state)
        case .knownHosts:
            KnownHostsPanel(state: state)
        case .orgsAndTeams:
            OrgsAndTeamsPanel(state: state)
        }
    }

    private func popoverActionRow(
        title: String,
        icon: String,
        selected: Bool,
        destructive: Bool = false,
        palette p: TermBasePalette,
        action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            HStack(spacing: 8) {
                Image(systemName: icon)
                    .font(.system(size: 11.5))
                    .foregroundStyle(destructive ? EnvironmentTier.production.accentHex.swiftUIColor : (selected ? p.brandEmerald.swiftUIColor : p.muted.swiftUIColor))
                    .frame(width: 16)
                Text(title)
                    .font(.system(size: 12, weight: selected ? .semibold : .regular))
                    .foregroundStyle(destructive ? EnvironmentTier.production.accentHex.swiftUIColor : p.text.swiftUIColor)
                    .lineLimit(1)
                Spacer()
                if selected {
                    Image(systemName: "checkmark")
                        .font(.system(size: 10, weight: .bold))
                        .foregroundStyle(p.brandEmerald.swiftUIColor)
                }
            }
            .padding(.horizontal, 8)
            .padding(.vertical, 6)
            .background(selected ? p.activeTab.swiftUIColor : Color.clear)
            .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .focusEffectDisabled()
    }

    // MARK: - Termius-Style Hosts Directory (Groups + Cards Grid, Icon-Only Chrome with Tooltips)

    private var hostsDirectoryPanel: some View {
        let p = state.palette
        let visibleGroups = state.subgroups(in: state.activeGroupId)
        let visibleHosts = state.hostsInCurrentGroup()
        let isSearching = !state.searchQuery.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty

        return VStack(spacing: 0) {
            // Top Action Bar (Clean Search + Icon-Only Action Buttons with Tooltips)
            HStack(spacing: 7) {
                HStack(spacing: 6) {
                    Image(systemName: "magnifyingglass")
                        .font(.system(size: 12))
                        .foregroundStyle(p.muted.swiftUIColor)
                    TextField("Filter hosts, groups, tags…", text: $state.searchQuery)
                        .textFieldStyle(.plain)
                        .font(.system(size: 12.5))
                        .foregroundStyle(p.text.swiftUIColor)
                    if !state.searchQuery.isEmpty {
                        Button {
                            state.searchQuery = ""
                        } label: {
                            Image(systemName: "xmark.circle.fill")
                                .font(.system(size: 11))
                                .foregroundStyle(p.muted.swiftUIColor)
                        }
                        .buttonStyle(.plain)
                        .focusEffectDisabled()
                        .help("Clear Filter")
                    }
                }
                .padding(.horizontal, 10)
                .frame(height: 30)
                .background(p.canvas.swiftUIColor)
                .overlay(RoundedRectangle(cornerRadius: 7, style: .continuous).stroke(p.border.swiftUIColor, lineWidth: 1))
                .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))

                // Cards / List View Mode Toggle (Cards Default)
                HStack(spacing: 2) {
                    Button {
                        state.hostsViewMode = .cards
                    } label: {
                        Image(systemName: "square.grid.2x2")
                            .font(.system(size: 11.5, weight: .semibold))
                            .foregroundStyle(state.hostsViewMode == .cards ? p.brandEmerald.swiftUIColor : p.muted.swiftUIColor)
                            .frame(width: 26, height: 24)
                            .background(state.hostsViewMode == .cards ? p.activeTab.swiftUIColor : Color.clear)
                            .clipShape(RoundedRectangle(cornerRadius: 5, style: .continuous))
                    }
                    .buttonStyle(.plain)
                    .focusEffectDisabled()
                    .help("Card Grid View")

                    Button {
                        state.hostsViewMode = .list
                    } label: {
                        Image(systemName: "list.bullet")
                            .font(.system(size: 11.5, weight: .semibold))
                            .foregroundStyle(state.hostsViewMode == .list ? p.brandEmerald.swiftUIColor : p.muted.swiftUIColor)
                            .frame(width: 26, height: 24)
                            .background(state.hostsViewMode == .list ? p.activeTab.swiftUIColor : Color.clear)
                            .clipShape(RoundedRectangle(cornerRadius: 5, style: .continuous))
                    }
                    .buttonStyle(.plain)
                    .focusEffectDisabled()
                    .help("Compact List View")
                }
                .padding(2)
                .background(p.canvas.swiftUIColor)
                .overlay(RoundedRectangle(cornerRadius: 7, style: .continuous).stroke(p.border.swiftUIColor, lineWidth: 1))
                .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))

                TBChromeIconButton(
                    systemImage: "folder.badge.plus",
                    tooltip: "New Group",
                    palette: p,
                    width: 30,
                    height: 30,
                    iconSize: 12.5
                ) {
                    state.editingGroup = nil
                    state.newGroupSheetVisible = true
                }

                TBChromeIconButton(
                    systemImage: "terminal",
                    tooltip: "New Local Shell Tab (⌘T)",
                    palette: p,
                    width: 30,
                    height: 30,
                    iconSize: 12
                ) {
                    state.openLocalShellTab()
                }

                TBChromeIconButton(
                    systemImage: "square.and.arrow.down",
                    tooltip: "Import Connections… (⌘⇧I)",
                    palette: p,
                    width: 30,
                    height: 30,
                    iconSize: 12
                ) {
                    state.importSheetVisible = true
                }

                TBAccentIconButton(
                    systemImage: "plus",
                    tooltip: "New Host Connection (⌘N)",
                    accent: p.brandEmerald.swiftUIColor,
                    foreground: isDark ? Color(red: 0x0D / 255.0, green: 0x0D / 255.0, blue: 0x0D / 255.0) : .white,
                    width: 32,
                    height: 30,
                    iconSize: 13
                ) {
                    state.editingHost = nil
                    state.newHostSheetVisible = true
                }
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 10)
            .background(p.toolbar.swiftUIColor)
            .overlay(Rectangle().frame(height: 1).foregroundStyle(p.border.swiftUIColor), alignment: .bottom)

            // Breadcrumb Navigation Bar when drilled into a Group
            if let activeGid = state.activeGroupId, !isSearching {
                let crumbs = state.groupBreadcrumbs(for: activeGid)
                HStack(spacing: 6) {
                    TBChromeIconButton(
                        systemImage: "chevron.left",
                        tooltip: "Parent Group",
                        palette: p,
                        width: 24,
                        height: 22,
                        iconSize: 11
                    ) {
                        state.activeGroupId = crumbs.dropLast().last?.id
                    }

                    TBBreadcrumbDropTarget(
                        palette: p,
                        onTap: { state.activeGroupId = nil },
                        onDropHost: { hostId, shouldCopy in
                            if shouldCopy {
                                state.duplicateHost(hostId, intoGroupId: nil, useSourceGroup: false)
                            } else {
                                state.moveHost(hostId, toGroupId: nil)
                            }
                        }
                    ) {
                        HStack(spacing: 4) {
                            Image(systemName: "square.grid.2x2")
                                .font(.system(size: 10.5))
                            Text("All Hosts")
                                .font(.system(size: 12, weight: .medium))
                        }
                        .foregroundStyle(p.muted.swiftUIColor)
                    }

                    ForEach(crumbs) { grp in
                        Image(systemName: "chevron.right")
                            .font(.system(size: 9.5, weight: .semibold))
                            .foregroundStyle(p.subtle.swiftUIColor)
                        TBBreadcrumbDropTarget(
                            palette: p,
                            onTap: { state.activeGroupId = grp.id },
                            onDropHost: { hostId, shouldCopy in
                                if shouldCopy {
                                    state.duplicateHost(hostId, intoGroupId: grp.id, useSourceGroup: false)
                                } else {
                                    state.moveHost(hostId, toGroupId: grp.id)
                                }
                            }
                        ) {
                            Text(grp.name)
                                .font(.system(size: 12, weight: grp.id == activeGid ? .semibold : .medium))
                                .foregroundStyle(grp.id == activeGid ? p.text.swiftUIColor : p.muted.swiftUIColor)
                        }
                    }

                    Spacer()

                    if let currentGroup = crumbs.last {
                        TBChromeIconButton(
                            systemImage: "slider.horizontal.3",
                            tooltip: "Edit Group Settings",
                            palette: p,
                            width: 26,
                            height: 24,
                            iconSize: 11
                        ) {
                            state.editingGroup = currentGroup
                            state.newGroupSheetVisible = true
                        }
                    }
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 8)
                .background(p.rail.swiftUIColor)
                .overlay(Rectangle().frame(height: 1).foregroundStyle(p.border.swiftUIColor), alignment: .bottom)
            }

            if visibleGroups.isEmpty && visibleHosts.isEmpty {
                VStack(spacing: 12) {
                    Spacer()
                    Image(systemName: state.activeGroupId == nil ? "server.rack" : "folder")
                        .font(.system(size: 30))
                        .foregroundStyle(p.subtle.swiftUIColor)
                    Text(
                        isSearching
                            ? "No groups or hosts matching \"\(state.searchQuery)\""
                            : (state.activeGroupId == nil ? "No saved hosts in this vault yet" : "This group is empty")
                    )
                    .font(.system(size: 14, weight: .semibold))
                    .foregroundStyle(p.text.swiftUIColor)
                    Text("Create a group to organize servers, add an SSH/RDP/Mosh/Serial host, or import existing connections.")
                        .font(.system(size: 12))
                        .foregroundStyle(p.muted.swiftUIColor)
                        .multilineTextAlignment(.center)
                        .frame(maxWidth: 420)
                    HStack(spacing: 8) {
                        Button {
                            state.editingGroup = nil
                            state.newGroupSheetVisible = true
                        } label: {
                            Label("New Group", systemImage: "folder.badge.plus")
                        }
                        .buttonStyle(TBOutlineButtonStyle(palette: p))

                        Button {
                            state.importSheetVisible = true
                        } label: {
                            Label("Import Connections…", systemImage: "square.and.arrow.down")
                        }
                        .buttonStyle(TBOutlineButtonStyle(palette: p))

                        Button {
                            state.editingHost = nil
                            state.newHostSheetVisible = true
                        } label: {
                            Label("New Host Connection", systemImage: "plus")
                        }
                        .buttonStyle(TBPrimaryEmeraldButtonStyle())
                    }
                    .padding(.top, 4)
                    Spacer()
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .contentShape(Rectangle())
                .contextMenu { hostsEmptyAreaContextMenu() }
            } else {
                GeometryReader { geo in
                    ScrollView {
                        VStack(alignment: .leading, spacing: 20) {
                            // GROUPS Section (Termius-Style Cards Grid — Drag Hosts onto Groups; Ctrl+Drop Duplicates)
                            if !visibleGroups.isEmpty {
                                VStack(alignment: .leading, spacing: 10) {
                                    HStack(spacing: 6) {
                                        Text("GROUPS")
                                            .font(.system(size: 10.5, weight: .bold))
                                            .tracking(0.6)
                                            .foregroundStyle(p.muted.swiftUIColor)
                                        Text("\(visibleGroups.count)")
                                            .font(.system(size: 10, weight: .semibold, design: .monospaced))
                                            .foregroundStyle(p.subtle.swiftUIColor)
                                            .padding(.horizontal, 6)
                                            .padding(.vertical, 1.5)
                                            .background(p.panel.swiftUIColor)
                                            .clipShape(Capsule())
                                        Spacer()
                                    }

                                    LazyVGrid(
                                        columns: [GridItem(.adaptive(minimum: 300, maximum: 440), spacing: 12)],
                                        spacing: 12
                                    ) {
                                        ForEach(visibleGroups) { grp in
                                            TBGroupCard(
                                                group: grp,
                                                hostCount: state.recursiveHostCount(in: grp.id),
                                                subgroupCount: state.childSubgroupCount(in: grp.id),
                                                palette: p,
                                                onOpen: {
                                                    state.searchQuery = ""
                                                    state.activeGroupId = grp.id
                                                },
                                                onNewHost: {
                                                    state.activeGroupId = grp.id
                                                    state.editingHost = nil
                                                    state.newHostSheetVisible = true
                                                },
                                                onNewSubgroup: {
                                                    state.activeGroupId = grp.id
                                                    state.editingGroup = nil
                                                    state.newGroupSheetVisible = true
                                                },
                                                onEdit: {
                                                    state.editingGroup = grp
                                                    state.newGroupSheetVisible = true
                                                },
                                                onDelete: {
                                                    state.deleteGroup(id: grp.id)
                                                },
                                                onDropHost: { hostId, shouldCopy in
                                                    if shouldCopy {
                                                        state.duplicateHost(hostId, intoGroupId: grp.id, useSourceGroup: false)
                                                    } else {
                                                        state.moveHost(hostId, toGroupId: grp.id)
                                                    }
                                                }
                                            )
                                        }
                                    }
                                }
                            }

                            // HOSTS Section (Termius-Style Cards Grid by default, or List)
                            if !visibleHosts.isEmpty {
                                VStack(alignment: .leading, spacing: 10) {
                                    HStack(spacing: 6) {
                                        Text("HOSTS")
                                            .font(.system(size: 10.5, weight: .bold))
                                            .tracking(0.6)
                                            .foregroundStyle(p.muted.swiftUIColor)
                                        Text("\(visibleHosts.count)")
                                            .font(.system(size: 10, weight: .semibold, design: .monospaced))
                                            .foregroundStyle(p.subtle.swiftUIColor)
                                            .padding(.horizontal, 6)
                                            .padding(.vertical, 1.5)
                                            .background(p.panel.swiftUIColor)
                                            .clipShape(Capsule())
                                        Spacer()
                                    }

                                    if state.hostsViewMode == .cards {
                                        LazyVGrid(
                                            columns: [GridItem(.adaptive(minimum: 330, maximum: 520), spacing: 12)],
                                            spacing: 12
                                        ) {
                                            ForEach(visibleHosts) { host in
                                                TBHostGridCard(
                                                    host: host,
                                                    groupLabel: isSearching ? state.groupDisplayName(for: host) : nil,
                                                    allGroups: state.groups,
                                                    isSelected: state.selectedHostID == host.id,
                                                    isConnected: isHostConnected(host.id),
                                                    palette: p,
                                                    onSelect: { state.selectedHostID = host.id },
                                                    onDetails: { state.inspectingHost = host },
                                                    onConnect: { state.openHostTab(host) },
                                                    onSftp: { state.openSftpTab(host: host) },
                                                    onEdit: {
                                                        state.editingHost = host
                                                        state.newHostSheetVisible = true
                                                    },
                                                    onDuplicate: {
                                                        state.duplicateHost(host.id)
                                                    },
                                                    onMoveToGroup: { targetGid in
                                                        state.moveHost(host.id, toGroupId: targetGid)
                                                    },
                                                    onDuplicateToGroup: { targetGid in
                                                        state.duplicateHost(host.id, intoGroupId: targetGid, useSourceGroup: false)
                                                    },
                                                    onDelete: { state.deleteHost(id: host.id) }
                                                )
                                            }
                                        }
                                    } else {
                                        LazyVStack(spacing: 8) {
                                            ForEach(visibleHosts) { host in
                                                TBHostDirectoryCard(
                                                    host: host,
                                                    groupLabel: state.groupDisplayName(for: host),
                                                    allGroups: state.groups,
                                                    isSelected: state.selectedHostID == host.id,
                                                    isConnected: isHostConnected(host.id),
                                                    palette: p,
                                                    onSelect: { state.selectedHostID = host.id },
                                                    onDetails: { state.inspectingHost = host },
                                                    onConnect: { state.openHostTab(host) },
                                                    onSftp: { state.openSftpTab(host: host) },
                                                    onEdit: {
                                                        state.editingHost = host
                                                        state.newHostSheetVisible = true
                                                    },
                                                    onDuplicate: {
                                                        state.duplicateHost(host.id)
                                                    },
                                                    onMoveToGroup: { targetGid in
                                                        state.moveHost(host.id, toGroupId: targetGid)
                                                    },
                                                    onDuplicateToGroup: { targetGid in
                                                        state.duplicateHost(host.id, intoGroupId: targetGid, useSourceGroup: false)
                                                    },
                                                    onDelete: { state.deleteHost(id: host.id) }
                                                )
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        .padding(16)
                        .frame(maxWidth: .infinity, minHeight: geo.size.height, alignment: .topLeading)
                        .contentShape(Rectangle())
                        .contextMenu { hostsEmptyAreaContextMenu() }
                    }
                }
            }
        }
        .background(p.canvas.swiftUIColor)
    }

    @ViewBuilder
    private func hostsEmptyAreaContextMenu() -> some View {
        Button("New Connection…") {
            state.editingHost = nil
            state.newHostSheetVisible = true
        }
        Button(state.activeGroupId == nil ? "New Folder / Group…" : "New Subfolder…") {
            state.editingGroup = nil
            state.newGroupSheetVisible = true
        }
        Button("New Local Shell") {
            state.openLocalShellTab()
        }
        Button("Import Connections…") {
            state.importSheetVisible = true
        }
        Divider()
        if state.hostsViewMode == .cards {
            Button("Switch to Compact List View") { state.hostsViewMode = .list }
        } else {
            Button("Switch to Card Grid View") { state.hostsViewMode = .cards }
        }
        if let activeGid = state.activeGroupId {
            Divider()
            let crumbs = state.groupBreadcrumbs(for: activeGid)
            Button("Back to Parent Folder") {
                state.activeGroupId = crumbs.dropLast().last?.id
            }
            Button("All Hosts") {
                state.activeGroupId = nil
            }
        }
    }

    // MARK: - Active Terminal Workspace (Auto-Closes Cleanly on Exit)

    private func terminalWorkspaceView(tab: OpenTab, primaryHostID: String) -> some View {
        let p = state.palette
        guard let primaryHost = state.hosts.first(where: { $0.id == primaryHostID }) ?? state.hosts.first else {
            return AnyView(vaultsContentPanel)
        }
        let primaryKey = "\(tab.id)-primary"
        if primaryHost.protocolKind == .rdp {
            return AnyView(rdpWorkspaceView(primaryKey: primaryKey, host: primaryHost))
        }
        let primaryBackend = getOrCreateBackend(key: primaryKey, host: primaryHost)
        let splitHost = tab.splitHostID.flatMap { sid in state.hosts.first(where: { $0.id == sid }) }
        let useAlertBanner = (primaryHost.environment == .production || primaryHost.environment == .staging)

        return AnyView(VStack(spacing: 0) {
            // Sleek Session Header (Pure-Neutral for Local/Default, Crimson/Amber Safety Banner for Prod/Staging)
            HStack(spacing: 10) {
                HStack(spacing: 6) {
                    Circle()
                        .fill(closedErrors[primaryKey] != nil ? EnvironmentTier.production.accentHex.swiftUIColor : (useAlertBanner ? Color.white : primaryHost.environment.accentHex.swiftUIColor))
                        .frame(width: 7, height: 7)
                    Text(primaryHost.environment.badgeTitle)
                        .font(.system(size: 10, weight: .bold, design: .monospaced))
                        .foregroundStyle(useAlertBanner ? .white : primaryHost.environment.accentHex.swiftUIColor)
                        .padding(.horizontal, 6)
                        .padding(.vertical, 2)
                        .background(useAlertBanner ? Color.white.opacity(0.16) : primaryHost.environment.accentHex.swiftUIColor.opacity(0.14))
                        .clipShape(RoundedRectangle(cornerRadius: 4, style: .continuous))
                    Text("\(primaryHost.protocolKind.rawValue) · \(primaryHost.username.isEmpty ? NSUserName() : primaryHost.username)@\(primaryHost.address)")
                        .font(.system(size: 11.5, weight: .medium, design: .monospaced))
                        .foregroundStyle(useAlertBanner ? .white : p.text.swiftUIColor)
                        .lineLimit(1)
                    if let fp = fingerprints[primaryKey] {
                        Text(fp)
                            .font(.system(size: 10, design: .monospaced))
                            .foregroundStyle(useAlertBanner ? .white.opacity(0.75) : p.muted.swiftUIColor)
                            .lineLimit(1)
                    }
                }

                Spacer()

                HStack(spacing: 5) {
                    if primaryHost.protocolKind == .ssh {
                        TBChromeIconButton(
                            systemImage: "folder",
                            tooltip: "Open Dual-Pane SFTP Browser",
                            palette: p,
                            width: 26,
                            height: 24,
                            iconSize: 11
                        ) {
                            state.openSftpTab(host: primaryHost)
                        }
                    }

                    TBChromeIconButton(
                        systemImage: splitHost == nil ? "rectangle.split.2x1" : "rectangle",
                        tooltip: "Split Terminal Pane (⌘D)",
                        palette: p,
                        isActive: splitHost != nil,
                        width: 26,
                        height: 24,
                        iconSize: 11.5
                    ) {
                        state.toggleSplitOnActiveTab()
                    }

                    TBChromeIconButton(
                        systemImage: "dot.radiowaves.left.and.right",
                        tooltip: state.broadcastEnabled ? "Disable MultiExec Broadcast" : "Enable MultiExec Broadcast",
                        palette: p,
                        isActive: state.broadcastEnabled,
                        accent: state.broadcastEnabled ? EnvironmentTier.staging.accentHex.swiftUIColor : nil,
                        width: 26,
                        height: 24,
                        iconSize: 11
                    ) {
                        state.broadcastEnabled.toggle()
                    }

                    Button {
                        state.aiComposerVisible.toggle()
                    } label: {
                        Image(systemName: "sparkles")
                            .font(.system(size: 11, weight: .semibold))
                            .frame(width: 26, height: 24)
                    }
                    .buttonStyle(TBVioletAiButtonStyle(isDark: isDark, isActive: state.aiComposerVisible))
                    .help("Inline AI Shell Composer (⌘⇧K)")
                    .accessibilityLabel("Inline AI Shell Composer")
                }
            }
            .padding(.horizontal, 12)
            .frame(height: 34)
            .background(useAlertBanner ? primaryHost.environment.bannerHex.swiftUIColor : p.toolbar.swiftUIColor)
            .overlay(Rectangle().frame(height: 1).foregroundStyle(useAlertBanner ? primaryHost.environment.accentHex.swiftUIColor.opacity(0.45) : p.border.swiftUIColor), alignment: .bottom)

            // Non-blocking error recovery bar if remote SSH failed with an error
            if let err = closedErrors[primaryKey] {
                HStack(spacing: 10) {
                    Image(systemName: "exclamationmark.triangle.fill")
                        .foregroundStyle(EnvironmentTier.production.accentHex.swiftUIColor)
                    Text("Session ended: \(err)")
                        .font(.system(size: 11.5))
                        .foregroundStyle(p.text.swiftUIColor)
                        .lineLimit(1)
                    Spacer()
                    Button("Reconnect") {
                        closedErrors.removeValue(forKey: primaryKey)
                        backendStore.remove(key: primaryKey)
                        state.showToast("Reconnecting to \(primaryHost.label)…")
                    }
                    .buttonStyle(TBPrimaryEmeraldButtonStyle())
                    Button("Close Tab") {
                        closeTabAndCleanup(id: tab.id)
                    }
                    .buttonStyle(TBOutlineButtonStyle(palette: p))
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 6)
                .background(EnvironmentTier.production.bannerHex.swiftUIColor.opacity(0.28))
                .overlay(Rectangle().frame(height: 1).foregroundStyle(EnvironmentTier.production.accentHex.swiftUIColor.opacity(0.45)), alignment: .bottom)
            }

            // Native CoreText Terminal Canvas (Single or Split)
            if let splitHost {
                let splitKey = "\(tab.id)-split"
                let splitBackend = getOrCreateBackend(key: splitKey, host: splitHost)
                HSplitView {
                    NativeTerminalCanvas(
                        backend: primaryBackend,
                        themeMode: state.themeMode,
                        onFingerprint: { fingerprints[primaryKey] = $0 },
                        onDimensionsChanged: { c, r in paneDimensions[primaryKey] = "\(c)×\(r)" },
                        onSessionClosed: { err in
                            handleSessionClosed(tabID: tab.id, paneKey: primaryKey, isSplit: false, error: err)
                        }
                    )
                    .id(primaryKey)

                    NativeTerminalCanvas(
                        backend: splitBackend,
                        themeMode: state.themeMode,
                        onFingerprint: { fingerprints[splitKey] = $0 },
                        onDimensionsChanged: { c, r in paneDimensions[splitKey] = "\(c)×\(r)" },
                        onSessionClosed: { err in
                            handleSessionClosed(tabID: tab.id, paneKey: splitKey, isSplit: true, error: err)
                        }
                    )
                    .id(splitKey)
                }
            } else {
                NativeTerminalCanvas(
                    backend: primaryBackend,
                    themeMode: state.themeMode,
                    onFingerprint: { fingerprints[primaryKey] = $0 },
                    onDimensionsChanged: { c, r in paneDimensions[primaryKey] = "\(c)×\(r)" },
                    onSessionClosed: { err in
                        handleSessionClosed(tabID: tab.id, paneKey: primaryKey, isSplit: false, error: err)
                    }
                )
                .id(primaryKey)
            }

            // Optional Safe-Mode / MultiExec Broadcast Command Bar (ONLY shown when Broadcast or toggled ON)
            if state.broadcastEnabled || state.showCommandBar {
                HStack(spacing: 8) {
                    Image(systemName: state.broadcastEnabled ? "dot.radiowaves.left.and.right" : "shield.lefthalf.filled")
                        .font(.system(size: 11.5))
                        .foregroundStyle(state.broadcastEnabled ? EnvironmentTier.staging.accentHex.swiftUIColor : p.brandEmerald.swiftUIColor)
                    TextField(
                        state.broadcastEnabled
                            ? "MultiExec Broadcast (Safe-Mode guarded across active panes)…"
                            : "Safe-Mode guarded command bar (Return to send)…",
                        text: $commandInput
                    )
                    .textFieldStyle(.plain)
                    .font(.system(size: 12, design: .monospaced))
                    .onSubmit {
                        let cmd = commandInput
                        guard !cmd.isEmpty else { return }
                        dispatchCommand(cmd, to: primaryHost)
                        commandInput = ""
                    }
                    Button {
                        state.broadcastEnabled = false
                        state.showCommandBar = false
                    } label: {
                        Image(systemName: "xmark")
                            .font(.system(size: 10, weight: .semibold))
                            .foregroundStyle(p.muted.swiftUIColor)
                    }
                    .buttonStyle(.plain)
                    .focusEffectDisabled()
                    .help("Hide Command Bar")
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 7)
                .background(state.broadcastEnabled ? EnvironmentTier.staging.bannerHex.swiftUIColor.opacity(0.25) : p.panel.swiftUIColor)
                .overlay(Rectangle().frame(height: 1).foregroundStyle(p.border.swiftUIColor), alignment: .top)
            }

            // Compact 24px Native Terminal Status Bar
            HStack(spacing: 12) {
                HStack(spacing: 5) {
                    Circle()
                        .fill(closedErrors[primaryKey] != nil ? EnvironmentTier.production.accentHex.swiftUIColor : p.brandEmerald.swiftUIColor)
                        .frame(width: 6, height: 6)
                    Text(closedErrors[primaryKey] != nil ? "Disconnected" : "Connected")
                        .font(.system(size: 10.5, weight: .medium))
                        .foregroundStyle(p.muted.swiftUIColor)
                }
                if let dims = paneDimensions[primaryKey] {
                    Text(dims)
                        .font(.system(size: 10.5, design: .monospaced))
                        .foregroundStyle(p.subtle.swiftUIColor)
                }
                Text("Safe Mode: \(primaryHost.safeMode.label)")
                    .font(.system(size: 10.5, design: .monospaced))
                    .foregroundStyle(primaryHost.safeMode == .guarded ? EnvironmentTier.production.accentHex.swiftUIColor : p.subtle.swiftUIColor)

                Spacer()

                if !state.snippets.isEmpty {
                    Menu {
                        ForEach(state.snippets) { s in
                            Button(s.name) { dispatchCommand(s.body, to: primaryHost) }
                        }
                    } label: {
                        HStack(spacing: 4) {
                            Image(systemName: "text.insert").font(.system(size: 10))
                            Text("Snippets").font(.system(size: 10.5))
                        }
                        .foregroundStyle(p.muted.swiftUIColor)
                    }
                    .menuStyle(.borderlessButton)
                    .fixedSize()
                }

                Button {
                    state.showCommandBar.toggle()
                } label: {
                    Image(systemName: "apple.terminal")
                        .font(.system(size: 10.5))
                        .foregroundStyle(state.showCommandBar ? p.brandEmerald.swiftUIColor : p.muted.swiftUIColor)
                }
                .buttonStyle(.plain)
                .focusEffectDisabled()
                .help("Toggle Safe-Mode Command Bar")
            }
            .padding(.horizontal, 12)
            .frame(height: 24)
            .background(p.rail.swiftUIColor)
            .overlay(Rectangle().frame(height: 1).foregroundStyle(p.border.swiftUIColor), alignment: .top)
        })
    }

    @ViewBuilder
    private func rdpWorkspaceView(primaryKey: String, host: SavedHost) -> some View {
        let p = state.palette
        let portString = String(host.port == 0 ? 3389 : host.port)
        let effectiveNla = rdpNlaOverrides[primaryKey] ?? (host.rdpConfig?.enableNla ?? true)
        let effectiveTls = host.rdpConfig?.enableTls ?? true
        let sessionKey = "\(primaryKey)-r\(rdpReconnectToken[primaryKey] ?? 0)"
        let isConnected = rdpConnected[sessionKey] ?? false
        let isClosed = rdpClosed[sessionKey] ?? false
        let errorText = rdpErrors[sessionKey]
        let isRemoteDisconnect = isClosed && (errorText == nil || errorText?.hasPrefix("Remote ") == true)

        VStack(spacing: 0) {
            HStack(spacing: 10) {
                Text("\(host.environment.badgeTitle) · RDP · \(host.username)@\(host.address):\(portString)")
                    .font(.system(size: 11, weight: .semibold, design: .monospaced))
                    .foregroundStyle(.white)
                    .lineLimit(1)
                if let fp = fingerprints[primaryKey] {
                    Text(fp)
                        .font(.system(size: 10, design: .monospaced))
                        .foregroundStyle(.white.opacity(0.8))
                        .lineLimit(1)
                }
                Spacer()
                Text("\(effectiveTls ? "TLS" : "RAW") · \(effectiveNla ? "NLA" : "No-NLA")")
                    .font(.system(size: 10, weight: .bold, design: .monospaced))
                    .foregroundStyle(.white.opacity(0.9))

                Button {
                    state.editingHost = host
                    state.newHostSheetVisible = true
                } label: {
                    Image(systemName: "slider.horizontal.3")
                        .font(.system(size: 10.5, weight: .semibold))
                        .foregroundStyle(.white.opacity(0.9))
                }
                .buttonStyle(.plain)
                .focusEffectDisabled()
                .help("Edit Host Credentials & RDP Settings")

                Button {
                    reconnectRdp(primaryKey: primaryKey, sessionKey: sessionKey, overrideNla: nil)
                } label: {
                    Image(systemName: "arrow.clockwise")
                        .font(.system(size: 10.5, weight: .semibold))
                        .foregroundStyle(.white.opacity(0.9))
                }
                .buttonStyle(.plain)
                .focusEffectDisabled()
                .help("Reconnect RDP Session")
            }
            .padding(.horizontal, 12)
            .frame(height: 28)
            .background(host.environment.bannerHex.swiftUIColor)

            ZStack {
                if let session = backendStore.rdpSession(
                    for: sessionKey,
                    host: host,
                    password: state.hostPassword(for: host.id),
                    overrideNla: rdpNlaOverrides[primaryKey]
                ) {
                    NativeRdpCanvas(session: session) { conn, closed, fp, err in
                        if rdpConnected[sessionKey] != conn { rdpConnected[sessionKey] = conn }
                        if rdpClosed[sessionKey] != closed { rdpClosed[sessionKey] = closed }
                        if let fp, fingerprints[primaryKey] != fp { fingerprints[primaryKey] = fp }
                        if rdpErrors[sessionKey] != err { rdpErrors[sessionKey] = err }
                    }
                    .id(sessionKey)
                }

                if !isConnected {
                    if isClosed || (errorText != nil && !(errorText?.isEmpty ?? true)) {
                        let cardTitle = isRemoteDisconnect ? "RDP Session Disconnected" : "RDP Connection Failed"
                        let cardIcon = isRemoteDisconnect ? "rectangle.portrait.and.arrow.right" : "exclamationmark.triangle.fill"
                        let cardTint = isRemoteDisconnect ? EnvironmentTier.staging.accentHex.swiftUIColor : EnvironmentTier.production.accentHex.swiftUIColor
                        let cardDetail = (errorText?.isEmpty == false ? errorText! : "The remote RDP session was closed.")
                        VStack(alignment: .leading, spacing: 14) {
                            HStack(spacing: 10) {
                                ZStack {
                                    Circle()
                                        .fill(cardTint.opacity(0.16))
                                        .frame(width: 34, height: 34)
                                    Image(systemName: cardIcon)
                                        .font(.system(size: 15))
                                        .foregroundStyle(cardTint)
                                }
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(cardTitle)
                                        .font(.system(size: 14.5, weight: .bold))
                                        .foregroundStyle(p.text.swiftUIColor)
                                    Text("\(host.username)@\(host.address):\(portString)")
                                        .font(.system(size: 11.5, design: .monospaced))
                                        .foregroundStyle(p.muted.swiftUIColor)
                                }
                                Spacer()
                            }

                            ScrollView {
                                Text(cardDetail)
                                    .font(.system(size: 12, design: .monospaced))
                                    .foregroundStyle(p.text.swiftUIColor)
                                    .textSelection(.enabled)
                                    .frame(maxWidth: .infinity, alignment: .leading)
                            }
                            .frame(maxHeight: 170)
                            .padding(12)
                            .background(p.canvas.swiftUIColor)
                            .overlay(RoundedRectangle(cornerRadius: 8, style: .continuous).stroke(p.border.swiftUIColor, lineWidth: 1))
                            .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))

                            HStack(spacing: 8) {
                                Button {
                                    state.editingHost = host
                                    state.newHostSheetVisible = true
                                } label: {
                                    Label("Edit Credentials", systemImage: "key")
                                }
                                .buttonStyle(TBOutlineButtonStyle(palette: p))

                                if effectiveNla && !isRemoteDisconnect {
                                    Button {
                                        reconnectRdp(primaryKey: primaryKey, sessionKey: sessionKey, overrideNla: false)
                                    } label: {
                                        Label("Retry without NLA", systemImage: "shield.slash")
                                    }
                                    .buttonStyle(TBOutlineButtonStyle(palette: p))
                                    .help("Connect using TLS without CredSSP/NLA to sign in at the Windows login screen")
                                }

                                Spacer()

                                Button {
                                    reconnectRdp(primaryKey: primaryKey, sessionKey: sessionKey, overrideNla: nil)
                                } label: {
                                    Label("Reconnect", systemImage: "arrow.clockwise")
                                }
                                .buttonStyle(TBPrimaryEmeraldButtonStyle())
                            }
                        }
                        .padding(20)
                        .frame(maxWidth: 560)
                        .background(p.panel.swiftUIColor)
                        .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous).stroke(p.border.swiftUIColor, lineWidth: 1))
                        .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
                        .shadow(color: Color.black.opacity(0.35), radius: 20, y: 8)
                        .padding(24)
                    } else {
                        VStack(spacing: 12) {
                            ProgressView().controlSize(.regular)
                            Text("Connecting to \(host.address):\(portString)…")
                                .font(.system(size: 13, weight: .semibold))
                                .foregroundStyle(p.text.swiftUIColor)
                            Text("Negotiating X.224 · \(effectiveTls ? "TLS" : "Standard RDP")\(effectiveNla ? " · CredSSP / NLA" : "")")
                                .font(.system(size: 11.5, design: .monospaced))
                                .foregroundStyle(p.muted.swiftUIColor)
                        }
                        .padding(24)
                        .background(p.panel.swiftUIColor)
                        .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous).stroke(p.border.swiftUIColor, lineWidth: 1))
                        .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
                    }
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(Color(white: 0x16 / 255.0))
        }
        .onChange(of: state.hostRevision[host.id] ?? 0) { _, _ in
            reconnectRdp(primaryKey: primaryKey, sessionKey: sessionKey, overrideNla: nil)
        }
    }

    private func reconnectRdp(primaryKey: String, sessionKey: String, overrideNla: Bool?) {
        backendStore.remove(key: sessionKey)
        rdpConnected.removeValue(forKey: sessionKey)
        rdpClosed.removeValue(forKey: sessionKey)
        rdpErrors.removeValue(forKey: sessionKey)
        if let overrideNla {
            rdpNlaOverrides[primaryKey] = overrideNla
        } else {
            rdpNlaOverrides.removeValue(forKey: primaryKey)
        }
        rdpReconnectToken[primaryKey] = (rdpReconnectToken[primaryKey] ?? 0) + 1
    }

    // MARK: - Helpers

    private func handleSessionClosed(tabID: String, paneKey: String, isSplit: Bool, error: String?) {
        if let error, !error.isEmpty {
            closedErrors[paneKey] = error
            return
        }
        // Clean shell / SSH exit (`exit`, `Ctrl+D`, logout): auto-close pane or tab immediately
        backendStore.remove(key: paneKey)
        closedErrors.removeValue(forKey: paneKey)
        fingerprints.removeValue(forKey: paneKey)
        paneDimensions.removeValue(forKey: paneKey)
        if isSplit {
            state.closeSplitPane(tabID: tabID)
        } else {
            backendStore.remove(key: "\(tabID)-split")
            state.closeTab(id: tabID)
        }
    }

    private func closeTabAndCleanup(id: String) {
        backendStore.remove(key: "\(id)-primary")
        backendStore.remove(key: "\(id)-split")
        closedErrors.removeValue(forKey: "\(id)-primary")
        closedErrors.removeValue(forKey: "\(id)-split")
        fingerprints.removeValue(forKey: "\(id)-primary")
        fingerprints.removeValue(forKey: "\(id)-split")
        paneDimensions.removeValue(forKey: "\(id)-primary")
        paneDimensions.removeValue(forKey: "\(id)-split")
        state.closeTab(id: id)
    }

    private func isHostConnected(_ hostID: String) -> Bool {
        state.openTabs.contains { tab in
            if case let .terminal(hid) = tab.kind {
                return hid == hostID || tab.splitHostID == hostID
            }
            return false
        }
    }

    private func iconForTab(_ tab: OpenTab) -> String {
        switch tab.kind {
        case .vaults: return "square.grid.2x2"
        case .sftp: return "folder"
        case .portForwarding: return "point.3.connected.trianglepath.dotted"
        case let .terminal(hostID):
            return state.hosts.first(where: { $0.id == hostID })?.protocolKind.systemImage ?? "terminal"
        }
    }

    private func userInitials(from text: String) -> String {
        let parts = text.split(whereSeparator: { $0 == " " || $0 == "@" || $0 == "." }).prefix(2)
        let joined = parts.compactMap { $0.first.map(String.init) }.joined().uppercased()
        return joined.isEmpty ? "TB" : joined
    }

    private func getOrCreateBackend(key: String, host: SavedHost) -> LiveTerminalBackend {
        backendStore.backend(
            for: key,
            host: host,
            password: state.hostPassword(for: host.id),
            keyPem: state.hostKeyPem(for: host.id)
        )
    }

    private func activeTerminalHost() -> SavedHost? {
        guard let tab = state.openTabs.first(where: { $0.id == state.activeTabID }),
              case let .terminal(hostID) = tab.kind
        else { return state.hosts.first }
        return state.hosts.first(where: { $0.id == hostID })
    }

    private func dispatchCommand(_ cmd: String, to host: SavedHost?) {
        guard let host else { return }
        let sendBlock: @MainActor () -> Void = {
            if state.broadcastEnabled {
                for b in backendStore.backends.values {
                    b.write(cmd + "\n")
                }
            } else if let b = backendStore.backends["\(state.activeTabID)-primary"] {
                b.write(cmd + "\n")
            }
        }
        if state.evaluateCommandBeforeSend(cmd, host: host, onApproved: sendBlock) {
            sendBlock()
        }
    }
}

private struct SafeModeSheetItem: Identifiable {
    let id = UUID()
    let info: SafeModeChallengeInfo
}

/// Official Pixel Haven geometric pixel emblem (`https://pixelhaven.mv/brand/pixel-haven-logo.svg`).
struct PixelHavenLogoMark: View {
    var body: some View {
        Canvas { ctx, size in
            let s = min(size.width, size.height) / 148.0
            let ox = (size.width - 148.0 * s) / 2.0 - 26.0 * s
            let oy = (size.height - 148.0 * s) / 2.0 - 26.0 * s

            func colorFromHex(_ hex: UInt32) -> Color {
                Color(
                    red: Double((hex >> 16) & 0xFF) / 255.0,
                    green: Double((hex >> 8) & 0xFF) / 255.0,
                    blue: Double(hex & 0xFF) / 255.0
                )
            }
            func rect(_ x: Double, _ y: Double, _ w: Double, _ h: Double, _ hex: UInt32) {
                let r = CGRect(x: ox + x * s, y: oy + y * s, width: w * s, height: h * s)
                ctx.fill(Path(r), with: .color(colorFromHex(hex)))
            }
            func tri(_ p1: (Double, Double), _ p2: (Double, Double), _ p3: (Double, Double), _ hex: UInt32) {
                var p = Path()
                p.move(to: CGPoint(x: ox + p1.0 * s, y: oy + p1.1 * s))
                p.addLine(to: CGPoint(x: ox + p2.0 * s, y: oy + p2.1 * s))
                p.addLine(to: CGPoint(x: ox + p3.0 * s, y: oy + p3.1 * s))
                p.closeSubpath()
                ctx.fill(p, with: .color(colorFromHex(hex)))
            }

            rect(86.7, 46.8, 26.65, 26.65, 0xFF3366)
            tri((86.7, 46.8), (86.7, 73.45), (60.05, 73.45), 0xFF6663)
            rect(60.05, 73.45, 26.65, 26.65, 0xFF9968)
            rect(33.4, 100.1, 26.65, 26.65, 0xFFCB30)
            rect(140.0, 73.45, 26.65, 26.65, 0x32CCFE)
            rect(113.35, 100.1, 26.65, 26.65, 0x2DD7CE)
            rect(86.7, 126.75, 26.65, 26.65, 0x21AA52)
            tri((113.35, 126.75), (140.0, 126.75), (113.35, 153.4), 0x1FB79F)
        }
    }
}
#endif
