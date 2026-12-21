#if os(macOS)
import AppKit
import CTermBaseFFI
import SwiftUI
import TermBaseKit

final class TermBaseAppDelegate: NSObject, NSApplicationDelegate {
    weak var state: TermBaseAppState?

    func application(_ application: NSApplication, open urls: [URL]) {
        for url in urls where url.scheme == "app.termbase" {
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
                    appState.refreshAuthProviders()
                    if appState.accessToken != nil {
                        appState.refreshCloudAccount()
                    }
                }
        }
        .commands {
            CommandMenu("TermBase") {
                Button("Command Palette") { appState.commandPaletteVisible.toggle() }
                    .keyboardShortcut("k", modifiers: .command)
                Button("Inline AI Shell Composer") { appState.aiComposerVisible.toggle() }
                    .keyboardShortcut("k", modifiers: [.command, .shift])
                Button("New Host") {
                    appState.editingHost = nil
                    appState.newHostSheetVisible = true
                }
                .keyboardShortcut("n", modifiers: .command)
                Button("Import Connections…") {
                    appState.importSheetVisible = true
                }
                .keyboardShortcut("i", modifiers: [.command, .shift])
                Button("Split Active Terminal") { appState.toggleSplitOnActiveTab() }
                    .keyboardShortcut("d", modifiers: .command)
                Button("Vaults Launcher") { appState.activeTabID = "vaults" }
                    .keyboardShortcut("1", modifiers: .command)
                Button("Account & Orgs") { appState.accountModalVisible = true }
                    .keyboardShortcut(",", modifiers: .command)
                Button("Close Active Tab") { appState.closeActiveTab() }
                    .keyboardShortcut("w", modifiers: .command)
            }
        }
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

