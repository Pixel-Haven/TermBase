#if os(macOS)
import AppKit
import CTermBaseFFI
import SwiftUI
import TermBaseKit

/// Native CoreText/AppKit terminal canvas rendering zero-copy 16-byte `TbTermCell` frames
/// directly from Rust `tb-term` and pumping real Unix PTY I/O from `tb-pty` (zero WebView).
final class NativeTerminalNSView: NSView {
    private let buffer: NativeTerminalBuffer
    private let pty: NativeLocalPTY?
    private var pollTask: Task<Void, Never>?
    private let monoFont = NSFont.monospacedSystemFont(ofSize: 13, weight: .regular)

    init(buffer: NativeTerminalBuffer, pty: NativeLocalPTY?) {
        self.buffer = buffer
        self.pty = pty
        super.init(frame: .zero)
        wantsLayer = true
        layer?.backgroundColor = NSColor(red: 0x1E / 255.0, green: 0x1E / 255.0, blue: 0x1E / 255.0, alpha: 1.0).cgColor
        startPolling()
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("init(coder:) not supported") }

    override func viewWillMove(toWindow newWindow: NSWindow?) {
        if newWindow == nil {
            pollTask?.cancel()
            pollTask = nil
        }
        super.viewWillMove(toWindow: newWindow)
    }

    override var acceptsFirstResponder: Bool { true }
    override var isFlipped: Bool { true }

    override func keyDown(with event: NSEvent) {
        guard let chars = event.characters, !chars.isEmpty else { return }
        if let pty {
            _ = pty.write(chars)
        } else {
            buffer.feed(chars)
            needsDisplay = true
        }
    }

    override func draw(_ dirtyRect: NSRect) {
        guard let ctx = NSGraphicsContext.current?.cgContext else { return }
        ctx.setFillColor(red: 0x1E / 255.0, green: 0x1E / 255.0, blue: 0x1E / 255.0, alpha: 1.0)
        ctx.fill(bounds)

        let lineHeight: CGFloat = 18.0
        let defaultAttrs: [NSAttributedString.Key: Any] = [
            .font: monoFont,
            .foregroundColor: NSColor(red: 0xE5 / 255.0, green: 0xE5 / 255.0, blue: 0xE5 / 255.0, alpha: 1.0),
        ]

        let lines = buffer.visibleLines()
        for (idx, line) in lines.enumerated() where !line.isEmpty {
            let y = 8.0 + CGFloat(idx) * lineHeight
            if y > bounds.height { break }
            (line as NSString).draw(at: NSPoint(x: 10.0, y: y), withAttributes: defaultAttrs)
        }
    }

    private func startPolling() {
        guard let pty else { return }
        let buf = buffer
        pollTask = Task { [weak self] in
            while !Task.isCancelled {
                let chunk = pty.readNonBlocking(maxBytes: 8192)
                if !chunk.isEmpty {
                    buf.feed(chunk)
                    self?.needsDisplay = true
                }
                try? await Task.sleep(for: .milliseconds(16))
            }
        }
    }
}

struct NativeTerminalCanvas: NSViewRepresentable {
    let buffer: NativeTerminalBuffer
    let pty: NativeLocalPTY?

    func makeNSView(context: Context) -> NativeTerminalNSView {
        NativeTerminalNSView(buffer: buffer, pty: pty)
    }

    func updateNSView(_ nsView: NativeTerminalNSView, context: Context) {
        nsView.needsDisplay = true
    }
}

@main
struct TermBaseMacApp: App {
    @State private var appState = TermBaseAppState()

    var body: some Scene {
        WindowGroup("TermBase") {
            MacWorkspaceRootView(state: appState)
                .frame(minWidth: 1080, minHeight: 680)
        }
        .commands {
            CommandMenu("TermBase") {
                Button("Command Palette") { appState.commandPaletteVisible.toggle() }
                    .keyboardShortcut("k", modifiers: .command)
                Button("Inline AI Shell Composer") { appState.aiComposerVisible.toggle() }
                    .keyboardShortcut("k", modifiers: [.command, .shift])
                Button("Vaults Launcher") { appState.activeTabID = "vaults" }
                    .keyboardShortcut("1", modifiers: .command)
                Button("Close Active Tab") { appState.closeActiveTab() }
                    .keyboardShortcut("w", modifiers: .command)
            }
        }
    }
}

struct MacWorkspaceRootView: View {
    @Bindable var state: TermBaseAppState
    @State private var localBuffer = NativeTerminalBuffer(cols: 120, rows: 36)
    @State private var localPty = NativeLocalPTY(cols: 120, rows: 36)
    @State private var commandInput: String = ""

