import SwiftUI
import TermBaseKit

/// iOS & iPadOS universal SwiftUI shell over shared `TermBaseKit` + `libtb_ffi.a`,
/// featuring the customizable Extra Keys accessory bar above the software keyboard.
public struct MobileRootView: View {
    @Bindable public var state: TermBaseAppState
    @State private var stickyCtrl = false
    @State private var stickyAlt = false

    public init(state: TermBaseAppState) {
        self.state = state
    }

    public var body: some View {
        let p = state.palette
        VStack(spacing: 0) {
            // Environment Banner
            HStack {
                Text("PRODUCTION · deploy@prod-api-01")
                    .font(.system(size: 12, weight: .semibold, design: .monospaced))
                    .foregroundStyle(.white)
                Spacer()
                Text("Face ID Guard")
                    .font(.system(size: 11, design: .monospaced))
                    .foregroundStyle(.white.opacity(0.85))
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 8)
            .background(EnvironmentTier.production.bannerHex.swiftUIColor)

            // Native terminal area
            ScrollView {
                VStack(alignment: .leading, spacing: 6) {
                    Text("TermBase iOS Native · Metal/CoreText · Suite tb1")
                        .foregroundStyle(p.muted.swiftUIColor)
                    Text("deploy@prod-api-01:~$ uptime")
                        .foregroundStyle(p.brandEmerald.swiftUIColor)
                    Text("up 42 days, 11:08, load avg: 0.14, 0.18, 0.12")
                        .foregroundStyle(p.text.swiftUIColor)
                }
                .font(.system(size: 13, design: .monospaced))
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(12)
            }
            .background(p.canvas.swiftUIColor)

            // Customizable Extra Keys Accessory Bar
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 6) {
                    extraKey("Esc")
                    extraKey("Tab")
                    extraKey("Ctrl", active: stickyCtrl) { stickyCtrl.toggle() }
                    extraKey("Alt", active: stickyAlt) { stickyAlt.toggle() }
                    extraKey("|")
                    extraKey("/")
                    extraKey("-")
                    extraKey("~")
                    extraKey("←")
                    extraKey("↑")
                    extraKey("↓")
                    extraKey("→")
                }
                .padding(.horizontal, 8)
                .padding(.vertical, 6)
            }
            .background(p.panel.swiftUIColor)
            .overlay(Rectangle().frame(height: 1).foregroundStyle(p.border.swiftUIColor), alignment: .top)
        }
    }

    @ViewBuilder
    private func extraKey(_ label: String, active: Bool = false, action: @escaping () -> Void = {}) -> some View {
        let p = state.palette
        Button(action: action) {
            Text(label)
                .font(.system(size: 12, weight: .medium, design: .monospaced))
                .foregroundStyle(active ? p.brandEmerald.swiftUIColor : p.text.swiftUIColor)
                .padding(.horizontal, 10)
                .padding(.vertical, 6)
                .background(p.toolbar.swiftUIColor)
                .overlay(RoundedRectangle(cornerRadius: 6).stroke(active ? p.brandEmerald.swiftUIColor : p.border.swiftUIColor, lineWidth: 1))
                .clipShape(RoundedRectangle(cornerRadius: 6))
        }
        .buttonStyle(.plain)
    }
}