    func rdpSession(for key: String, host: SavedHost, password: String?) -> NativeRDPSession? {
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
            enableNla: cfg.enableNla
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

struct MacWorkspaceRootView: View {
    @Bindable var state: TermBaseAppState
    @State private var backendStore = TerminalBackendStore()
    @State private var fingerprints: [String: String] = [:]
    @State private var commandInput: String = ""

    var body: some View {
        let p = state.palette
        VStack(spacing: 0) {
            // Top Horizontal Tab Strip (36px pure neutral)
            HStack(spacing: 6) {
                tabButton(id: "vaults", title: "Vaults", accent: p.brandEmerald, closeable: false)
                Button {
                    if let url = URL(string: "https://pixelhaven.mv/") {
                        NSWorkspace.shared.open(url)
                    }
                } label: {
                    HStack(spacing: 4) {
                        PixelHavenLogoMark().frame(width: 13, height: 13)
                        Text("by")
                            .foregroundStyle(p.muted.swiftUIColor)
                        Text("Pixel Haven")
                            .fontWeight(.semibold)
                            .foregroundStyle(p.text.swiftUIColor)
                    }
                    .font(.system(size: 10.5))
                    .padding(.horizontal, 8)
                    .padding(.vertical, 3)
                    .background(p.toolbar.swiftUIColor)
                    .overlay(Capsule().stroke(p.border.swiftUIColor, lineWidth: 1))
                    .clipShape(Capsule())
                }
                .buttonStyle(.plain)
                .help("Visit pixelhaven.mv")
                Divider().frame(height: 16).overlay(p.border.swiftUIColor)
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 4) {
                        ForEach(state.openTabs) { tab in
                            tabButton(id: tab.id, title: tab.title, accent: tab.environment.accentHex, closeable: true)
                        }
                    }
                }
                Spacer()
                Button {
                    state.themeMode = state.themeMode == .dark ? .light : .dark
                } label: {
                    Image(systemName: state.themeMode == .dark ? "sun.max" : "moon")
                        .font(.system(size: 11))
                        .foregroundStyle(p.muted.swiftUIColor)
                }
                .buttonStyle(.plain)
                .help("Toggle pure-neutral dark/light theme")

                Button("⌘K") { state.commandPaletteVisible.toggle() }
                    .buttonStyle(.plain)
                    .font(.system(size: 11, design: .monospaced))
                    .padding(.horizontal, 7)
                    .padding(.vertical, 3)
                    .background(p.toolbar.swiftUIColor)
                    .clipShape(RoundedRectangle(cornerRadius: 4))

                Button(state.account?.displayName ?? (state.isSignedIn ? "Account" : "Sign In")) { state.accountModalVisible = true }
                    .buttonStyle(.plain)
                    .font(.system(size: 11))
                    .foregroundStyle(state.isSignedIn ? p.brandEmerald.swiftUIColor : p.muted.swiftUIColor)

                Text(state.syncStatusText)
                    .font(.system(size: 10, design: .monospaced))
                    .foregroundStyle(p.brandEmerald.swiftUIColor)
            }
            .padding(.horizontal, 10)
            .frame(height: 36)
            .background(p.rail.swiftUIColor)
            .overlay(Rectangle().frame(height: 1).foregroundStyle(p.border.swiftUIColor), alignment: .bottom)

            if let toast = state.statusToast {
                HStack {
                    Text(toast).font(.system(size: 11, design: .monospaced)).foregroundStyle(p.text.swiftUIColor)
                    Spacer()
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 4)
                .background(p.toolbar.swiftUIColor)
                .overlay(Rectangle().frame(height: 1).foregroundStyle(p.border.swiftUIColor), alignment: .bottom)
            }

            activeTabBody
        }
        .background(p.canvas.swiftUIColor)
        .foregroundStyle(p.text.swiftUIColor)
        .sheet(isPresented: $state.newHostSheetVisible) {
            HostEditorSheet(state: state, existing: state.editingHost)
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
        .sheet(isPresented: $state.accountModalVisible) {
            AccountModalSheet(state: state)
        }
        .sheet(item: Binding(
            get: { state.pendingSafeModeChallenge.map { SafeModeSheetItem(info: $0) } },
            set: { if $0 == nil { state.pendingSafeModeChallenge = nil; state.pendingSafeModeAction = nil } }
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
                        Button("Cancel") {
                            state.pendingSafeModeChallenge = nil
                            state.pendingSafeModeAction = nil
                        }
                        Button(item.info.requiresBiometric ? "Touch ID · Authenticate & Run" : "Confirm & Run") {
                            state.approveSafeModeChallenge(item.info)
                        }
                        .tint(EnvironmentTier.production.accentHex.swiftUIColor)
                    }
                }
                .padding(14)
            }
            .frame(width: 480)
            .background(p.panel.swiftUIColor)
        }
        .alert("Close Active Remote Sessions?", isPresented: $state.showCloseWindowConfirm) {
            Button("Cancel", role: .cancel) {}
            Button("Disconnect & Close", role: .destructive) {
                state.teardownAllRuntimeResources()
                backendStore.removeAll()
                state.openTabs.removeAll()
                state.activeTabID = "vaults"
            }
        } message: {
            Text("Post-disconnect teardown hooks and active SSH tunnels will close cleanly.")
        }
    }

    @ViewBuilder
    private var activeTabBody: some View {
        if state.activeTabID == "vaults" {
            vaultsView
        } else if let tab = state.openTabs.first(where: { $0.id == state.activeTabID }) {
            switch tab.kind {
            case .vaults:
                vaultsView
            case let .sftp(hostID):
                SftpBrowserPanel(state: state, initialHostId: hostID)
            case .portForwarding:
                PortForwardingPanel(state: state)
            case let .terminal(hostID):
                terminalWorkspaceView(tab: tab, primaryHostID: hostID)
            }
        } else {
            vaultsView
        }
    }

    @ViewBuilder
    private func tabButton(id: String, title: String, accent: TBRGBColor, closeable: Bool) -> some View {
        let p = state.palette
        let isActive = state.activeTabID == id
        HStack(spacing: 4) {
            Button {
                state.activeTabID = id
            } label: {
                Text(title)
                    .font(.system(size: 12, weight: isActive ? .semibold : .regular))
                    .foregroundStyle(isActive ? p.text.swiftUIColor : p.muted.swiftUIColor)
            }
            .buttonStyle(.plain)
            if closeable {
                Button {
                    backendStore.remove(key: "\(id)-primary")
                    backendStore.remove(key: "\(id)-split")
                    state.closeTab(id: id)
                } label: {
                    Image(systemName: "xmark")
                        .font(.system(size: 8, weight: .bold))
                        .foregroundStyle(p.muted.swiftUIColor)
                }
                .buttonStyle(.plain)
            }
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 5)
        .background(isActive ? p.activeTab.swiftUIColor : .clear)
        .overlay(Rectangle().frame(height: 2).foregroundStyle(isActive ? accent.swiftUIColor : .clear), alignment: .top)
        .clipShape(RoundedRectangle(cornerRadius: 5))
    }

    private var vaultsView: some View {
        let p = state.palette
        return HStack(spacing: 0) {
            // Left Rail (216px pure neutral)
            VStack(alignment: .leading, spacing: 6) {
                Menu {
                    Button {
                        state.selectWorkspace(scope: "personal", name: "Personal Vault", role: .owner)
                    } label: {
                        Label(
                            state.activeVaultScope == "personal" ? "✓ Personal Vault" : "Personal Vault",
                            systemImage: "person.crop.circle"
                        )
                    }

                    if !state.orgs.isEmpty {
                        Divider()
                        Section("Organizations") {
                            ForEach(state.orgs) { org in
                                let scope = "org:\(org.id)"
                                let role = VaultRole(rawValue: org.role.capitalized) ?? .member
                                Button {
                                    state.selectWorkspace(scope: scope, name: org.name, role: role)
                                } label: {
                                    Label(
                                        state.activeVaultScope == scope ? "✓ \(org.name) (\(org.role))" : "\(org.name) (\(org.role))",
                                        systemImage: "building.2"
                                    )
                                }
                            }
                        }
                    }

                    if !state.orgTeams.isEmpty {
                        Divider()
                        Section("Nested Teams") {
                            ForEach(state.orgTeams) { team in
                                let scope = "team:\(team.id)"
                                Button {
                                    state.selectWorkspace(scope: scope, name: team.name, role: state.activeVaultRole)
                                } label: {
                                    Label(
                                        state.activeVaultScope == scope ? "✓ \(team.name)" : team.name,
                                        systemImage: "person.3"
                                    )
                                }
                            }
                        }
                    }

                    Divider()
                    Button {
                        state.activeSection = .orgsAndTeams
                    } label: {
                        Label("Manage Orgs & Teams…", systemImage: "slider.horizontal.3")
                    }
                    Button {
                        state.accountModalVisible = true
                    } label: {
                        Label(state.isSignedIn ? "Account & Sync…" : "Sign In for Team Vaults…", systemImage: "person.badge.key")
                    }
                } label: {
                    HStack(spacing: 8) {
                        Image(systemName: state.activeVaultScope.hasPrefix("org:") ? "building.2" : (state.activeVaultScope.hasPrefix("team:") ? "person.3" : "person.crop.circle"))
                            .font(.system(size: 12, weight: .semibold))
                            .foregroundStyle(p.brandEmerald.swiftUIColor)
                        VStack(alignment: .leading, spacing: 1) {
                            Text(state.activeVaultName)
                                .font(.system(size: 12, weight: .semibold))
                                .foregroundStyle(p.text.swiftUIColor)
                                .lineLimit(1)
                            Text(state.activeVaultRole.rawValue)
                                .font(.system(size: 10, weight: .medium))
                                .foregroundStyle(p.muted.swiftUIColor)
                        }
                        Spacer(minLength: 4)
                        Image(systemName: "chevron.up.chevron.down")
                            .font(.system(size: 10, weight: .semibold))
                            .foregroundStyle(p.muted.swiftUIColor)
                    }
                    .padding(.horizontal, 9)
                    .padding(.vertical, 7)
                    .background(p.canvas.swiftUIColor)
                    .overlay(RoundedRectangle(cornerRadius: 7).stroke(p.border.swiftUIColor, lineWidth: 1))
                    .clipShape(RoundedRectangle(cornerRadius: 7))
                }
                .menuStyle(.borderlessButton)
                .help("Switch Personal, Organization, or Nested Team vault")
                .padding(.bottom, 4)
                Divider().overlay(p.border.swiftUIColor)
                ForEach(SidebarSection.allCases) { sec in
                    Button {
                        state.activeSection = sec
                    } label: {
                        HStack(spacing: 8) {
                            Image(systemName: sec.systemImage).frame(width: 16)
                            Text(sec.rawValue).font(.system(size: 12))
                            Spacer()
                            if sec == .orgsAndTeams && !state.incomingInvitations.isEmpty {
                                Text("\(state.incomingInvitations.count)")
                                    .font(.system(size: 9, weight: .bold))
                                    .padding(.horizontal, 5).padding(.vertical, 1)
                                    .background(p.brandEmerald.swiftUIColor)
                                    .foregroundStyle(.black)
                                    .clipShape(Capsule())
                            }
                        }
                        .padding(.horizontal, 8)
                        .padding(.vertical, 6)
                        .background(state.activeSection == sec ? p.activeTab.swiftUIColor : .clear)
                        .foregroundStyle(state.activeSection == sec ? p.text.swiftUIColor : p.muted.swiftUIColor)
                        .clipShape(RoundedRectangle(cornerRadius: 5))
                    }
                    .buttonStyle(.plain)
                }
                Spacer()
                Divider().overlay(p.border.swiftUIColor)
                Button("Check for Updates") { state.performOtaCheck() }
                    .buttonStyle(.plain)
                    .font(.system(size: 11))
                otaStatusLine
            }
            .padding(12)
            .frame(width: 216)
            .background(p.panel.swiftUIColor)
            .overlay(Rectangle().frame(width: 1).foregroundStyle(p.border.swiftUIColor), alignment: .trailing)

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
    }

    @ViewBuilder
    private var otaStatusLine: some View {
        let p = state.palette
        switch state.otaState {
        case .idle:
            Text("v\(TermBaseAppState.appVersion) · Ed25519").font(.system(size: 10, design: .monospaced)).foregroundStyle(p.muted.swiftUIColor)
        case .checking:
            Text("Checking signed manifest…").font(.system(size: 10)).foregroundStyle(p.muted.swiftUIColor)
        case let .upToDate(ver):
            Text("✓ Up to date (v\(ver))").font(.system(size: 10)).foregroundStyle(p.brandEmerald.swiftUIColor)
        case let .available(ver, notes, url):
            VStack(alignment: .leading, spacing: 2) {
                Text("Update v\(ver) ready").font(.system(size: 10, weight: .bold)).foregroundStyle(p.brandEmerald.swiftUIColor)
                Text(notes).font(.system(size: 9)).foregroundStyle(p.muted.swiftUIColor).lineLimit(2)
                if let url, let u = URL(string: url) {
                    Button("Download") { NSWorkspace.shared.open(u) }.font(.system(size: 10))
                }
            }
        case let .error(msg):
            Text(msg).font(.system(size: 10)).foregroundStyle(EnvironmentTier.production.accentHex.swiftUIColor).lineLimit(2)
        }
    }

    private var hostsDirectoryPanel: some View {
        let p = state.palette
        return VStack(spacing: 0) {
            HStack(spacing: 10) {
                TextField("Filter hosts, groups, tags…", text: $state.searchQuery)
                    .textFieldStyle(.plain)
                    .padding(8)
                    .background(p.canvas.swiftUIColor)
                    .clipShape(RoundedRectangle(cornerRadius: 6))
                Button("Import…") {
                    state.importSheetVisible = true
                }
                .buttonStyle(.bordered)
                .help("Import hosts & tunnels from Termius, PuTTY, MobaXterm, OpenSSH, Tabby, SecureCRT, Royal TSX, mRemoteNG, Electerm, iTerm2, or .rdp (⌘⇧I)")
                Button("+ New Host") {
                    state.editingHost = nil
                    state.newHostSheetVisible = true
                }
                .buttonStyle(.borderedProminent)
                .tint(p.brandEmerald.swiftUIColor)
            }
            .padding(10)
            .background(p.toolbar.swiftUIColor)
            .overlay(Rectangle().frame(height: 1).foregroundStyle(p.border.swiftUIColor), alignment: .bottom)

            List(state.filteredHosts) { host in
                HStack(spacing: 12) {
                    Text(host.protocolKind.rawValue)
                        .font(.system(size: 10, weight: .bold, design: .monospaced))
                        .frame(width: 48)
                        .padding(.vertical, 3)
                        .background(p.toolbar.swiftUIColor)
                        .clipShape(RoundedRectangle(cornerRadius: 4))
                    VStack(alignment: .leading, spacing: 2) {
                        Text(host.label).font(.system(size: 13, weight: .semibold))
                        Text("\(host.username.isEmpty ? NSUserName() : host.username)@\(host.address)\(host.port > 0 ? ":\(host.port)" : "") · \(host.jumpSummary)")
                            .font(.system(size: 11, design: .monospaced))
                            .foregroundStyle(p.muted.swiftUIColor)
                    }
                    Spacer()
                    Text(host.environment.badgeTitle)
                        .font(.system(size: 9, weight: .bold))
                        .padding(.horizontal, 6).padding(.vertical, 2)
                        .background(host.environment.bannerHex.swiftUIColor)
                        .foregroundStyle(.white)
                        .clipShape(RoundedRectangle(cornerRadius: 4))
                    Button("Edit") {
                        state.editingHost = host
                        state.newHostSheetVisible = true
                    }
                    if host.protocolKind == .ssh {
                        Button("SFTP") { state.openSftpTab(host: host) }
                    }
                    Button("Connect") { state.openHostTab(host) }
                        .buttonStyle(.borderedProminent)
                        .tint(host.environment.accentHex.swiftUIColor)
                }
                .padding(.vertical, 4)
                .listRowBackground(p.canvas.swiftUIColor)
            }
            .scrollContentBackground(.hidden)
        }
        .background(p.canvas.swiftUIColor)
    }

    private func terminalWorkspaceView(tab: OpenTab, primaryHostID: String) -> some View {
        let p = state.palette
        let primaryHost = state.hosts.first(where: { $0.id == primaryHostID }) ?? state.hosts.first!
        let primaryKey = "\(tab.id)-primary"
        if primaryHost.protocolKind == .rdp {
            return AnyView(rdpWorkspaceView(primaryKey: primaryKey, host: primaryHost))
        }
        let primaryBackend = getOrCreateBackend(key: primaryKey, host: primaryHost)
        let splitHost = tab.splitHostID.flatMap { sid in state.hosts.first(where: { $0.id == sid }) }

        return AnyView(VStack(spacing: 0) {
            HStack(spacing: 10) {
                Text("\(primaryHost.environment.badgeTitle) · \(primaryHost.protocolKind.rawValue) · \(primaryHost.username.isEmpty ? NSUserName() : primaryHost.username)@\(primaryHost.address) · Safe Mode: \(primaryHost.safeMode.label)")
                    .font(.system(size: 11, weight: .semibold, design: .monospaced))
                    .foregroundStyle(.white)
                if let fp = fingerprints[primaryKey] {
                    Text(fp).font(.system(size: 10, design: .monospaced)).foregroundStyle(.white.opacity(0.75))
                }
                Spacer()
                Toggle("Broadcast", isOn: $state.broadcastEnabled)
                    .toggleStyle(.checkbox)
                    .font(.system(size: 10))
                    .foregroundStyle(.white)
                Button("Split ⌘D") { state.toggleSplitOnActiveTab() }
                    .buttonStyle(.plain).font(.system(size: 11)).foregroundStyle(.white)
                Button("AI ⌘⇧K") { state.aiComposerVisible.toggle() }
                    .buttonStyle(.plain).font(.system(size: 11)).foregroundStyle(.white)
            }
            .padding(.horizontal, 12)
            .frame(height: 26)
            .background(primaryHost.environment.bannerHex.swiftUIColor)

            if let splitHost {
                let splitKey = "\(tab.id)-split"
                let splitBackend = getOrCreateBackend(key: splitKey, host: splitHost)
                HSplitView {
                    NativeTerminalCanvas(backend: primaryBackend, themeMode: state.themeMode) { fp in
                        fingerprints[primaryKey] = fp
                    }
                    NativeTerminalCanvas(backend: splitBackend, themeMode: state.themeMode) { fp in
                        fingerprints[splitKey] = fp
                    }
                }
            } else {
                NativeTerminalCanvas(backend: primaryBackend, themeMode: state.themeMode) { fp in
                    fingerprints[primaryKey] = fp
                }
            }

            HStack(spacing: 8) {
                TextField(state.broadcastEnabled ? "MultiExec Broadcast (Safe-Mode guarded across active panes)…" : "Safe-Mode guarded command bar (Return to send)…", text: $commandInput)
                    .textFieldStyle(.plain)
                    .font(.system(size: 12, design: .monospaced))
                    .onSubmit {
                        let cmd = commandInput
                        guard !cmd.isEmpty else { return }
                        dispatchCommand(cmd, to: primaryHost)
                        commandInput = ""
                    }
                if !state.snippets.isEmpty {
                    Menu("Snippets") {
                        ForEach(state.snippets) { s in
                            Button(s.name) { dispatchCommand(s.body, to: primaryHost) }
                        }
                    }
                    .frame(width: 90)
                }
            }
            .padding(8)
            .background(p.toolbar.swiftUIColor)
            .overlay(Rectangle().frame(height: 1).foregroundStyle(p.border.swiftUIColor), alignment: .top)
        })
    }

    @ViewBuilder
    private func rdpWorkspaceView(primaryKey: String, host: SavedHost) -> some View {
        let p = state.palette
        VStack(spacing: 0) {
            HStack(spacing: 10) {
                Text("\(host.environment.badgeTitle) · RDP · \(host.username)@\(host.address):\(host.port == 0 ? 3389 : host.port)")
                    .font(.system(size: 11, weight: .semibold, design: .monospaced))
                    .foregroundStyle(.white)
                if let fp = fingerprints[primaryKey] {
                    Text(fp).font(.system(size: 10, design: .monospaced)).foregroundStyle(.white.opacity(0.8))
                }
                Spacer()
                Text("\((host.rdpConfig?.enableTls ?? true) ? "TLS" : "RAW") · \((host.rdpConfig?.enableNla ?? true) ? "NLA" : "No-NLA")")
                    .font(.system(size: 10, weight: .bold, design: .monospaced))
                    .foregroundStyle(.white.opacity(0.9))
            }
            .padding(.horizontal, 12)
            .frame(height: 26)
            .background(host.environment.bannerHex.swiftUIColor)

            if let session = backendStore.rdpSession(for: primaryKey, host: host, password: state.hostPassword(for: host.id)) {
                NativeRdpCanvas(session: session) { _, fp, _ in
                    if let fp { fingerprints[primaryKey] = fp }
                }
            } else {
                Text("Could not initialize pure-Rust RDP runtime.")
                    .font(.system(size: 13, design: .monospaced))
                    .foregroundStyle(p.muted.swiftUIColor)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .background(p.canvas.swiftUIColor)
            }
        }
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