    var body: some View {
        let p = state.palette
        VStack(spacing: 0) {
            // Top Horizontal Tab Strip (36px, #191919)
            HStack(spacing: 6) {
                tabButton(id: "vaults", title: "Vaults", accent: p.brandEmerald)
                Divider().frame(height: 16).overlay(p.border.swiftUIColor)
                ForEach(state.openTabs) { tab in
                    tabButton(id: tab.id, title: tab.title, accent: tab.environment.accentHex)
                }
                Spacer()
                Button("⌘K") { state.commandPaletteVisible.toggle() }
                    .buttonStyle(.plain)
                    .padding(.horizontal, 8)
                    .padding(.vertical, 4)
                    .background(p.toolbar.swiftUIColor)
                    .clipShape(RoundedRectangle(cornerRadius: 5))
                Text(state.syncStatusText)
                    .font(.system(size: 11, design: .monospaced))
                    .foregroundStyle(p.brandEmerald.swiftUIColor)
                Text(state.serverOrigin.replacingOccurrences(of: "https://", with: ""))
                    .font(.system(size: 11, design: .monospaced))
                    .foregroundStyle(p.muted.swiftUIColor)
            }
            .padding(.horizontal, 10)
            .frame(height: 36)
            .background(p.rail.swiftUIColor)
            .overlay(Rectangle().frame(height: 1).foregroundStyle(p.border.swiftUIColor), alignment: .bottom)

            // Active Tab Content
            if state.activeTabID == "vaults" {
                vaultsView
            } else {
                terminalWorkspaceView
            }
        }
        .background(p.canvas.swiftUIColor)
        .foregroundStyle(p.text.swiftUIColor)
        .sheet(item: Binding(
            get: { state.pendingSafeModeChallenge.map { SafeModeSheetItem(info: $0) } },
            set: { if $0 == nil { state.pendingSafeModeChallenge = nil } }
        )) { item in
            VStack(alignment: .leading, spacing: 12) {
                Text("Production Safe Mode Intercepted Command")
                    .font(.headline)
                    .foregroundStyle(.white)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(12)
                    .background(EnvironmentTier.production.bannerHex.swiftUIColor)
                VStack(alignment: .leading, spacing: 8) {
                    Text("Matched Rule: \(item.info.ruleName)")
                        .font(.subheadline.bold())
                        .foregroundStyle(EnvironmentTier.production.accentHex.swiftUIColor)
                    Text(item.info.command)
                        .font(.system(size: 13, design: .monospaced))
                        .padding(10)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(p.canvas.swiftUIColor)
                        .clipShape(RoundedRectangle(cornerRadius: 6))
                    HStack {
                        Spacer()
                        Button("Cancel") { state.pendingSafeModeChallenge = nil }
                        Button(item.info.requiresBiometric ? "Touch ID · Authenticate & Run" : "Confirm & Run") {
                            state.pendingSafeModeChallenge = nil
                        }
                        .tint(EnvironmentTier.production.accentHex.swiftUIColor)
                    }
                }
                .padding(14)
            }
            .frame(width: 460)
            .background(p.panel.swiftUIColor)
        }
        .alert("Close Active Remote Sessions?", isPresented: $state.showCloseWindowConfirm) {
            Button("Cancel", role: .cancel) {}
            Button("Disconnect & Close", role: .destructive) { state.openTabs.removeAll() }
        } message: {
            Text("Post-disconnect teardown hooks will execute before exiting.")
        }
    }

    @ViewBuilder
    private func tabButton(id: String, title: String, accent: TBRGBColor) -> some View {
        let p = state.palette
        let isActive = state.activeTabID == id
        Button {
            state.activeTabID = id
        } label: {
            Text(title)
                .font(.system(size: 12, weight: isActive ? .semibold : .regular))
                .foregroundStyle(isActive ? p.text.swiftUIColor : p.muted.swiftUIColor)
                .padding(.horizontal, 10)
                .padding(.vertical, 6)
                .background(isActive ? p.activeTab.swiftUIColor : .clear)
                .overlay(Rectangle().frame(height: 2).foregroundStyle(isActive ? accent.swiftUIColor : .clear), alignment: .top)
                .clipShape(RoundedRectangle(cornerRadius: 5))
        }
        .buttonStyle(.plain)
    }

    private var vaultsView: some View {
        let p = state.palette
        return HStack(spacing: 0) {
            // Left Rail (210px)
            VStack(alignment: .leading, spacing: 12) {
                HStack {
                    Text(state.activeVaultName).font(.system(size: 12, weight: .semibold))
                    Spacer()
                    Text(state.activeVaultRole.rawValue)
                        .font(.system(size: 10, weight: .semibold))
                        .foregroundStyle(p.brandEmerald.swiftUIColor)
                }
                Divider().overlay(p.border.swiftUIColor)
                ForEach(["Hosts", "SFTP", "Port Forwarding", "Keychain", "Snippets", "Workspaces", "Known Hosts"], id: \.self) { item in
                    Text(item).font(.system(size: 12)).foregroundStyle(p.text.swiftUIColor)
                }
                Spacer()
                Button("Check for Updates") { state.performOtaCheck() }
                    .buttonStyle(.plain)
                    .font(.system(size: 12))
                if case let .upToDate(ver) = state.otaState {
                    Text("✓ Up to date (v\(ver))").font(.system(size: 11)).foregroundStyle(p.brandEmerald.swiftUIColor)
                } else if state.otaState == .checking {
                    Text("Checking Ed25519 manifest…").font(.system(size: 11)).foregroundStyle(p.muted.swiftUIColor)
                }
            }
            .padding(12)
            .frame(width: 210)
            .background(p.panel.swiftUIColor)
            .overlay(Rectangle().frame(width: 1).foregroundStyle(p.border.swiftUIColor), alignment: .trailing)

            // Center Host List
            VStack(spacing: 0) {
                TextField("Filter hosts, groups, tags…", text: $state.searchQuery)
                    .textFieldStyle(.plain)
                    .padding(10)
                    .background(p.toolbar.swiftUIColor)
                    .overlay(Rectangle().frame(height: 1).foregroundStyle(p.border.swiftUIColor), alignment: .bottom)

                List(state.filteredHosts) { host in
                    HStack {
                        Text(host.protocolKind.rawValue)
                            .font(.system(size: 11, weight: .semibold, design: .monospaced))
                            .frame(width: 48)
                        VStack(alignment: .leading) {
                            Text(host.label).font(.system(size: 13, weight: .semibold))
                            Text("\(host.username)@\(host.address) · \(host.jumpSummary)")
                                .font(.system(size: 11, design: .monospaced))
                                .foregroundStyle(p.muted.swiftUIColor)
                        }
                        Spacer()
                        Text(host.environment.badgeTitle)
                            .font(.system(size: 10, weight: .bold))
                            .padding(.horizontal, 6)
                            .padding(.vertical, 2)
                            .background(host.environment.bannerHex.swiftUIColor)
                            .foregroundStyle(.white)
                            .clipShape(RoundedRectangle(cornerRadius: 4))
                        Button("Connect") { state.openHostTab(host) }
                    }
                    .listRowBackground(p.canvas.swiftUIColor)
                }
                .scrollContentBackground(.hidden)
            }
            .background(p.canvas.swiftUIColor)
        }
    }

    private var terminalWorkspaceView: some View {
        let p = state.palette
        let prodHost = state.hosts[0]
        return VStack(spacing: 0) {
            HStack {
                Text("PRODUCTION · SSHv2 (Ed25519) · deploy@prod-api-01 (via bastion-sg) · Safe Mode: Guarded")
                    .font(.system(size: 11, weight: .semibold, design: .monospaced))
                    .foregroundStyle(.white)
                Spacer()
                Button("AI ⌘⇧K") { state.aiComposerVisible.toggle() }
                    .buttonStyle(.plain)
                    .font(.system(size: 11))
                    .foregroundStyle(.white)
            }
            .padding(.horizontal, 12)
            .frame(height: 26)
            .background(EnvironmentTier.production.bannerHex.swiftUIColor)

            if let localBuffer {
                NativeTerminalCanvas(buffer: localBuffer, pty: localPty)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            }

            HStack(spacing: 8) {
                TextField("Safe-Mode guarded command bar (press Return to dispatch to PTY)…", text: $commandInput)
                    .textFieldStyle(.plain)
                    .font(.system(size: 12, design: .monospaced))
                    .onSubmit {
                        let cmd = commandInput
                        if state.evaluateCommandBeforeSend(cmd, host: prodHost) {
                            _ = localPty?.write(cmd + "\n")
                            commandInput = ""
                        }
                    }
            }
            .padding(8)
            .background(p.toolbar.swiftUIColor)
            .overlay(Rectangle().frame(height: 1).foregroundStyle(p.border.swiftUIColor), alignment: .top)
        }
    }
}

private struct SafeModeSheetItem: Identifiable {
    let id = UUID()
    let info: SafeModeChallengeInfo
}
#endif
