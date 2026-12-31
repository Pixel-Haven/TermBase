#if os(macOS)
import AppKit
import Network
import SwiftUI
import TermBaseKit

// MARK: - QryBase-Caliber 2-Column Host Connection Editor

private enum HostEditorSection: String, CaseIterable, Identifiable {
    case general = "General"
    case authKeys = "Auth & Keys"
    case rdpDisplay = "RDP & Display"
    case jumpProxy = "Jump & Proxy"
    case safeMode = "Safe Mode"
    case startupHooks = "Startup & Hooks"

    var id: String { rawValue }

    var icon: String {
        switch self {
        case .general: return "gearshape"
        case .authKeys: return "key.fill"
        case .rdpDisplay: return "display"
        case .jumpProxy: return "arrow.triangle.branch"
        case .safeMode: return "shield"
        case .startupHooks: return "terminal"
        }
    }
}

private enum HostAuthMethod: String, CaseIterable, Identifiable {
    case password = "Password"
    case privateKey = "Private Key (PEM)"
    case keychainRef = "Saved Keychain Identity"
    case agentOrNone = "SSH Agent / None"

    var id: String { rawValue }
}

struct HostEditorSheet: View {
    @Bindable var state: TermBaseAppState
    let existing: SavedHost?
    @Environment(\.dismiss) private var dismiss

    @State private var selectedSection: HostEditorSection = .general
    @State private var label = ""
    @State private var protocolKind: ConnectionProtocol = .ssh
    @State private var address = ""
    @State private var portText = "22"
    @State private var username = ""
    @State private var groupName = "General"
    @State private var vaultScope = "personal"
    @State private var environment: EnvironmentTier = .local
    @State private var safeMode: SafeModeLevel = .off
    @State private var userCustomizedSafeMode = false
    @State private var tagsText = ""
    @State private var notes = ""

    // Auth & Keys
    @State private var authMethod: HostAuthMethod = .password
    @State private var password = ""
    @State private var showPassword = false
    @State private var keyPem = ""
    @State private var selectedKeychainId = ""

    // RDP & Display
    @State private var rdpDomain = ""
    @State private var rdpWidth = "1280"
    @State private var rdpHeight = "800"
    @State private var rdpEnableTls = true
    @State private var rdpEnableNla = true
    @State private var rdpClipboard = true
    @State private var rdpDynamicResize = true

    // Jump & Hooks
    @State private var jumpSummary = "Direct"
    @State private var agentForwarding = false
    @State private var keepaliveSeconds = 30
    @State private var preConnectHook = ""
    @State private var postDisconnectHook = ""

    // Connection test feedback
    @State private var isTesting = false
    @State private var testFeedback = ""
    @State private var testFailed = false
    @State private var didLoad = false

    private var p: TermBasePalette { state.palette }
    private var isDark: Bool { state.themeMode == .dark }
    private var activeAccent: Color {
        environment == .default ? p.brandEmerald.swiftUIColor : environment.accentHex.swiftUIColor
    }

    private var headerTitle: String {
        let trimmed = label.trimmingCharacters(in: .whitespacesAndNewlines)
        return trimmed.isEmpty ? (existing == nil ? "New Host Connection" : existing!.label) : trimmed
    }

    var body: some View {
        VStack(spacing: 0) {
            HStack(alignment: .top, spacing: 14) {
                sidebarPane
                detailPane
            }
            .padding(.top, 14)
            .padding(.horizontal, 14)
            .padding(.bottom, 10)
            .frame(maxWidth: .infinity, maxHeight: .infinity)

            if !testFeedback.isEmpty {
                HStack(spacing: 8) {
                    Image(systemName: testFailed ? "exclamationmark.triangle.fill" : "checkmark.circle.fill")
                        .font(.system(size: 12))
                        .foregroundStyle(testFailed ? EnvironmentTier.production.accentHex.swiftUIColor : p.brandEmerald.swiftUIColor)
                    Text(testFeedback)
                        .font(.system(size: 11.5))
                        .foregroundStyle(testFailed ? EnvironmentTier.production.accentHex.swiftUIColor : p.text.swiftUIColor)
                        .lineLimit(2)
                    Spacer()
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 8)
                .background(p.toolbar.swiftUIColor)
                .overlay(Rectangle().frame(height: 1).foregroundStyle(p.border.swiftUIColor), alignment: .top)
            }

            Rectangle().fill(p.border.swiftUIColor).frame(height: 1)
            footerBar
        }
        .frame(width: 740, height: 570)
        .background(p.canvas.swiftUIColor)
        .foregroundStyle(p.text.swiftUIColor)
        .tint(p.brandEmerald.swiftUIColor)
        .preferredColorScheme(isDark ? .dark : .light)
        .onAppear { loadInitialStateIfNeeded() }
    }

    // MARK: - Left Recessed Sidebar Card (Matching QryBase)

    private var sidebarPane: some View {
        VStack(alignment: .leading, spacing: 3) {
            ForEach(HostEditorSection.allCases) { section in
                let isSelected = (selectedSection == section)
                Button {
                    selectedSection = section
                } label: {
                    HStack(spacing: 9) {
                        Image(systemName: section.icon)
                            .font(.system(size: 12.5, weight: isSelected ? .semibold : .regular))
                            .foregroundStyle(isSelected ? activeAccent : p.text.swiftUIColor.opacity(0.85))
                            .frame(width: 18, alignment: .center)
                        Text(section.rawValue)
                            .font(.system(size: 13, weight: isSelected ? .medium : .regular))
                            .foregroundStyle(isSelected ? activeAccent : p.text.swiftUIColor)
                        Spacer()
                        if section == .rdpDisplay && protocolKind == .rdp && (rdpEnableTls || rdpEnableNla) {
                            Circle().fill(p.brandEmerald.swiftUIColor).frame(width: 6, height: 6)
                        } else if section == .safeMode && safeMode != .off {
                            Circle().fill(environment.accentHex.swiftUIColor).frame(width: 6, height: 6)
                        } else if section == .startupHooks && (!preConnectHook.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || !postDisconnectHook.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty) {
                            Circle().fill(p.brandEmerald.swiftUIColor).frame(width: 6, height: 6)
                        }
                    }
                    .padding(.horizontal, 10)
                    .padding(.vertical, 7)
                    .background(
                        RoundedRectangle(cornerRadius: 7, style: .continuous)
                            .fill(isSelected ? activeAccent.opacity(isDark ? 0.16 : 0.13) : Color.clear)
                    )
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
            }
            Spacer()
        }
        .padding(8)
        .frame(width: 196)
        .frame(maxHeight: .infinity)
        .background(p.rail.swiftUIColor)
        .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).stroke(p.border.swiftUIColor, lineWidth: 1))
        .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
    }

    // MARK: - Right Scrollable Grouped Settings Pane

    private var detailPane: some View {
        VStack(alignment: .leading, spacing: 0) {
            VStack(alignment: .leading, spacing: 2) {
                Text(headerTitle)
                    .font(.system(size: 15, weight: .bold))
                    .foregroundStyle(p.text.swiftUIColor)
                    .lineLimit(1)
                Text(protocolKind.displayName)
                    .font(.system(size: 12))
                    .foregroundStyle(p.muted.swiftUIColor)
            }
            .padding(.top, 2)
            .padding(.bottom, 14)
            .padding(.horizontal, 2)

            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    switch selectedSection {
                    case .general:
                        generalTabContent
                    case .authKeys:
                        authKeysTabContent
                    case .rdpDisplay:
                        rdpDisplayTabContent
                    case .jumpProxy:
                        jumpProxyTabContent
                    case .safeMode:
                        safeModeTabContent
                    case .startupHooks:
                        startupHooksTabContent
                    }
                }
                .padding(.bottom, 10)
                .padding(.trailing, 4)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    }

    // MARK: - Tab 1: General

    @ViewBuilder
    private var generalTabContent: some View {
        settingsCard {
            settingsRow("Name") {
                TextField("e.g. prod-api-01", text: $label)
                    .textFieldStyle(.plain)
                    .multilineTextAlignment(.trailing)
                    .font(.system(size: 13))
                    .foregroundStyle(p.text.swiftUIColor)
                    .frame(maxWidth: .infinity)
            }
            settingsDivider
            settingsRow("Protocol") {
                HStack(spacing: 8) {
                    TBProtocolBadge(proto: protocolKind, size: 22)
                    Text(protocolKind.displayName)
                        .font(.system(size: 13))
                        .foregroundStyle(p.text.swiftUIColor)
                    Menu {
                        ForEach(ConnectionProtocol.allCases, id: \.self) { candidate in
                            Button {
                                switchProtocol(to: candidate)
                            } label: {
                                HStack {
                                    Text(candidate.displayName)
                                    if candidate == protocolKind { Image(systemName: "checkmark") }
                                }
                            }
                        }
                    } label: {
                        Text("Change…")
                            .font(.system(size: 12, weight: .medium))
                            .foregroundStyle(p.text.swiftUIColor)
                            .padding(.horizontal, 10)
                            .padding(.vertical, 4)
                            .background(p.hover.swiftUIColor)
                            .overlay(RoundedRectangle(cornerRadius: 6, style: .continuous).stroke(p.border.swiftUIColor, lineWidth: 1))
                            .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                    }
                    .menuStyle(.borderlessButton)
                    .menuIndicator(.hidden)
                    .fixedSize()
                }
            }
            settingsDivider
            settingsRow("Environment") {
                Menu {
                    ForEach(EnvironmentTier.allCases, id: \.self) { tier in
                        Button {
                            environment = tier
                            if !userCustomizedSafeMode {
                                safeMode = tier == .production ? .guarded : (tier == .staging ? .alert : .off)
                            }
                        } label: {
                            HStack {
                                Text(tier.badgeTitle.capitalized)
                                if tier == environment { Image(systemName: "checkmark") }
                            }
                        }
                    }
                } label: {
                    HStack(spacing: 6) {
                        Circle()
                            .fill(environment.accentHex.swiftUIColor)
                            .frame(width: 7, height: 7)
                        Text(environment.badgeTitle.capitalized)
                            .font(.system(size: 13))
                            .foregroundStyle(p.text.swiftUIColor)
                        Image(systemName: "chevron.up.chevron.down")
                            .font(.system(size: 9.5, weight: .semibold))
                            .foregroundStyle(p.muted.swiftUIColor)
                    }
                }
                .menuStyle(.borderlessButton)
                .menuIndicator(.hidden)
                .fixedSize()
            }
            settingsDivider
            settingsRow("Group") {
                HStack(spacing: 8) {
                    TextField("General (or new group)", text: $groupName)
                        .textFieldStyle(.plain)
                        .multilineTextAlignment(.trailing)
                        .font(.system(size: 13))
                        .foregroundStyle(p.text.swiftUIColor)
                        .frame(maxWidth: .infinity)
                    if !state.groups.isEmpty {
                        Menu {
                            Button("None (Root)") { groupName = "General" }
                            Divider()
                            ForEach(state.groups.sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending }) { grp in
                                Button {
                                    groupName = grp.name
                                } label: {
                                    HStack {
                                        Text(grp.name)
                                        if grp.name.caseInsensitiveCompare(groupName) == .orderedSame {
                                            Image(systemName: "checkmark")
                                        }
                                    }
                                }
                            }
                        } label: {
                            Image(systemName: "folder")
                                .font(.system(size: 11))
                                .foregroundStyle(p.muted.swiftUIColor)
                                .frame(width: 24, height: 22)
                                .background(p.hover.swiftUIColor)
                                .overlay(RoundedRectangle(cornerRadius: 6, style: .continuous).stroke(p.border.swiftUIColor, lineWidth: 1))
                                .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                        }
                        .menuStyle(.borderlessButton)
                        .menuIndicator(.hidden)
                        .fixedSize()
                        .help("Choose existing group")
                    }
                }
            }
            settingsDivider
            settingsRow("Vault Scope") {
                Menu {
                    Button {
                        vaultScope = "personal"
                    } label: {
                        Text(vaultScope == "personal" ? "✓ Personal Vault" : "Personal Vault")
                    }
                    ForEach(state.linkedServers.filter { $0.includePersonalVault && $0.signedIn }) { srv in
                        let sc = srv.scopedVaultId("personal")
                        Button {
                            vaultScope = sc
                        } label: {
                            Text(vaultScope == sc ? "✓ Personal Vault (\(srv.label))" : "Personal Vault (\(srv.label))")
                        }
                    }
                    ForEach(state.orgs, id: \.uniqueKey) { org in
                        let sc = org.vaultScope
                        let lbl = state.displayName(forVaultScope: sc)
                        Button {
                            vaultScope = sc
                        } label: {
                            Text(vaultScope == sc ? "✓ \(lbl)" : lbl)
                        }
                    }
                    ForEach(state.allTeams.isEmpty ? state.orgTeams : state.allTeams) { team in
                        let sc = team.vaultScope
                        let lbl = state.displayName(forVaultScope: sc)
                        Button {
                            vaultScope = sc
                        } label: {
                            Text(vaultScope == sc ? "✓ \(lbl)" : lbl)
                        }
                    }
                } label: {
                    inlineMenuLabel(vaultLabel(for: vaultScope))
                }
                .menuStyle(.borderlessButton)
                .menuIndicator(.hidden)
                .fixedSize()
            }
        }

        if protocolKind != .localPty {
            settingsSectionHeader("Connection")
            settingsCard {
                settingsRow(protocolKind == .serial ? "Device Path" : "Host / IP") {
                    TextField(protocolKind == .serial ? "/dev/tty.usbserial-0001" : "10.0.1.24 or server.example.com", text: $address)
                        .textFieldStyle(.plain)
                        .multilineTextAlignment(.trailing)
                        .font(.system(size: 13, design: .monospaced))
                        .foregroundStyle(p.text.swiftUIColor)
                        .frame(maxWidth: .infinity)
                }
                if protocolKind != .serial {
                    settingsDivider
                    settingsRow("Port") {
                        TextField(String(protocolKind.defaultPort), text: $portText)
                            .textFieldStyle(.plain)
                            .multilineTextAlignment(.trailing)
                            .font(.system(size: 13).monospacedDigit())
                            .foregroundStyle(p.text.swiftUIColor)
                            .frame(width: 90)
                    }
                }
                if protocolKind == .rdp {
                    settingsDivider
                    settingsRow("Windows Domain") {
                        TextField("Optional (auto for Microsoft Accounts)", text: $rdpDomain)
                            .textFieldStyle(.plain)
                            .multilineTextAlignment(.trailing)
                            .font(.system(size: 13))
                            .foregroundStyle(p.text.swiftUIColor)
                            .frame(maxWidth: .infinity)
                    }
                }
            }

            settingsSectionHeader("Quick Credentials")
            settingsCard {
                settingsRow("Username") {
                    TextField(protocolKind == .rdp ? "Administrator" : NSUserName(), text: $username)
                        .textFieldStyle(.plain)
                        .multilineTextAlignment(.trailing)
                        .font(.system(size: 13, design: .monospaced))
                        .foregroundStyle(p.text.swiftUIColor)
                        .frame(maxWidth: .infinity)
                }
                settingsDivider
                settingsRow("Password") {
                    HStack(spacing: 6) {
                        if showPassword {
                            TextField("Encrypted in TermBase Vault", text: $password)
                                .textFieldStyle(.plain)
                                .multilineTextAlignment(.trailing)
                                .font(.system(size: 13))
                        } else {
                            SecureField("Encrypted in TermBase Vault", text: $password)
                                .textFieldStyle(.plain)
                                .multilineTextAlignment(.trailing)
                                .font(.system(size: 13))
                        }
                        Button {
                            showPassword.toggle()
                        } label: {
                            Image(systemName: showPassword ? "eye.slash" : "eye")
                                .font(.system(size: 11.5))
                                .foregroundStyle(p.muted.swiftUIColor)
                        }
                        .buttonStyle(.plain)
                        .focusEffectDisabled()
                        .help(showPassword ? "Hide Password" : "Show Password")
                    }
                }
            }
            settingsFootnote("Passwords and private keys are encrypted locally with AES-256-GCM inside TermBase's own self-contained vault (0600) — zero Apple Keychain or third-party dependency.")
        } else {
            settingsFootnote("Local PTY spawns your interactive login shell ($SHELL) in your home directory with truecolor xterm-256color support.")
        }
    }

    // MARK: - Tab 2: Auth & Keys

    @ViewBuilder
    private var authKeysTabContent: some View {
        settingsCard {
            settingsRow("Method") {
                Menu {
                    ForEach(HostAuthMethod.allCases) { m in
                        Button {
                            authMethod = m
                        } label: {
                            HStack {
                                Text(m.rawValue)
                                if m == authMethod { Image(systemName: "checkmark") }
                            }
                        }
                    }
                } label: {
                    inlineMenuLabel(authMethod.rawValue)
                }
                .menuStyle(.borderlessButton)
                .menuIndicator(.hidden)
                .fixedSize()
            }
            settingsDivider
            settingsRow("Username") {
                TextField(NSUserName(), text: $username)
                    .textFieldStyle(.plain)
                    .multilineTextAlignment(.trailing)
                    .font(.system(size: 13, design: .monospaced))
            }
            if authMethod == .keychainRef {
                settingsDivider
                settingsRow("Keychain Identity") {
                    let scopedItems = state.keychainItems(forVaultScope: vaultScope)
                    let currentCrossVault: KeychainEntry? = {
                        guard !selectedKeychainId.isEmpty,
                              !scopedItems.contains(where: { $0.id == selectedKeychainId })
                        else { return nil }
                        return state.keychainItems.first(where: { $0.id == selectedKeychainId })
                    }()
                    Menu {
                        Button("None") { selectedKeychainId = "" }
                        if let cross = currentCrossVault {
                            Button("\(cross.label) (\(cross.kind.uppercased())) · \(state.displayName(forVaultScope: cross.vaultId))") {
                                selectedKeychainId = cross.id
                            }
                            Divider()
                        }
                        ForEach(scopedItems) { item in
                            Button("\(item.label) (\(item.kind.uppercased()))") {
                                selectedKeychainId = item.id
                                if username.isEmpty && !item.defaultUsername.isEmpty {
                                    username = item.defaultUsername
                                }
                            }
                        }
                    } label: {
                        let label = state.keychainItems.first(where: { $0.id == selectedKeychainId })?.label ?? "Choose Identity…"
                        inlineMenuLabel(label)
                    }
                    .menuStyle(.borderlessButton)
                    .menuIndicator(.hidden)
                    .fixedSize()
                }
            }
            if authMethod == .password {
                settingsDivider
                settingsRow("Password") {
                    HStack(spacing: 6) {
                        if showPassword {
                            TextField("Enter password", text: $password)
                                .textFieldStyle(.plain)
                                .multilineTextAlignment(.trailing)
                                .font(.system(size: 13))
                        } else {
                            SecureField("Enter password", text: $password)
                                .textFieldStyle(.plain)
                                .multilineTextAlignment(.trailing)
                                .font(.system(size: 13))
                        }
                        Button { showPassword.toggle() } label: {
                            Image(systemName: showPassword ? "eye.slash" : "eye")
                                .font(.system(size: 11.5))
                                .foregroundStyle(p.muted.swiftUIColor)
                        }
                        .buttonStyle(.plain)
                        .focusEffectDisabled()
                        .help(showPassword ? "Hide Password" : "Show Password")
                    }
                }
            }
        }

        if protocolKind != .rdp && protocolKind != .localPty {
            settingsSectionHeader("Private Key (PEM / OpenSSH)")
            settingsCard {
                VStack(alignment: .leading, spacing: 8) {
                    HStack {
                        Text("Paste key or load from ~/.ssh")
                            .font(.system(size: 11.5))
                            .foregroundStyle(p.muted.swiftUIColor)
                        Spacer()
                        Button("Browse Key File…") {
                            let panel = NSOpenPanel()
                            panel.title = "Choose SSH Private Key"
                            panel.showsHiddenFiles = true
                            panel.directoryURL = URL(fileURLWithPath: NSHomeDirectory()).appendingPathComponent(".ssh")
                            if panel.runModal() == .OK, let url = panel.url,
                               let content = try? String(contentsOf: url, encoding: .utf8)
                            {
                                keyPem = content
                                authMethod = .privateKey
                            }
                        }
                        .buttonStyle(TBOutlineButtonStyle(palette: p))
                    }
                    TextEditor(text: $keyPem)
                        .font(.system(size: 11, design: .monospaced))
                        .scrollContentBackground(.hidden)
                        .padding(6)
                        .frame(height: 120)
                        .background(p.canvas.swiftUIColor)
                        .overlay(RoundedRectangle(cornerRadius: 6).stroke(p.border.swiftUIColor, lineWidth: 1))
                        .clipShape(RoundedRectangle(cornerRadius: 6))
                }
                .padding(12)
            }
        }
    }

    // MARK: - Tab 3: RDP & Display

    @ViewBuilder
    private var rdpDisplayTabContent: some View {
        settingsCard {
            settingsRow("Windows Domain") {
                TextField("Optional (e.g. CORP)", text: $rdpDomain)
                    .textFieldStyle(.plain)
                    .multilineTextAlignment(.trailing)
                    .font(.system(size: 13))
            }
            settingsDivider
            settingsRow("Resolution Preset") {
                Menu {
                    ForEach([
                        ("1280 × 800 (Default)", "1280", "800"),
                        ("1440 × 900 (Laptop)", "1440", "900"),
                        ("1920 × 1080 (Full HD)", "1920", "1080"),
                        ("2560 × 1440 (QHD)", "2560", "1440"),
                    ], id: \.0) { title, w, h in
                        Button(title) { rdpWidth = w; rdpHeight = h }
                    }
                } label: {
                    inlineMenuLabel("\(rdpWidth) × \(rdpHeight)")
                }
                .menuStyle(.borderlessButton)
                .menuIndicator(.hidden)
                .fixedSize()
            }
            settingsDivider
            settingsRow("Custom Dimensions") {
                HStack(spacing: 6) {
                    TextField("1280", text: $rdpWidth)
                        .textFieldStyle(.plain)
                        .multilineTextAlignment(.trailing)
                        .font(.system(size: 13).monospacedDigit())
                        .frame(width: 58)
                    Text("×")
                        .foregroundStyle(p.muted.swiftUIColor)
                    TextField("800", text: $rdpHeight)
                        .textFieldStyle(.plain)
                        .multilineTextAlignment(.trailing)
                        .font(.system(size: 13).monospacedDigit())
                        .frame(width: 58)
                }
            }
        }

        settingsSectionHeader("Security & Session")
        settingsCard {
            settingsRow("TLS Transport Security") {
                Toggle("", isOn: $rdpEnableTls)
                    .labelsHidden()
                    .toggleStyle(.switch)
                    .tint(p.brandEmerald.swiftUIColor)
            }
            settingsDivider
            settingsRow("CredSSP / NLA Authentication") {
                Toggle("", isOn: $rdpEnableNla)
                    .labelsHidden()
                    .toggleStyle(.switch)
                    .tint(p.brandEmerald.swiftUIColor)
            }
            settingsDivider
            settingsRow("Bidirectional Clipboard Sync") {
                Toggle("", isOn: $rdpClipboard)
                    .labelsHidden()
                    .toggleStyle(.switch)
                    .tint(p.brandEmerald.swiftUIColor)
            }
            settingsDivider
            settingsRow("Dynamic Window Resize") {
                Toggle("", isOn: $rdpDynamicResize)
                    .labelsHidden()
                    .toggleStyle(.switch)
                    .tint(p.brandEmerald.swiftUIColor)
            }
        }
        settingsFootnote("Powered by pure-Rust IronRDP (tb-rdp) with strict TOFU TLS certificate fingerprint verification.")
    }

    // MARK: - Tab 4: Jump & Proxy

    @ViewBuilder
    private var jumpProxyTabContent: some View {
        settingsCard {
            settingsRow("Jump / Bastion Route") {
                TextField("Direct or via bastion.corp.internal", text: $jumpSummary)
                    .textFieldStyle(.plain)
                    .multilineTextAlignment(.trailing)
                    .font(.system(size: 13, design: .monospaced))
            }
            settingsDivider
            settingsRow("SSH Agent Forwarding") {
                Toggle("", isOn: $agentForwarding)
                    .labelsHidden()
                    .toggleStyle(.switch)
                    .tint(p.brandEmerald.swiftUIColor)
            }
            settingsDivider
            settingsRow("Keepalive Interval (sec)") {
                Stepper("\(keepaliveSeconds)s", value: $keepaliveSeconds, in: 0 ... 300, step: 15)
                    .font(.system(size: 12.5, design: .monospaced))
            }
        }
        settingsFootnote("Keepalive probes prevent NAT and firewall idle disconnects on long-running SSH sessions.")
    }

    // MARK: - Tab 5: Safe Mode

    @ViewBuilder
    private var safeModeTabContent: some View {
        settingsCard {
            settingsRow("Safe Mode Protection") {
                Menu {
                    ForEach(SafeModeLevel.allCases, id: \.self) { lvl in
                        Button {
                            safeMode = lvl
                            userCustomizedSafeMode = true
                        } label: {
                            HStack {
                                Text(lvl.label)
                                if lvl == safeMode { Image(systemName: "checkmark") }
                            }
                        }
                    }
                } label: {
                    inlineMenuLabel(safeMode.label)
                }
                .menuStyle(.borderlessButton)
                .menuIndicator(.hidden)
                .fixedSize()
            }
            settingsDivider
            settingsRow("Environment Banner") {
                HStack(spacing: 6) {
                    Circle().fill(environment.accentHex.swiftUIColor).frame(width: 7, height: 7)
                    Text(environment.badgeTitle)
                        .font(.system(size: 12, weight: .semibold, design: .monospaced))
                        .foregroundStyle(environment.accentHex.swiftUIColor)
                }
            }
        }
        settingsFootnote("Guarded mode intercepts destructive commands (rm -rf, mkfs, DROP DATABASE, shutdown, chmod -R 777) and requires Touch ID or explicit confirmation before reaching the remote host.")
    }

    // MARK: - Tab 6: Startup & Hooks

    @ViewBuilder
    private var startupHooksTabContent: some View {
        settingsCard {
            VStack(alignment: .leading, spacing: 6) {
                Text("Pre-Connect Hook Script")
                    .font(.system(size: 12.5, weight: .semibold))
                Text("Executed before connecting (e.g. open VPN, WireGuard, or cloud-sql-proxy tunnel).")
                    .font(.system(size: 11))
                    .foregroundStyle(p.muted.swiftUIColor)
                TextEditor(text: $preConnectHook)
                    .font(.system(size: 11.5, design: .monospaced))
                    .scrollContentBackground(.hidden)
                    .padding(6)
                    .frame(height: 68)
                    .background(p.canvas.swiftUIColor)
                    .overlay(RoundedRectangle(cornerRadius: 6).stroke(p.border.swiftUIColor, lineWidth: 1))
                    .clipShape(RoundedRectangle(cornerRadius: 6))
            }
            .padding(12)
            settingsDivider
            VStack(alignment: .leading, spacing: 6) {
                Text("Post-Disconnect Teardown Script")
                    .font(.system(size: 12.5, weight: .semibold))
                Text("Guaranteed cleanup hook executed on disconnect, window close, or quit.")
                    .font(.system(size: 11))
                    .foregroundStyle(p.muted.swiftUIColor)
                TextEditor(text: $postDisconnectHook)
                    .font(.system(size: 11.5, design: .monospaced))
                    .scrollContentBackground(.hidden)
                    .padding(6)
                    .frame(height: 68)
                    .background(p.canvas.swiftUIColor)
                    .overlay(RoundedRectangle(cornerRadius: 6).stroke(p.border.swiftUIColor, lineWidth: 1))
                    .clipShape(RoundedRectangle(cornerRadius: 6))
            }
            .padding(12)
        }

        settingsSectionHeader("Metadata")
        settingsCard {
            settingsRow("Tags") {
                TextField("prod, api, ap-southeast-1", text: $tagsText)
                    .textFieldStyle(.plain)
                    .multilineTextAlignment(.trailing)
                    .font(.system(size: 13))
            }
            settingsDivider
            settingsRow("Notes") {
                TextField("Optional operational notes", text: $notes)
                    .textFieldStyle(.plain)
                    .multilineTextAlignment(.trailing)
                    .font(.system(size: 13))
            }
        }
    }

    // MARK: - Bottom Action Footer (Matching QryBase)

    private var footerBar: some View {
        HStack(spacing: 10) {
            Menu {
                Button("Reset Defaults") {
                    portText = protocolKind.defaultPort > 0 ? String(protocolKind.defaultPort) : ""
                    rdpWidth = "1280"; rdpHeight = "800"
                    rdpEnableTls = true; rdpEnableNla = true
                    keepaliveSeconds = 30
                    testFeedback = ""
                }
                if let existing {
                    Divider()
                    Button("Duplicate Host") {
                        state.duplicateHost(existing.id)
                        dismiss()
                    }
                    Button("Delete Host", role: .destructive) {
                        state.deleteHost(id: existing.id)
                        dismiss()
                    }
                }
            } label: {
                Image(systemName: "ellipsis")
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundStyle(p.text.swiftUIColor)
                    .frame(width: 28, height: 28)
                    .background(p.panel.swiftUIColor)
                    .overlay(Circle().stroke(p.border.swiftUIColor, lineWidth: 1))
                    .clipShape(Circle())
            }
            .menuStyle(.borderlessButton)
            .menuIndicator(.hidden)
            .fixedSize()

            Button(isTesting ? "Testing…" : "Test Connection") {
                runReachabilityTest()
            }
            .buttonStyle(TBOutlineButtonStyle(palette: p))
            .disabled(isTesting)

            Button {
                dismiss()
                state.importSheetVisible = true
            } label: {
                HStack(spacing: 5) {
                    Image(systemName: "square.and.arrow.down").font(.system(size: 11))
                    Text("Import…")
                }
            }
            .buttonStyle(TBOutlineButtonStyle(palette: p))

            Spacer()

            Button("Cancel") { dismiss() }
                .buttonStyle(TBOutlineButtonStyle(palette: p))
                .keyboardShortcut(.cancelAction)

            Button("Save") {
                saveHost(connectImmediately: false)
            }
            .buttonStyle(TBOutlineButtonStyle(palette: p))

            Button("Save & Connect") {
                saveHost(connectImmediately: true)
            }
            .buttonStyle(
                TBPrimaryEmeraldButtonStyle(
                    accent: activeAccent,
                    foreground: environment == .production ? .white : Color(red: 0x0D / 255.0, green: 0x0D / 255.0, blue: 0x0D / 255.0)
                )
            )
            .keyboardShortcut(.defaultAction)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
        .background(p.toolbar.swiftUIColor)
    }

    // MARK: - Settings Card Primitives (Exact QryBase Proportions)

    private func settingsCard<Content: View>(@ViewBuilder content: () -> Content) -> some View {
        VStack(spacing: 0) { content() }
            .background(p.panel.swiftUIColor)
            .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).stroke(p.border.swiftUIColor, lineWidth: 1))
            .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
    }

    private func settingsRow<Control: View>(_ title: String, @ViewBuilder control: () -> Control) -> some View {
        HStack(spacing: 12) {
            Text(title)
                .font(.system(size: 13))
                .foregroundStyle(p.text.swiftUIColor)
                .fixedSize(horizontal: true, vertical: false)
            Spacer(minLength: 12)
            control()
        }
        .padding(.horizontal, 14)
        .frame(minHeight: 38)
    }

    private var settingsDivider: some View {
        Rectangle()
            .fill(p.border.swiftUIColor.opacity(0.75))
            .frame(height: 1)
            .padding(.leading, 14)
    }

    private func settingsSectionHeader(_ title: String) -> some View {
        Text(title)
            .font(.system(size: 12.5, weight: .semibold))
            .foregroundStyle(p.text.swiftUIColor)
            .padding(.top, 16)
            .padding(.bottom, 7)
            .padding(.leading, 2)
    }

    private func settingsFootnote(_ text: String) -> some View {
        Text(text)
            .font(.system(size: 11.5))
            .foregroundStyle(p.muted.swiftUIColor)
            .padding(.top, 8)
            .padding(.horizontal, 4)
    }

    private func inlineMenuLabel(_ title: String) -> some View {
        HStack(spacing: 6) {
            Text(title)
                .font(.system(size: 13))
                .foregroundStyle(p.text.swiftUIColor)
            Image(systemName: "chevron.up.chevron.down")
                .font(.system(size: 9.5, weight: .semibold))
                .foregroundStyle(p.muted.swiftUIColor)
        }
    }

    // MARK: - Actions

    private func loadInitialStateIfNeeded() {
        guard !didLoad else { return }
        didLoad = true
        vaultScope = state.effectiveWriteVaultScope
        if existing == nil, let activeGid = state.activeGroupId,
           let grp = state.groups.first(where: { $0.id == activeGid })
        {
            groupName = grp.name
            if !grp.defaultUsername.isEmpty { username = grp.defaultUsername }
            if let env = grp.environment {
                environment = env
                safeMode = grp.safeMode ?? (env == .production ? .guarded : (env == .staging ? .alert : .off))
            }
        }
        if let h = existing {
            label = h.label
            protocolKind = h.protocolKind
            address = h.address
            portText = h.port == 0 ? "" : String(h.port)
            username = h.username
            groupName = state.groupDisplayName(for: h)
            vaultScope = h.vaultId
            environment = h.environment
            safeMode = h.safeMode
            userCustomizedSafeMode = true
            tagsText = h.tags.joined(separator: ", ")
            notes = h.notes
            jumpSummary = h.jumpSummary
            agentForwarding = h.agentForwarding
            keepaliveSeconds = Int(h.keepaliveSeconds)
            preConnectHook = h.preConnectHook
            postDisconnectHook = h.postDisconnectHook
            selectedKeychainId = h.keychainItemId ?? ""
            let hasValidKeychainRef = !selectedKeychainId.isEmpty
                && state.keychainItems.contains(where: { $0.id == selectedKeychainId })
            if hasValidKeychainRef {
                // Keep the shared Keychain reference selected without copying its secret into
                // inline password/PEM fields (prevents creating duplicate Keychain entries on save).
                authMethod = .keychainRef
                password = ""
                keyPem = ""
            } else {
                if let savedPw = state.hostPassword(for: h.id) { password = savedPw }
                if let savedPem = state.hostKeyPem(for: h.id), !savedPem.isEmpty {
                    keyPem = savedPem
                    authMethod = .privateKey
                }
            }
            if let r = h.rdpConfig {
                rdpDomain = r.domain
                rdpWidth = String(r.width)
                rdpHeight = String(r.height)
                rdpEnableTls = r.enableTls
                rdpEnableNla = r.enableNla
                rdpClipboard = r.clipboardEnabled
                rdpDynamicResize = r.dynamicResize
            }
        }
    }

    private func switchProtocol(to next: ConnectionProtocol) {
        protocolKind = next
        if existing == nil || portText.isEmpty || portText == "22" || portText == "3389" || portText == "23" {
            portText = next.defaultPort > 0 ? String(next.defaultPort) : ""
        }
        testFeedback = ""
    }

    private func vaultLabel(for scope: String) -> String {
        state.displayName(forVaultScope: scope)
    }

    private func runReachabilityTest() {
        if protocolKind == .localPty {
            let shell = ProcessInfo.processInfo.environment["SHELL"] ?? "/bin/sh"
            testFailed = false
            testFeedback = "Local PTY ready (\(shell))."
            return
        }
        let targetHost = address.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !targetHost.isEmpty else {
            testFailed = true
            testFeedback = "Enter a Host / IP address first."
            return
        }
        let targetPort = UInt16(portText.trimmingCharacters(in: .whitespacesAndNewlines)) ?? protocolKind.defaultPort
        guard targetPort > 0, let nwPort = NWEndpoint.Port(rawValue: targetPort) else {
            testFailed = true
            testFeedback = "Enter a valid TCP port (1–65535)."
            return
        }

        isTesting = true
        testFeedback = ""
        testFailed = false
        let start = Date()

        Task {
            let result: Result<Double, Error> = await withCheckedContinuation { continuation in
                let conn = NWConnection(host: NWEndpoint.Host(targetHost), port: nwPort, using: .tcp)
                let box = OnceContinuationBox(continuation)
                let q = DispatchQueue(label: "app.termbase.tcp-probe")
                conn.stateUpdateHandler = { st in
                    switch st {
                    case .ready:
                        let ms = Date().timeIntervalSince(start) * 1000.0
                        conn.cancel()
                        box.resume(.success(ms))
                    case let .failed(err):
                        conn.cancel()
                        box.resume(.failure(err))
                    case let .waiting(err):
                        conn.cancel()
                        box.resume(.failure(err))
                    default:
                        break
                    }
                }
                conn.start(queue: q)
                q.asyncAfter(deadline: .now() + 5.0) {
                    conn.cancel()
                    box.resume(.failure(NSError(domain: "TermBase.Probe", code: -1, userInfo: [NSLocalizedDescriptionKey: "Connection timed out after 5s"])))
                }
            }

            isTesting = false
            switch result {
            case let .success(ms):
                testFailed = false
                testFeedback = String(format: "TCP reachable at %@:%u (%.0f ms).", targetHost, targetPort, ms)
            case let .failure(err):
                testFailed = true
                testFeedback = "Unreachable (\(targetHost):\(targetPort)): \(err.localizedDescription)"
            }
        }
    }

    private func saveHost(connectImmediately: Bool) {
        let trimmedAddr = protocolKind == .localPty ? "localhost" : address.trimmingCharacters(in: .whitespacesAndNewlines)
        let trimmedLabel = label.trimmingCharacters(in: .whitespacesAndNewlines)
        let resolvedLabel = trimmedLabel.isEmpty ? (trimmedAddr.isEmpty ? protocolKind.displayName : trimmedAddr) : trimmedLabel
        guard !trimmedAddr.isEmpty else {
            testFailed = true
            testFeedback = "Host / IP address is required."
            return
        }

        let trimmedGroup = groupName.trimmingCharacters(in: .whitespacesAndNewlines)
        let matchedGroup = state.groups.first(where: { $0.name.caseInsensitiveCompare(trimmedGroup) == .orderedSame })
        let resolvedGroupId: String? = (trimmedGroup.isEmpty || trimmedGroup == "General" || trimmedGroup == "Local")
            ? nil
            : (matchedGroup?.id ?? trimmedGroup)

        let host = SavedHost(
            id: existing?.id ?? UUID().uuidString.lowercased(),
            vaultId: vaultScope,
            groupId: resolvedGroupId,
            label: resolvedLabel,
            username: username.trimmingCharacters(in: .whitespacesAndNewlines),
            address: trimmedAddr,
            port: UInt16(portText.trimmingCharacters(in: .whitespacesAndNewlines)) ?? protocolKind.defaultPort,
            protocolKind: protocolKind,
            environment: environment,
            safeMode: safeMode,
            groupName: trimmedGroup.isEmpty ? "General" : trimmedGroup,
            jumpSummary: protocolKind == .localPty ? "Unix openpty" : (jumpSummary.isEmpty ? "Direct" : jumpSummary),
            keychainItemId: authMethod == .keychainRef && !selectedKeychainId.isEmpty ? selectedKeychainId : nil,
            tags: tagsText.split(separator: ",").map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty },
            favorite: existing?.favorite ?? false,
            notes: notes,
            agentForwarding: agentForwarding,
            keepaliveSeconds: UInt16(clamping: keepaliveSeconds),
            preConnectHook: preConnectHook,
            postDisconnectHook: postDisconnectHook,
            rdpConfig: protocolKind == .rdp
                ? RdpHostConfig(
                    domain: rdpDomain.trimmingCharacters(in: .whitespacesAndNewlines),
                    width: UInt16(rdpWidth) ?? 1280,
                    height: UInt16(rdpHeight) ?? 800,
                    enableTls: rdpEnableTls,
                    enableNla: rdpEnableNla,
                    clipboardEnabled: rdpClipboard,
                    dynamicResize: rdpDynamicResize
                )
                : nil
        )
        let passToSave: String? = (authMethod == .password && !password.isEmpty) ? password : nil
        let pemToSave: String? = (authMethod == .privateKey && !keyPem.isEmpty) ? keyPem : nil
        state.upsertHost(host, password: passToSave, keyPem: pemToSave)
        dismiss()
        if connectImmediately {
            state.openHostTab(host)
        }
    }
}

private final class OnceContinuationBox<T: Sendable>: @unchecked Sendable {
    private let lock = NSLock()
    private var continuation: CheckedContinuation<T, Never>?

    init(_ continuation: CheckedContinuation<T, Never>) {
        self.continuation = continuation
    }

    func resume(_ value: T) {
        lock.lock()
        let c = continuation
        continuation = nil
        lock.unlock()
        c?.resume(returning: value)
    }
}

// MARK: - Command Palette (2026 Raycast / Linear Launcher)

struct CommandPaletteSheet: View {
    @Bindable var state: TermBaseAppState
    @Environment(\.dismiss) private var dismiss
    @State private var query = ""
    @FocusState private var searchFocused: Bool

    var body: some View {
        let p = state.palette
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        let matchedHosts = state.hosts.filter {
            q.isEmpty || $0.label.lowercased().contains(q) || $0.address.lowercased().contains(q)
        }
        VStack(spacing: 0) {
            HStack(spacing: 10) {
                Image(systemName: "magnifyingglass")
                    .font(.system(size: 14, weight: .medium))
                    .foregroundStyle(p.muted.swiftUIColor)
                TextField("Search hosts, actions, or commands…", text: $query)
                    .textFieldStyle(.plain)
                    .font(.system(size: 14.5))
                    .foregroundStyle(p.text.swiftUIColor)
                    .focused($searchFocused)
                if !query.isEmpty {
                    Button { query = "" } label: {
                        Image(systemName: "xmark.circle.fill")
                            .font(.system(size: 12))
                            .foregroundStyle(p.muted.swiftUIColor)
                    }
                    .buttonStyle(.plain)
                    .focusEffectDisabled()
                }
                Text("ESC")
                    .font(.system(size: 9.5, weight: .semibold, design: .monospaced))
                    .foregroundStyle(p.muted.swiftUIColor)
                    .padding(.horizontal, 6)
                    .padding(.vertical, 3)
                    .background(p.canvas.swiftUIColor)
                    .overlay(RoundedRectangle(cornerRadius: 5).stroke(p.border.swiftUIColor, lineWidth: 1))
                    .clipShape(RoundedRectangle(cornerRadius: 5))
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 13)
            .background(p.toolbar.swiftUIColor)
            .overlay(Rectangle().frame(height: 1).foregroundStyle(p.border.swiftUIColor), alignment: .bottom)

            ScrollView {
                VStack(alignment: .leading, spacing: 2) {
                    if !matchedHosts.isEmpty {
                        sectionLabel("Hosts")
                        ForEach(matchedHosts) { host in
                            HStack(spacing: 8) {
                                TBPaletteRow(
                                    title: host.label,
                                    subtitle: "\(host.username.isEmpty ? NSUserName() : host.username)@\(host.address)\(host.port > 0 ? ":\(host.port)" : "")",
                                    icon: host.protocolKind.systemImage,
                                    shortcut: nil,
                                    palette: p
                                ) {
                                    state.selectedHostID = host.id
                                    state.inspectingHost = host
                                    dismiss()
                                }
                                HStack(spacing: 4) {
                                    TBChromeIconButton(
                                        systemImage: "info.circle",
                                        tooltip: "View Host Details",
                                        palette: p,
                                        width: 26,
                                        height: 24,
                                        iconSize: 11
                                    ) {
                                        state.inspectingHost = host
                                        dismiss()
                                    }
                                    TBChromeIconButton(
                                        systemImage: "slider.horizontal.3",
                                        tooltip: "Edit Host",
                                        palette: p,
                                        width: 26,
                                        height: 24,
                                        iconSize: 10.5
                                    ) {
                                        state.editingHost = host
                                        state.newHostSheetVisible = true
                                        dismiss()
                                    }
                                    TBChromeIconButton(
                                        systemImage: "trash",
                                        tooltip: "Delete Host",
                                        palette: p,
                                        accent: EnvironmentTier.production.accentHex.swiftUIColor,
                                        width: 26,
                                        height: 24,
                                        iconSize: 10.5
                                    ) {
                                        state.deleteHost(id: host.id)
                                    }
                                    TBAccentIconButton(
                                        systemImage: "play.fill",
                                        tooltip: "Connect to \(host.label)",
                                        accent: host.environment == .production ? host.environment.accentHex.swiftUIColor : p.brandEmerald.swiftUIColor,
                                        foreground: host.environment == .production ? .white : Color(red: 0x0D / 255.0, green: 0x0D / 255.0, blue: 0x0D / 255.0),
                                        width: 28,
                                        height: 24,
                                        iconSize: 10
                                    ) {
                                        state.openHostTab(host)
                                        dismiss()
                                    }
                                }
                                .padding(.trailing, 6)
                            }
                        }
                    }

                    sectionLabel("Actions")
                    TBPaletteRow(title: "New Local Shell", subtitle: "Open an interactive terminal tab", icon: "terminal", shortcut: "⌘T", palette: p) {
                        state.openLocalShellTab()
                        dismiss()
                    }
                    TBPaletteRow(title: "New Host Connection", subtitle: "SSH, RDP, Mosh, Telnet, or Serial", icon: "plus.circle", shortcut: "⌘N", palette: p) {
                        state.editingHost = nil
                        state.newHostSheetVisible = true
                        dismiss()
                    }
                    TBPaletteRow(title: "Import Connections…", subtitle: "OpenSSH, PuTTY, MobaXterm, Tabby, RDP, CSV/JSON", icon: "square.and.arrow.down", shortcut: "⌘⇧I", palette: p) {
                        state.importSheetVisible = true
                        dismiss()
                    }
                    TBPaletteRow(title: "AI Shell Composer", subtitle: "Generate safe shell commands from natural language", icon: "sparkles", shortcut: "⌘⇧K", accent: Color(red: 0xA7 / 255.0, green: 0x8B / 255.0, blue: 0xFA / 255.0), palette: p) {
                        state.aiComposerVisible = true
                        dismiss()
                    }
                    TBPaletteRow(title: "AI Agents & MCP Server…", subtitle: "Connect Claude, Cursor, Antigravity, Codex (Never Keychain)", icon: "point.3.connected.trianglepath.dotted", shortcut: nil, accent: p.brandEmerald.swiftUIColor, palette: p) {
                        state.mcpSheetVisible = true
                        dismiss()
                    }
                    TBPaletteRow(title: "Toggle Side Panel", subtitle: "Show or hide vaults navigation", icon: "sidebar.left", shortcut: "⌘B", palette: p) {
                        state.sidebarVisible.toggle()
                        dismiss()
                    }
                    TBPaletteRow(title: "Account & Cloud Sync", subtitle: state.account?.email ?? "Sign in to sync encrypted vaults", icon: "person.crop.circle", shortcut: nil, palette: p) {
                        state.accountModalVisible = true
                        dismiss()
                    }
                    TBPaletteRow(title: "Switch Appearance", subtitle: "Currently \(state.themeMode.rawValue)", icon: state.themeMode == .dark ? "sun.max" : "moon", shortcut: nil, palette: p) {
                        state.themeMode = state.themeMode == .dark ? .light : .dark
                        dismiss()
                    }
                }
                .padding(8)
            }
            .frame(maxHeight: 360)

            HStack(spacing: 14) {
                Label("Click or Enter to open", systemImage: "return")
                Spacer()
                Text("Esc to dismiss")
            }
            .font(.system(size: 10.5))
            .foregroundStyle(p.muted.swiftUIColor)
            .padding(.horizontal, 14)
            .padding(.vertical, 8)
            .background(p.toolbar.swiftUIColor)
            .overlay(Rectangle().frame(height: 1).foregroundStyle(p.border.swiftUIColor), alignment: .top)
        }
        .frame(width: 560)
        .background(p.panel.swiftUIColor)
        .tint(p.brandEmerald.swiftUIColor)
        .onAppear { searchFocused = true }
    }

    private func sectionLabel(_ title: String) -> some View {
        Text(title.uppercased())
            .font(.system(size: 10, weight: .semibold))
            .tracking(0.5)
            .foregroundStyle(state.palette.muted.swiftUIColor)
            .padding(.horizontal, 10)
            .padding(.top, 8)
            .padding(.bottom, 3)
    }
}

private struct TBPaletteRow: View {
    let title: String
    let subtitle: String
    let icon: String
    let shortcut: String?
    var accent: Color? = nil
    let palette: TermBasePalette
    let action: () -> Void
    @State private var isHovered = false

    var body: some View {
        Button(action: action) {
            HStack(spacing: 10) {
                ZStack {
                    RoundedRectangle(cornerRadius: 6, style: .continuous)
                        .fill((accent ?? palette.brandEmerald.swiftUIColor).opacity(isHovered ? 0.20 : 0.12))
                        .frame(width: 26, height: 26)
                    Image(systemName: icon)
                        .font(.system(size: 11.5, weight: .semibold))
                        .foregroundStyle(accent ?? palette.brandEmerald.swiftUIColor)
                }
                VStack(alignment: .leading, spacing: 1) {
                    Text(title)
                        .font(.system(size: 12.5, weight: .medium))
                        .foregroundStyle(palette.text.swiftUIColor)
                    Text(subtitle)
                        .font(.system(size: 11))
                        .foregroundStyle(palette.muted.swiftUIColor)
                        .lineLimit(1)
                }
                Spacer()
                if let shortcut {
                    Text(shortcut)
                        .font(.system(size: 10, weight: .semibold, design: .monospaced))
                        .foregroundStyle(palette.muted.swiftUIColor)
                        .padding(.horizontal, 6)
                        .padding(.vertical, 3)
                        .background(palette.canvas.swiftUIColor)
                        .overlay(RoundedRectangle(cornerRadius: 5).stroke(palette.border.swiftUIColor, lineWidth: 1))
                        .clipShape(RoundedRectangle(cornerRadius: 5))
                }
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 7)
            .background(isHovered ? palette.hover.swiftUIColor : Color.clear)
            .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
        }
        .buttonStyle(.plain)
        .focusEffectDisabled()
        .onHover { isHovered = $0 }
    }
}

// MARK: - Inline AI Shell Composer (2026 Cursor / Raycast Craft)

struct AiComposerSheet: View {
    @Bindable var state: TermBaseAppState
    let activeHost: SavedHost?
    let onInsertCommand: (String) -> Void
    @Environment(\.dismiss) private var dismiss

    @State private var prompt = ""
    @State private var apiKey = ""
    @State private var copied = false
    @FocusState private var promptFocused: Bool

    private let providers: [(id: String, label: String, icon: String)] = [
        ("cloudflare", "Free Cloud", "cloud"),
        ("openai", "OpenAI", "sparkles"),
        ("gemini", "Gemini", "sparkle"),
        ("claude", "Claude", "brain"),
        ("ollama", "Ollama", "desktopcomputer"),
    ]

    var body: some View {
        let p = state.palette
        let violet = Color(red: 0xA7 / 255.0, green: 0x8B / 255.0, blue: 0xFA / 255.0)
        VStack(alignment: .leading, spacing: 14) {
            HStack(spacing: 11) {
                ZStack {
                    RoundedRectangle(cornerRadius: 9, style: .continuous)
                        .fill(violet.opacity(0.16))
                        .overlay(RoundedRectangle(cornerRadius: 9, style: .continuous).stroke(violet.opacity(0.35), lineWidth: 1))
                        .frame(width: 34, height: 34)
                    Image(systemName: "sparkles")
                        .font(.system(size: 15, weight: .semibold))
                        .foregroundStyle(violet)
                }
                VStack(alignment: .leading, spacing: 2) {
                    HStack(spacing: 7) {
                        Text("AI Shell Composer")
                            .font(.system(size: 15, weight: .semibold))
                            .foregroundStyle(p.text.swiftUIColor)
                        Text(activeHost?.environment.badgeTitle ?? "LOCAL")
                            .font(.system(size: 9.5, weight: .bold, design: .monospaced))
                            .padding(.horizontal, 6)
                            .padding(.vertical, 2)
                            .background((activeHost?.environment ?? .local).bannerHex.swiftUIColor)
                            .foregroundStyle(.white)
                            .clipShape(Capsule())
                    }
                    Text("Describe what you need — commands are verified against Safe Mode before running.")
                        .font(.system(size: 11.5))
                        .foregroundStyle(p.muted.swiftUIColor)
                }
                Spacer()
                TBModalCloseButton(palette: p) { dismiss() }
            }

            // Provider Pill Selector (Zero stock macOS Picker)
            HStack(spacing: 5) {
                ForEach(providers, id: \.id) { item in
                    let selected = state.aiProvider == item.id
                    Button {
                        state.aiProvider = item.id
                    } label: {
                        HStack(spacing: 5) {
                            Image(systemName: item.icon)
                                .font(.system(size: 10.5))
                            Text(item.label)
                                .font(.system(size: 11.5, weight: selected ? .semibold : .medium))
                        }
                        .foregroundStyle(selected ? p.text.swiftUIColor : p.muted.swiftUIColor)
                        .padding(.horizontal, 10)
                        .padding(.vertical, 6)
                        .background(selected ? p.hover.swiftUIColor : p.canvas.swiftUIColor)
                        .overlay(
                            RoundedRectangle(cornerRadius: 7, style: .continuous)
                                .stroke(selected ? violet.opacity(0.65) : p.border.swiftUIColor, lineWidth: 1)
                        )
                        .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
                    }
                    .buttonStyle(.plain)
                    .focusEffectDisabled()
                }
            }

            if state.aiProvider != "cloudflare" && state.aiProvider != "ollama" {
                TBTextInputField(placeholder: "API Key (encrypted in TermBase AES-256-GCM Vault)", text: $apiKey, icon: "key.fill", isSecure: true, palette: p)
            } else if state.aiProvider == "ollama" {
                TBTextInputField(placeholder: "http://127.0.0.1:11434", text: $state.aiBaseUrl, icon: "network", mono: true, palette: p)
            }

            VStack(alignment: .leading, spacing: 6) {
                TextEditor(text: $prompt)
                    .font(.system(size: 13))
                    .foregroundStyle(p.text.swiftUIColor)
                    .scrollContentBackground(.hidden)
                    .focused($promptFocused)
                    .padding(10)
                    .frame(height: 82)
                    .background(p.canvas.swiftUIColor)
                    .overlay(
                        RoundedRectangle(cornerRadius: 9, style: .continuous)
                            .stroke(promptFocused ? violet.opacity(0.75) : p.border.swiftUIColor, lineWidth: promptFocused ? 1.5 : 1)
                    )
                    .clipShape(RoundedRectangle(cornerRadius: 9, style: .continuous))
                    .overlay(alignment: .topLeading) {
                        if prompt.isEmpty {
                            Text("e.g. Find the 10 largest log files under /var/log modified in the last 24 hours…")
                                .font(.system(size: 12.5))
                                .foregroundStyle(p.muted.swiftUIColor.opacity(0.8))
                                .padding(.horizontal, 15)
                                .padding(.vertical, 12)
                                .allowsHitTesting(false)
                        }
                    }
            }

            if let err = state.aiError {
                HStack(spacing: 7) {
                    Image(systemName: "exclamationmark.triangle.fill")
                        .font(.system(size: 11.5))
                    Text(err).font(.system(size: 12))
                }
                .foregroundStyle(EnvironmentTier.production.accentHex.swiftUIColor)
                .padding(10)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(EnvironmentTier.production.accentHex.swiftUIColor.opacity(0.10))
                .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
            }

            if let res = state.aiResult {
                VStack(alignment: .leading, spacing: 10) {
                    HStack(spacing: 8) {
                        Text("RISK: \(res.risk.uppercased())")
                            .font(.system(size: 10, weight: .bold, design: .monospaced))
                            .padding(.horizontal, 7)
                            .padding(.vertical, 2)
                            .background((res.blockedBySafeMode ? EnvironmentTier.production.accentHex.swiftUIColor : p.brandEmerald.swiftUIColor).opacity(0.16))
                            .foregroundStyle(res.blockedBySafeMode ? EnvironmentTier.production.accentHex.swiftUIColor : p.brandEmerald.swiftUIColor)
                            .clipShape(Capsule())
                        if res.blockedBySafeMode {
                            Text("Safe Mode will verify before execution")
                                .font(.system(size: 10.5))
                                .foregroundStyle(EnvironmentTier.production.accentHex.swiftUIColor)
                        }
                        Spacer()
                        Button {
                            NSPasteboard.general.clearContents()
                            NSPasteboard.general.setString(res.command, forType: .string)
                            copied = true
                        } label: {
                            Label(copied ? "Copied" : "Copy", systemImage: copied ? "checkmark" : "doc.on.doc")
                                .font(.system(size: 11))
                        }
                        .buttonStyle(TBOutlineButtonStyle(palette: p))
                    }
                    Text(res.command)
                        .font(.system(size: 13, design: .monospaced))
                        .foregroundStyle(p.text.swiftUIColor)
                        .textSelection(.enabled)
                        .padding(10)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(p.canvas.swiftUIColor)
                        .overlay(RoundedRectangle(cornerRadius: 7).stroke(p.border.swiftUIColor, lineWidth: 1))
                        .clipShape(RoundedRectangle(cornerRadius: 7))
                    if !res.explanation.isEmpty {
                        Text(res.explanation)
                            .font(.system(size: 12))
                            .foregroundStyle(p.muted.swiftUIColor)
                    }
                    HStack {
                        Spacer()
                        Button {
                            onInsertCommand(res.command)
                            dismiss()
                        } label: {
                            Label("Run Through Safe Mode", systemImage: "play.fill")
                        }
                        .buttonStyle(TBPrimaryEmeraldButtonStyle())
                    }
                }
                .padding(12)
                .background(p.toolbar.swiftUIColor)
                .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).stroke(p.border.swiftUIColor, lineWidth: 1))
                .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
            }

            HStack {
                Text("Press ⌘↩ to generate")
                    .font(.system(size: 11))
                    .foregroundStyle(p.muted.swiftUIColor)
                Spacer()
                Button {
                    if !apiKey.isEmpty {
                        state.saveAISecret(apiKey, provider: state.aiProvider)
                    }
                    copied = false
                    state.composeAICommand(prompt: prompt, apiKey: apiKey.isEmpty ? nil : apiKey, host: activeHost)
                } label: {
                    HStack(spacing: 6) {
                        if state.aiLoading {
                            ProgressView().controlSize(.mini).scaleEffect(0.8)
                        } else {
                            Image(systemName: "sparkles").font(.system(size: 11))
                        }
                        Text(state.aiLoading ? "Generating…" : "Generate Command")
                    }
                }
                .disabled(prompt.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || state.aiLoading)
                .buttonStyle(TBPrimaryEmeraldButtonStyle())
                .keyboardShortcut(.return, modifiers: .command)
            }
        }
        .padding(20)
        .frame(width: 580)
        .background(p.panel.swiftUIColor)
        .tint(p.brandEmerald.swiftUIColor)
        .onAppear { promptFocused = true }
    }
}

// MARK: - 2026 Modern Account, Sign In & Cloud Sync Sheet (Linear / Raycast / Warp Standard)

struct AccountModalSheet: View {
    @Bindable var state: TermBaseAppState
    @Environment(\.dismiss) private var dismiss
    @State private var originDraft = ""
    @State private var showSelfHostEditor = false
    @State private var showTokenSignIn = false
    @State private var desktopTokenDraft = ""
    @State private var hoverGoogle = false
    @State private var hoverEmail = false

    private var isDark: Bool { state.themeMode == .dark }

    private var serverDisplayHost: String {
        URL(string: state.serverOrigin)?.host ?? state.serverOrigin
    }

    var body: some View {
        let p = state.palette
        ZStack(alignment: .topTrailing) {
            Group {
                if let acct = state.account {
                    signedInBody(acct: acct, p: p)
                } else if state.isSignedIn {
                    restoringBody(p: p)
                } else {
                    signedOutBody(p: p)
                }
            }
            .padding(.horizontal, 26)
            .padding(.top, 26)
            .padding(.bottom, 20)

            TBModalCloseButton(palette: p) { dismiss() }
                .padding(14)
        }
        .frame(width: state.account == nil ? 430 : 480)
        .background(p.panel.swiftUIColor)
        .tint(p.brandEmerald.swiftUIColor)
        .onAppear {
            originDraft = state.serverOrigin
            showSelfHostEditor = state.isSelfHosted
            state.refreshAuthProviders()
        }
    }

    @ViewBuilder
    private func signedOutBody(p: TermBasePalette) -> some View {
        VStack(spacing: 18) {
            // Centered Brand Hero
            VStack(spacing: 10) {
                TBTerminalAppMark(size: 48)
                VStack(spacing: 4) {
                    Text("Sign in to TermBase")
                        .font(.system(size: 20, weight: .bold))
                        .foregroundStyle(p.text.swiftUIColor)
                    Text("Sync encrypted hosts, SSH keys, and team vaults across all your devices.")
                        .font(.system(size: 12.5))
                        .foregroundStyle(p.muted.swiftUIColor)
                        .multilineTextAlignment(.center)
                        .fixedSize(horizontal: false, vertical: true)
                        .padding(.horizontal, 8)
                }
            }
            .padding(.top, 4)

            if let err = state.cloudError {
                HStack(spacing: 8) {
                    Image(systemName: "exclamationmark.circle.fill")
                        .font(.system(size: 12))
                    Text(err)
                        .font(.system(size: 12))
                        .fixedSize(horizontal: false, vertical: true)
                    Spacer(minLength: 0)
                }
                .foregroundStyle(EnvironmentTier.production.accentHex.swiftUIColor)
                .padding(.horizontal, 12)
                .padding(.vertical, 9)
                .background(EnvironmentTier.production.accentHex.swiftUIColor.opacity(0.11))
                .overlay(
                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                        .stroke(EnvironmentTier.production.accentHex.swiftUIColor.opacity(0.32), lineWidth: 1)
                )
                .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
            }

            // Full-Width Stacked Auth Buttons
            VStack(spacing: 10) {
                if state.authProviders.google {
                    Button {
                        if let url = state.beginOAuthSignIn(provider: "google") {
                            NSWorkspace.shared.open(url)
                        }
                    } label: {
                        HStack(spacing: 10) {
                            TBGoogleLogoMark(size: 16)
                            Text("Continue with Google")
                                .font(.system(size: 13.5, weight: .semibold))
                        }
                        .foregroundStyle(Color(white: 0.08))
                        .frame(maxWidth: .infinity)
                        .frame(height: 40)
                        .background(
                            isDark
                                ? Color(white: hoverGoogle ? 1.0 : 0.95)
                                : Color(white: hoverGoogle ? 0.97 : 1.0)
                        )
                        .overlay(
                            RoundedRectangle(cornerRadius: 9, style: .continuous)
                                .stroke(isDark ? Color.clear : p.border.swiftUIColor, lineWidth: 1)
                        )
                        .clipShape(RoundedRectangle(cornerRadius: 9, style: .continuous))
                    }
                    .buttonStyle(.plain)
                    .focusEffectDisabled()
                    .onHover { hoverGoogle = $0 }

                    HStack(spacing: 10) {
                        Rectangle().fill(p.border.swiftUIColor.opacity(0.8)).frame(height: 1)
                        Text("or")
                            .font(.system(size: 11, weight: .medium))
                            .foregroundStyle(p.muted.swiftUIColor)
                        Rectangle().fill(p.border.swiftUIColor.opacity(0.8)).frame(height: 1)
                    }
                    .padding(.vertical, 2)
                }

                Button {
                    if let url = state.beginOAuthSignIn(provider: nil) {
                        NSWorkspace.shared.open(url)
                    }
                } label: {
                    HStack(spacing: 9) {
                        Image(systemName: "envelope.fill")
                            .font(.system(size: 12.5))
                            .foregroundStyle(p.brandEmerald.swiftUIColor)
                        Text("Continue with Email or Passkey")
                            .font(.system(size: 13, weight: .semibold))
                            .foregroundStyle(p.text.swiftUIColor)
                        Spacer(minLength: 4)
                        Image(systemName: "arrow.right")
                            .font(.system(size: 11, weight: .semibold))
                            .foregroundStyle(p.muted.swiftUIColor)
                    }
                    .padding(.horizontal, 14)
                    .frame(maxWidth: .infinity)
                    .frame(height: 40)
                    .background(hoverEmail ? p.hover.swiftUIColor : p.canvas.swiftUIColor)
                    .overlay(
                        RoundedRectangle(cornerRadius: 9, style: .continuous)
                            .stroke(hoverEmail ? p.subtle.swiftUIColor : p.border.swiftUIColor, lineWidth: 1)
                    )
                    .clipShape(RoundedRectangle(cornerRadius: 9, style: .continuous))
                }
                .buttonStyle(.plain)
                .focusEffectDisabled()
                .onHover { hoverEmail = $0 }

                HStack(spacing: 5) {
                    Text("New to TermBase?")
                        .foregroundStyle(p.muted.swiftUIColor)
                    Button {
                        let portalURL = state.isSelfHosted ? "\(state.serverOrigin)/portal" : "https://account.termbase.app/?mode=register"
                        if let u = URL(string: portalURL) { NSWorkspace.shared.open(u) }
                    } label: {
                        Text("Create a free account")
                            .fontWeight(.semibold)
                            .foregroundStyle(p.brandEmerald.swiftUIColor)
                    }
                    .buttonStyle(.plain)
                    .focusEffectDisabled()
                }
                .font(.system(size: 12))
                .padding(.top, 2)
            }

            // Quiet Collapsible Desktop Token Fallback ("Copy desktop token" from account.termbase.app)
            VStack(alignment: .leading, spacing: 8) {
                Button {
                    withAnimation(.easeInOut(duration: 0.16)) { showTokenSignIn.toggle() }
                } label: {
                    HStack(spacing: 6) {
                        Image(systemName: "key.fill")
                            .font(.system(size: 10.5))
                            .foregroundStyle(p.muted.swiftUIColor)
                        Text("Paste desktop token from web portal")
                            .font(.system(size: 11.5, weight: .medium))
                            .foregroundStyle(p.muted.swiftUIColor)
                        Spacer()
                        Image(systemName: showTokenSignIn ? "chevron.up" : "chevron.down")
                            .font(.system(size: 9.5, weight: .semibold))
                            .foregroundStyle(p.muted.swiftUIColor)
                    }
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .focusEffectDisabled()

                if showTokenSignIn {
                    HStack(spacing: 6) {
                        SecureField("Paste bearer token…", text: $desktopTokenDraft)
                            .textFieldStyle(.plain)
                            .font(.system(size: 11.5, design: .monospaced))
                            .padding(.horizontal, 9)
                            .frame(height: 30)
                            .background(p.canvas.swiftUIColor)
                            .overlay(RoundedRectangle(cornerRadius: 7).stroke(p.border.swiftUIColor, lineWidth: 1))
                            .clipShape(RoundedRectangle(cornerRadius: 7))
                        Button("Connect") {
                            let tok = desktopTokenDraft
                            desktopTokenDraft = ""
                            state.signInWithDesktopToken(tok)
                        }
                        .buttonStyle(TBPrimaryEmeraldButtonStyle())
                        .disabled(desktopTokenDraft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    }
                }
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 9)
            .background(p.canvas.swiftUIColor.opacity(0.6))
            .overlay(RoundedRectangle(cornerRadius: 9, style: .continuous).stroke(p.border.swiftUIColor, lineWidth: 1))
            .clipShape(RoundedRectangle(cornerRadius: 9, style: .continuous))

            // Quiet Collapsible Self-Hosted Server Switcher (never dominates sign-in)
            selfHostDisclosure(p: p)

            // Subtle Footer
            modalBrandFooter(p: p)
        }
    }

    @ViewBuilder
    private func restoringBody(p: TermBasePalette) -> some View {
        VStack(spacing: 16) {
            TBTerminalAppMark(size: 42)
            HStack(spacing: 9) {
                ProgressView().controlSize(.small)
                Text("Restoring encrypted session…")
                    .font(.system(size: 13, weight: .medium))
                    .foregroundStyle(p.text.swiftUIColor)
            }
            Button("Sign Out", role: .destructive) { state.signOut() }
                .buttonStyle(TBOutlineButtonStyle(palette: p))
            modalBrandFooter(p: p)
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, 8)
    }

    @ViewBuilder
    private func signedInBody(acct: CloudAccountInfo, p: TermBasePalette) -> some View {
        VStack(alignment: .leading, spacing: 16) {
            HStack(spacing: 12) {
                ZStack {
                    Circle()
                        .fill(p.brandEmerald.swiftUIColor.opacity(0.18))
                        .overlay(Circle().stroke(p.brandEmerald.swiftUIColor.opacity(0.45), lineWidth: 1.5))
                        .frame(width: 44, height: 44)
                    Text(String((acct.displayName.isEmpty ? acct.email : acct.displayName).prefix(2)).uppercased())
                        .font(.system(size: 15, weight: .bold))
                        .foregroundStyle(p.brandEmerald.swiftUIColor)
                }
                VStack(alignment: .leading, spacing: 2) {
                    HStack(spacing: 7) {
                        Text(acct.displayName.isEmpty ? "TermBase Account" : acct.displayName)
                            .font(.system(size: 16, weight: .bold))
                            .foregroundStyle(p.text.swiftUIColor)
                        HStack(spacing: 4) {
                            Circle()
                                .fill(state.syncSessionExpired ? EnvironmentTier.staging.accentHex.swiftUIColor : p.brandEmerald.swiftUIColor)
                                .frame(width: 6, height: 6)
                            Text(state.syncSessionExpired ? "Session Expired" : (state.cloudLoading ? "Syncing…" : "Synced"))
                                .font(.system(size: 10, weight: .semibold))
                                .foregroundStyle(state.syncSessionExpired ? EnvironmentTier.staging.accentHex.swiftUIColor : p.brandEmerald.swiftUIColor)
                        }
                        .padding(.horizontal, 7)
                        .padding(.vertical, 2)
                        .background((state.syncSessionExpired ? EnvironmentTier.staging.accentHex.swiftUIColor : p.brandEmerald.swiftUIColor).opacity(0.14))
                        .clipShape(Capsule())
                    }
                    Text(acct.email)
                        .font(.system(size: 12, design: .monospaced))
                        .foregroundStyle(p.muted.swiftUIColor)
                }
                Spacer(minLength: 28)
            }

            // 3-Column Metrics Strip
            HStack(spacing: 8) {
                accountStatTile(title: "Organizations", value: "\(state.orgs.count)", icon: "building.2", p: p)
                accountStatTile(title: "Teams", value: "\(state.allTeams.count)", icon: "person.3", p: p)
                accountStatTile(title: "Server", value: state.isSelfHosted ? "Self-Hosted" : "Cloud", icon: "cloud", p: p)
            }

            if state.syncSessionExpired {
                VStack(alignment: .leading, spacing: 8) {
                    Text("Your sign-in session expired. Reconnect to resume encrypted vault sync.")
                        .font(.system(size: 11.5))
                        .foregroundStyle(EnvironmentTier.staging.accentHex.swiftUIColor)
                    HStack(spacing: 8) {
                        if state.authProviders.google {
                            Button("Reconnect Google") {
                                if let url = state.beginOAuthSignIn(provider: "google") {
                                    NSWorkspace.shared.open(url)
                                }
                            }
                            .buttonStyle(TBPrimaryEmeraldButtonStyle())
                        }
                        Button("Email / Passkey") {
                            if let url = state.beginOAuthSignIn(provider: nil) {
                                NSWorkspace.shared.open(url)
                            }
                        }
                        .buttonStyle(TBOutlineButtonStyle(palette: p))
                    }
                }
                .padding(11)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(EnvironmentTier.staging.accentHex.swiftUIColor.opacity(0.12))
                .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).stroke(EnvironmentTier.staging.accentHex.swiftUIColor.opacity(0.4), lineWidth: 1))
                .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
            } else if let err = state.cloudError {
                Text(err)
                    .font(.system(size: 12))
                    .foregroundStyle(EnvironmentTier.production.accentHex.swiftUIColor)
            }

            // Grouped Action Rows
            VStack(spacing: 0) {
                accountActionRow(title: "Sync Vaults & Organizations", icon: "arrow.triangle.2.circlepath", p: p) {
                    state.refreshCloudAccount(interactive: true)
                }
                Rectangle().fill(p.border.swiftUIColor.opacity(0.7)).frame(height: 1).padding(.leading, 38)
                accountActionRow(title: "Open Web Account Portal", icon: "arrow.up.right.square", p: p) {
                    let portalURL = state.isSelfHosted ? state.serverOrigin : "https://account.termbase.app"
                    if let u = URL(string: portalURL) { NSWorkspace.shared.open(u) }
                }
                Rectangle().fill(p.border.swiftUIColor.opacity(0.7)).frame(height: 1).padding(.leading, 38)
                accountActionRow(title: "Sign Out", icon: "rectangle.portrait.and.arrow.right", destructive: true, p: p) {
                    state.signOut()
                }
            }
            .background(p.canvas.swiftUIColor)
            .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).stroke(p.border.swiftUIColor, lineWidth: 1))
            .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))

            selfHostDisclosure(p: p)
            modalBrandFooter(p: p)
        }
    }

    private func accountStatTile(title: String, value: String, icon: String, p: TermBasePalette) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 5) {
                Image(systemName: icon)
                    .font(.system(size: 10))
                    .foregroundStyle(p.muted.swiftUIColor)
                Text(title)
                    .font(.system(size: 10.5))
                    .foregroundStyle(p.muted.swiftUIColor)
            }
            Text(value)
                .font(.system(size: 14, weight: .semibold))
                .foregroundStyle(p.text.swiftUIColor)
        }
        .padding(.horizontal, 11)
        .padding(.vertical, 9)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(p.canvas.swiftUIColor)
        .overlay(RoundedRectangle(cornerRadius: 9, style: .continuous).stroke(p.border.swiftUIColor, lineWidth: 1))
        .clipShape(RoundedRectangle(cornerRadius: 9, style: .continuous))
    }

    private func accountActionRow(title: String, icon: String, destructive: Bool = false, p: TermBasePalette, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: 10) {
                Image(systemName: icon)
                    .font(.system(size: 12.5))
                    .foregroundStyle(destructive ? EnvironmentTier.production.accentHex.swiftUIColor : p.muted.swiftUIColor)
                    .frame(width: 18)
                Text(title)
                    .font(.system(size: 13, weight: .medium))
                    .foregroundStyle(destructive ? EnvironmentTier.production.accentHex.swiftUIColor : p.text.swiftUIColor)
                Spacer()
                Image(systemName: "chevron.right")
                    .font(.system(size: 10, weight: .semibold))
                    .foregroundStyle(p.muted.swiftUIColor.opacity(0.6))
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 10)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .focusEffectDisabled()
    }

    @ViewBuilder
    private func selfHostDisclosure(p: TermBasePalette) -> some View {
        VStack(spacing: 8) {
            Button {
                withAnimation(.easeInOut(duration: 0.16)) { showSelfHostEditor.toggle() }
            } label: {
                HStack(spacing: 6) {
                    Image(systemName: state.isSelfHosted ? "server.rack" : "cloud")
                        .font(.system(size: 11))
                        .foregroundStyle(state.isSelfHosted ? p.brandEmerald.swiftUIColor : p.muted.swiftUIColor)
                    Text(state.isSelfHosted ? "Self-hosted · \(serverDisplayHost)" : "TermBase Cloud")
                        .font(.system(size: 11.5, weight: .medium))
                        .foregroundStyle(p.muted.swiftUIColor)
                    Spacer()
                    HStack(spacing: 4) {
                        Text(showSelfHostEditor ? "Hide" : "Self-hosted?")
                        Image(systemName: showSelfHostEditor ? "chevron.up" : "chevron.down")
                            .font(.system(size: 9, weight: .semibold))
                    }
                    .font(.system(size: 11))
                    .foregroundStyle(p.text.swiftUIColor.opacity(0.8))
                }
                .padding(.horizontal, 11)
                .padding(.vertical, 8)
                .background(p.toolbar.swiftUIColor)
                .overlay(RoundedRectangle(cornerRadius: 8, style: .continuous).stroke(p.border.swiftUIColor.opacity(0.85), lineWidth: 1))
                .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
            }
            .buttonStyle(.plain)
            .focusEffectDisabled()

            if showSelfHostEditor {
                VStack(alignment: .leading, spacing: 8) {
                    HStack(spacing: 8) {
                        TBTextInputField(placeholder: "https://termbase.company.internal", text: $originDraft, icon: "link", mono: true, palette: p) {
                            applyServerOrigin()
                        }
                        Button("Connect") { applyServerOrigin() }
                            .buttonStyle(TBPrimaryEmeraldButtonStyle())
                    }
                    if state.isSelfHosted {
                        Button {
                            originDraft = "https://api.termbase.app"
                            _ = state.switchServerOrigin("https://api.termbase.app")
                            state.showToast("Switched back to TermBase Cloud")
                        } label: {
                            Text("Reset to TermBase Cloud (api.termbase.app)")
                                .font(.system(size: 11))
                                .foregroundStyle(p.muted.swiftUIColor)
                        }
                        .buttonStyle(.plain)
                        .focusEffectDisabled()
                    }
                }
                .padding(10)
                .background(p.toolbar.swiftUIColor.opacity(0.65))
                .overlay(RoundedRectangle(cornerRadius: 8, style: .continuous).stroke(p.border.swiftUIColor, lineWidth: 1))
                .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
            }
        }
    }

    private func applyServerOrigin() {
        if state.switchServerOrigin(originDraft) {
            state.showToast("Connected to \(serverDisplayHost)")
        } else {
            state.cloudError = "Server URL must begin with https://"
        }
    }

    private func modalBrandFooter(p: TermBasePalette) -> some View {
        HStack(spacing: 12) {
            HStack(spacing: 4) {
                Image(systemName: "lock.fill")
                    .font(.system(size: 9.5))
                    .foregroundStyle(p.brandEmerald.swiftUIColor)
                Text("End-to-end encrypted")
                    .font(.system(size: 10.5))
                    .foregroundStyle(p.muted.swiftUIColor)
            }
            Spacer()
            Button {
                if let url = URL(string: "https://pixelhaven.mv/") { NSWorkspace.shared.open(url) }
            } label: {
                HStack(spacing: 5) {
                    PixelHavenLogoMark().frame(width: 12, height: 12)
                    Text("Pixel Haven")
                        .font(.system(size: 10.5, weight: .semibold))
                        .foregroundStyle(p.muted.swiftUIColor)
                }
            }
            .buttonStyle(.plain)
            .focusEffectDisabled()
        }
        .padding(.top, 2)
    }
}

// MARK: - 2026 Modern Multi-Client Connection Importer Sheet (Zero Stock Pickers, Drag & Drop)

struct ImportConnectionsSheet: View {
    @Bindable var state: TermBaseAppState
    @Environment(\.dismiss) private var dismiss

    @State private var formats: [ImportFormatOption] = []
    @State private var localSources: [LocalImportSource] = []
    @State private var selectedFormatId: String = "auto"
    @State private var rawContent: String = ""
    @State private var filenameHint: String?
    @State private var preview: ImportPreviewResult?
    @State private var selectedHostIds: Set<String> = []
    @State private var errorMessage: String?
    @State private var showRawPaste = false
    @State private var isDropTargeted = false

    private var selectedFormat: ImportFormatOption? {
        formats.first(where: { $0.id == selectedFormatId })
    }

    private func shortLabel(for fmt: ImportFormatOption) -> String {
        switch fmt.id {
        case "auto": return "Auto-Detect"
        case "openssh": return "OpenSSH"
        case "putty": return "PuTTY"
        case "mobaxterm": return "MobaXterm"
        case "tabby": return "Tabby"
        case "securecrt": return "SecureCRT"
        case "royaltsx": return "Royal TSX"
        case "mremoteng": return "mRemoteNG"
        case "electerm": return "Electerm"
        case "iterm2": return "iTerm2"
        case "rdp": return "Windows RDP"
        case "csv": return "CSV List"
        case "json": return "JSON List"
        default: return fmt.name
        }
    }

    private func iconName(for id: String) -> String {
        switch id {
        case "auto": return "wand.and.stars"
        case "openssh": return "terminal"
        case "putty": return "bolt.horizontal.circle"
        case "mobaxterm": return "server.rack"
        case "tabby": return "rectangle.topthird.inset.filled"
        case "securecrt": return "lock.shield"
        case "royaltsx": return "crown"
        case "mremoteng": return "network"
        case "electerm": return "command"
        case "iterm2": return "apple.terminal"
        case "rdp": return "display"
        case "csv": return "tablecells"
        case "json": return "curlybraces"
        default: return "doc.text"
        }
    }

    var body: some View {
        let p = state.palette
        VStack(alignment: .leading, spacing: 14) {
            // Header
            HStack(spacing: 12) {
                ZStack {
                    RoundedRectangle(cornerRadius: 10, style: .continuous)
                        .fill(p.brandEmerald.swiftUIColor.opacity(0.14))
                        .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).stroke(p.brandEmerald.swiftUIColor.opacity(0.32), lineWidth: 1))
                        .frame(width: 36, height: 36)
                    Image(systemName: "square.and.arrow.down")
                        .font(.system(size: 15, weight: .semibold))
                        .foregroundStyle(p.brandEmerald.swiftUIColor)
                }
                VStack(alignment: .leading, spacing: 2) {
                    Text("Import Connections")
                        .font(.system(size: 16, weight: .bold))
                        .foregroundStyle(p.text.swiftUIColor)
                    Text("Drop a config or export file from OpenSSH, PuTTY, MobaXterm, Tabby, RDP, and more.")
                        .font(.system(size: 12))
                        .foregroundStyle(p.muted.swiftUIColor)
                }
                Spacer()
                TBModalCloseButton(palette: p) { dismiss() }
            }

            // One-click auto-discovered local configs on this Mac
            if !localSources.isEmpty {
                VStack(alignment: .leading, spacing: 6) {
                    Text("FOUND ON THIS MAC")
                        .font(.system(size: 10, weight: .semibold))
                        .tracking(0.5)
                        .foregroundStyle(p.muted.swiftUIColor)
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 7) {
                            ForEach(localSources) { src in
                                Button {
                                    loadFromPath(URL(fileURLWithPath: src.path), formatOverride: src.formatId)
                                } label: {
                                    HStack(spacing: 6) {
                                        Image(systemName: "bolt.fill")
                                            .font(.system(size: 10))
                                            .foregroundStyle(p.brandEmerald.swiftUIColor)
                                        Text(src.label)
                                            .font(.system(size: 11.5, weight: .medium))
                                            .foregroundStyle(p.text.swiftUIColor)
                                    }
                                    .padding(.horizontal, 10)
                                    .padding(.vertical, 6)
                                    .background(p.brandEmerald.swiftUIColor.opacity(0.09))
                                    .overlay(RoundedRectangle(cornerRadius: 7, style: .continuous).stroke(p.brandEmerald.swiftUIColor.opacity(0.32), lineWidth: 1))
                                    .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
                                }
                                .buttonStyle(.plain)
                                .focusEffectDisabled()
                                .help(src.path)
                            }
                        }
                    }
                }
            }

            // Visual Client Source Selector Grid (replaces ugly red macOS Picker)
            VStack(alignment: .leading, spacing: 7) {
                HStack {
                    Text("SOURCE FORMAT")
                        .font(.system(size: 10, weight: .semibold))
                        .tracking(0.5)
                        .foregroundStyle(p.muted.swiftUIColor)
                    Spacer()
                    if let hint = selectedFormat?.exportHint, !hint.isEmpty {
                        Text(hint)
                            .font(.system(size: 11))
                            .foregroundStyle(p.muted.swiftUIColor)
                            .lineLimit(1)
                    }
                }
                LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 6), count: 4), spacing: 6) {
                    ForEach(formats) { fmt in
                        let active = selectedFormatId == fmt.id
                        Button {
                            selectedFormatId = fmt.id
                            runPreview()
                        } label: {
                            HStack(spacing: 6) {
                                Image(systemName: iconName(for: fmt.id))
                                    .font(.system(size: 11, weight: .medium))
                                    .foregroundStyle(active ? p.brandEmerald.swiftUIColor : p.muted.swiftUIColor)
                                    .frame(width: 14)
                                Text(shortLabel(for: fmt))
                                    .font(.system(size: 11.5, weight: active ? .semibold : .medium))
                                    .foregroundStyle(active ? p.text.swiftUIColor : p.muted.swiftUIColor)
                                    .lineLimit(1)
                                Spacer(minLength: 0)
                            }
                            .padding(.horizontal, 9)
                            .padding(.vertical, 7)
                            .background(active ? p.brandEmerald.swiftUIColor.opacity(0.11) : p.canvas.swiftUIColor)
                            .overlay(
                                RoundedRectangle(cornerRadius: 7, style: .continuous)
                                    .stroke(active ? p.brandEmerald.swiftUIColor.opacity(0.75) : p.border.swiftUIColor, lineWidth: active ? 1.2 : 1)
                            )
                            .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
                        }
                        .buttonStyle(.plain)
                        .focusEffectDisabled()
                    }
                }
            }

            // Modern Drag-and-Drop Zone + File / Clipboard Actions
            VStack(spacing: 8) {
                VStack(spacing: 8) {
                    Image(systemName: filenameHint != nil ? "checkmark.circle.fill" : "arrow.up.doc")
                        .font(.system(size: 20))
                        .foregroundStyle(filenameHint != nil || isDropTargeted ? p.brandEmerald.swiftUIColor : p.muted.swiftUIColor)
                    Text(filenameHint.map { "Loaded \($0)" } ?? "Drop a config or export file here")
                        .font(.system(size: 12.5, weight: .semibold))
                        .foregroundStyle(p.text.swiftUIColor)
                    HStack(spacing: 8) {
                        Button { pickImportFile() } label: {
                            Label("Choose File…", systemImage: "folder")
                        }
                        .buttonStyle(TBOutlineButtonStyle(palette: p))

                        Button {
                            if let clip = NSPasteboard.general.string(forType: .string), !clip.isEmpty {
                                filenameHint = "Clipboard"
                                rawContent = clip
                                runPreview()
                            }
                        } label: {
                            Label("Paste Clipboard", systemImage: "doc.on.clipboard")
                        }
                        .buttonStyle(TBOutlineButtonStyle(palette: p))

                        Button {
                            withAnimation(.easeInOut(duration: 0.15)) { showRawPaste.toggle() }
                        } label: {
                            Label(showRawPaste ? "Hide Editor" : "Paste Text", systemImage: "text.alignleft")
                        }
                        .buttonStyle(TBOutlineButtonStyle(palette: p))

                        if !rawContent.isEmpty {
                            Button {
                                rawContent = ""; filenameHint = nil; preview = nil; selectedHostIds = []; errorMessage = nil
                            } label: {
                                Image(systemName: "trash")
                                    .font(.system(size: 11))
                            }
                            .buttonStyle(TBOutlineButtonStyle(palette: p))
                            .help("Clear loaded data")
                        }
                    }
                }
                .padding(.vertical, 14)
                .frame(maxWidth: .infinity)
                .background(isDropTargeted ? p.brandEmerald.swiftUIColor.opacity(0.08) : p.canvas.swiftUIColor)
                .overlay(
                    RoundedRectangle(cornerRadius: 10, style: .continuous)
                        .strokeBorder(
                            isDropTargeted ? p.brandEmerald.swiftUIColor : p.border.swiftUIColor,
                            style: StrokeStyle(lineWidth: 1.2, dash: [5, 4])
                        )
                )
                .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
                .onDrop(of: [.fileURL], isTargeted: $isDropTargeted) { providers in
                    guard let provider = providers.first else { return false }
                    _ = provider.loadObject(ofClass: URL.self) { url, _ in
                        guard let url else { return }
                        DispatchQueue.main.async {
                            loadFromPath(url, formatOverride: nil)
                        }
                    }
                    return true
                }

                if showRawPaste {
                    TextEditor(text: $rawContent)
                        .font(.system(size: 11.5, design: .monospaced))
                        .foregroundStyle(p.text.swiftUIColor)
                        .scrollContentBackground(.hidden)
                        .padding(8)
                        .frame(height: 92)
                        .background(p.canvas.swiftUIColor)
                        .overlay(RoundedRectangle(cornerRadius: 8).stroke(p.border.swiftUIColor, lineWidth: 1))
                        .clipShape(RoundedRectangle(cornerRadius: 8))
                        .onChange(of: rawContent) { _, _ in runPreview() }
                }
            }

            if let errorMessage {
                HStack(spacing: 8) {
                    Image(systemName: "exclamationmark.triangle.fill").font(.system(size: 11.5))
                    Text(errorMessage).font(.system(size: 12))
                }
                .foregroundStyle(EnvironmentTier.production.accentHex.swiftUIColor)
                .padding(10)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(EnvironmentTier.production.accentHex.swiftUIColor.opacity(0.10))
                .clipShape(RoundedRectangle(cornerRadius: 8))
            } else if let preview {
                VStack(alignment: .leading, spacing: 7) {
                    HStack(spacing: 8) {
                        Text(preview.detectedFormatName)
                            .font(.system(size: 10.5, weight: .bold))
                            .padding(.horizontal, 8)
                            .padding(.vertical, 3)
                            .background(p.brandEmerald.swiftUIColor.opacity(0.16))
                            .foregroundStyle(p.brandEmerald.swiftUIColor)
                            .clipShape(Capsule())
                        Text("\(selectedHostCount) of \(preview.hosts.count) host(s) selected · \(preview.tunnels.count) tunnel(s)")
                            .font(.system(size: 11.5, weight: .medium))
                            .foregroundStyle(p.text.swiftUIColor)
                        Spacer()
                        if !preview.hosts.isEmpty {
                            Button(selectedHostIds.count == preview.hosts.count ? "Deselect All" : "Select All") {
                                if selectedHostIds.count == preview.hosts.count {
                                    selectedHostIds.removeAll()
                                } else {
                                    selectedHostIds = Set(preview.hosts.map(\.id))
                                }
                            }
                            .buttonStyle(.plain)
                            .focusEffectDisabled()
                            .font(.system(size: 11, weight: .semibold))
                            .foregroundStyle(p.brandEmerald.swiftUIColor)
                        }
                    }

                    if preview.hosts.isEmpty {
                        Text("No importable hosts found. Try picking a specific source format above.")
                            .font(.system(size: 12))
                            .foregroundStyle(p.muted.swiftUIColor)
                            .padding(10)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .background(p.canvas.swiftUIColor)
                            .clipShape(RoundedRectangle(cornerRadius: 8))
                    } else {
                        ScrollView {
                            VStack(spacing: 4) {
                                ForEach(preview.hosts.prefix(100)) { host in
                                    let checked = selectedHostIds.contains(host.id)
                                    Button {
                                        if checked { selectedHostIds.remove(host.id) }
                                        else { selectedHostIds.insert(host.id) }
                                    } label: {
                                        HStack(spacing: 9) {
                                            Image(systemName: checked ? "checkmark.circle.fill" : "circle")
                                                .font(.system(size: 13.5))
                                                .foregroundStyle(checked ? p.brandEmerald.swiftUIColor : p.muted.swiftUIColor)
                                            TBProtocolBadge(proto: host.protocolKind, size: 22)
                                            VStack(alignment: .leading, spacing: 1) {
                                                Text(host.label)
                                                    .font(.system(size: 12, weight: .semibold))
                                                    .foregroundStyle(p.text.swiftUIColor)
                                                Text("\(host.username.isEmpty ? "default" : host.username)@\(host.address)\(host.port > 0 ? ":\(host.port)" : "")")
                                                    .font(.system(size: 10.5, design: .monospaced))
                                                    .foregroundStyle(p.muted.swiftUIColor)
                                            }
                                            Spacer()
                                            if !host.groupName.isEmpty {
                                                Text(host.groupName)
                                                    .font(.system(size: 10))
                                                    .foregroundStyle(p.muted.swiftUIColor)
                                                    .padding(.horizontal, 6)
                                                    .padding(.vertical, 2)
                                                    .background(p.toolbar.swiftUIColor)
                                                    .clipShape(RoundedRectangle(cornerRadius: 4))
                                            }
                                        }
                                        .padding(.horizontal, 10)
                                        .padding(.vertical, 6)
                                        .background(p.canvas.swiftUIColor)
                                        .overlay(
                                            RoundedRectangle(cornerRadius: 7, style: .continuous)
                                                .stroke(checked ? p.border.swiftUIColor : Color.clear, lineWidth: 1)
                                        )
                                        .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
                                    }
                                    .buttonStyle(.plain)
                                    .focusEffectDisabled()
                                }
                            }
                        }
                        .frame(maxHeight: 165)
                    }
                }
            }

            // Footer
            HStack(spacing: 8) {
                HStack(spacing: 5) {
                    Image(systemName: "lock.fill")
                        .font(.system(size: 10))
                        .foregroundStyle(p.brandEmerald.swiftUIColor)
                    Text("Keys & credentials stay encrypted locally on your Mac.")
                        .font(.system(size: 11))
                        .foregroundStyle(p.muted.swiftUIColor)
                }
                Spacer()
                Button("Cancel") { dismiss() }
                    .buttonStyle(TBOutlineButtonStyle(palette: p))
                Button(importButtonTitle) {
                    if let preview {
                        let chosen = preview.hosts.filter { selectedHostIds.contains($0.id) }
                        if !chosen.isEmpty {
                            let filtered = ImportPreviewResult(
                                detectedFormatId: preview.detectedFormatId,
                                detectedFormatName: preview.detectedFormatName,
                                hosts: chosen,
                                tunnels: preview.tunnels,
                                warnings: preview.warnings
                            )
                            state.commitImport(filtered)
                            dismiss()
                        }
                    }
                }
                .disabled(selectedHostCount == 0)
                .buttonStyle(TBPrimaryEmeraldButtonStyle())
            }
        }
        .padding(20)
        .frame(width: 680)
        .background(p.panel.swiftUIColor)
        .tint(p.brandEmerald.swiftUIColor)
        .onAppear {
            formats = NativeImport.supportedFormats()
            localSources = NativeImport.discoverLocalSources()
        }
    }

    private var selectedHostCount: Int {
        guard let preview else { return 0 }
        return preview.hosts.filter { selectedHostIds.contains($0.id) }.count
    }

    private var importButtonTitle: String {
        let count = selectedHostCount
        guard count > 0 else { return "Import Hosts" }
        return count == 1 ? "Import 1 Host" : "Import \(count) Hosts"
    }

    private func pickImportFile() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.canChooseDirectories = true
        panel.allowsMultipleSelection = false
        panel.prompt = "Select File"
        if panel.runModal() == .OK, let url = panel.url {
            loadFromPath(url, formatOverride: nil)
        }
    }

    private func loadFromPath(_ url: URL, formatOverride: String?) {
        var isDir: ObjCBool = false
        guard FileManager.default.fileExists(atPath: url.path, isDirectory: &isDir) else {
            errorMessage = "File not found: \(url.path)"
            return
        }
        if isDir.boolValue {
            var combined = ""
            if let files = try? FileManager.default.contentsOfDirectory(at: url, includingPropertiesForKeys: nil) {
                for file in files {
                    if let text = try? String(contentsOf: file, encoding: .utf8) {
                        combined += "[\(file.lastPathComponent)]\n\(text)\n"
                    }
                }
            }
            filenameHint = url.lastPathComponent
            if let formatOverride { selectedFormatId = formatOverride }
            rawContent = combined
            runPreview()
            return
        }
        guard let text = try? String(contentsOf: url, encoding: .utf8) else {
            errorMessage = "Could not read UTF-8 text from \(url.lastPathComponent)"
            return
        }
        filenameHint = url.lastPathComponent
        if let formatOverride { selectedFormatId = formatOverride }
        rawContent = text
        runPreview()
    }

    private func runPreview() {
        let trimmed = rawContent.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else {
            preview = nil
            selectedHostIds = []
            errorMessage = nil
            return
        }
        switch NativeImport.parse(
            format: selectedFormatId,
            content: rawContent,
            filename: filenameHint,
            vaultId: state.effectiveWriteVaultScope
        ) {
        case let .success(res):
            preview = res
            selectedHostIds = Set(res.hosts.map(\.id))
            errorMessage = nil
        case let .failure(err):
            preview = nil
            selectedHostIds = []
            errorMessage = err.localizedDescription
        }
    }
}

// MARK: - 2026 Signed OTA Software Updates Sheet

struct TermBaseUpdateSheet: View {
    @Bindable var state: TermBaseAppState
    @Environment(\.dismiss) private var dismiss

    private var p: TermBasePalette { state.palette }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            // Header
            HStack(spacing: 12) {
                TBTerminalAppMark(size: 38)
                VStack(alignment: .leading, spacing: 2) {
                    Text("Software Updates")
                        .font(.system(size: 16, weight: .bold))
                        .foregroundStyle(p.text.swiftUIColor)
                    Text("Installed v\(TermBaseUpdater.currentAppVersion) (build \(TermBaseUpdater.currentAppBuild)) · \(TermBaseUpdater.currentArch)")
                        .font(.system(size: 11.5, design: .monospaced))
                        .foregroundStyle(p.muted.swiftUIColor)
                }
                Spacer()
                TBModalCloseButton(palette: p) { dismiss() }
            }
            .padding(.horizontal, 20)
            .padding(.top, 18)
            .padding(.bottom, 14)

            Rectangle().fill(p.border.swiftUIColor).frame(height: 1)

            // Status Body
            VStack(alignment: .leading, spacing: 14) {
                statusCard
                Toggle(isOn: $state.autoCheckUpdates) {
                    Text("Check for updates automatically on launch")
                        .font(.system(size: 12))
                        .foregroundStyle(p.muted.swiftUIColor)
                }
                .toggleStyle(.checkbox)
            }
            .padding(20)

            Rectangle().fill(p.border.swiftUIColor).frame(height: 1)

            // Footer Actions
            HStack(spacing: 10) {
                HStack(spacing: 5) {
                    PixelHavenLogoMark().frame(width: 11, height: 11)
                    Text(state.isSelfHosted ? state.serverOrigin : "api.termbase.app")
                        .font(.system(size: 10.5, design: .monospaced))
                        .foregroundStyle(p.subtle.swiftUIColor)
                        .lineLimit(1)
                }
                Spacer()
                footerButtons
            }
            .padding(.horizontal, 20)
            .padding(.vertical, 12)
            .background(p.rail.swiftUIColor)
        }
        .frame(width: 500)
        .background(p.panel.swiftUIColor)
        .preferredColorScheme(state.themeMode == .dark ? .dark : .light)
        .onAppear {
            if case .idle = state.updateStatus {
                Task { await state.checkForUpdatesAsync(silent: false) }
            }
        }
    }

    @ViewBuilder
    private var statusCard: some View {
        switch state.updateStatus {
        case .idle, .checking:
            HStack(spacing: 12) {
                ProgressView().controlSize(.small)
                VStack(alignment: .leading, spacing: 2) {
                    Text("Checking for updates…")
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundStyle(p.text.swiftUIColor)
                    Text("Verifying signed release manifest against \(state.serverOrigin).")
                        .font(.system(size: 11.5))
                        .foregroundStyle(p.muted.swiftUIColor)
                }
                Spacer()
            }
            .padding(14)
            .background(p.canvas.swiftUIColor)
            .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).stroke(p.border.swiftUIColor, lineWidth: 1))
            .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))

        case let .upToDate(version, build):
            HStack(spacing: 12) {
                ZStack {
                    Circle()
                        .fill(p.brandEmerald.swiftUIColor.opacity(0.16))
                        .frame(width: 34, height: 34)
                    Image(systemName: "checkmark.seal.fill")
                        .font(.system(size: 16))
                        .foregroundStyle(p.brandEmerald.swiftUIColor)
                }
                VStack(alignment: .leading, spacing: 3) {
                    Text("TermBase is up to date")
                        .font(.system(size: 13.5, weight: .semibold))
                        .foregroundStyle(p.text.swiftUIColor)
                    Text("You are running the latest verified release (v\(version), build \(build)).")
                        .font(.system(size: 11.5))
                        .foregroundStyle(p.muted.swiftUIColor)
                }
                Spacer()
            }
            .padding(14)
            .background(p.canvas.swiftUIColor)
            .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).stroke(p.border.swiftUIColor, lineWidth: 1))
            .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))

        case let .disabled(msg):
            HStack(spacing: 12) {
                Image(systemName: "lock.shield")
                    .font(.system(size: 18))
                    .foregroundStyle(p.muted.swiftUIColor)
                VStack(alignment: .leading, spacing: 3) {
                    Text("Managed by Administrator")
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundStyle(p.text.swiftUIColor)
                    Text(msg)
                        .font(.system(size: 11.5))
                        .foregroundStyle(p.muted.swiftUIColor)
                }
                Spacer()
            }
            .padding(14)
            .background(p.canvas.swiftUIColor)
            .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).stroke(p.border.swiftUIColor, lineWidth: 1))
            .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))

        case let .available(resp, verified):
            VStack(alignment: .leading, spacing: 10) {
                HStack(spacing: 8) {
                    Text("TermBase v\(resp.latest_version)")
                        .font(.system(size: 14, weight: .bold))
                        .foregroundStyle(p.text.swiftUIColor)
                    Text("build \(resp.build_number)")
                        .font(.system(size: 10.5, weight: .semibold, design: .monospaced))
                        .foregroundStyle(p.muted.swiftUIColor)
                        .padding(.horizontal, 6)
                        .padding(.vertical, 2)
                        .background(p.toolbar.swiftUIColor)
                        .clipShape(Capsule())
                    Spacer()
                    if verified {
                        HStack(spacing: 4) {
                            Image(systemName: "checkmark.shield.fill")
                                .font(.system(size: 10))
                            Text("Signature Verified")
                                .font(.system(size: 10, weight: .semibold))
                        }
                        .foregroundStyle(p.brandEmerald.swiftUIColor)
                        .padding(.horizontal, 7)
                        .padding(.vertical, 3)
                        .background(p.brandEmerald.swiftUIColor.opacity(0.14))
                        .clipShape(Capsule())
                    }
                }

                if !resp.release_notes.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                    ScrollView {
                        Text(resp.release_notes)
                            .font(.system(size: 12))
                            .foregroundStyle(p.text.swiftUIColor)
                            .frame(maxWidth: .infinity, alignment: .leading)
                    }
                    .frame(maxHeight: 120)
                    .padding(10)
                    .background(p.panel.swiftUIColor)
                    .overlay(RoundedRectangle(cornerRadius: 7, style: .continuous).stroke(p.border.swiftUIColor, lineWidth: 1))
                    .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
                }

                if let art = resp.artifact {
                    HStack(spacing: 8) {
                        Text(art.filename)
                            .font(.system(size: 10.5, design: .monospaced))
                            .foregroundStyle(p.muted.swiftUIColor)
                            .lineLimit(1)
                        Spacer()
                        Text(formatBytes(art.size_bytes))
                            .font(.system(size: 10.5, design: .monospaced))
                            .foregroundStyle(p.subtle.swiftUIColor)
                    }
                }
            }
            .padding(14)
            .background(p.canvas.swiftUIColor)
            .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).stroke(p.brandEmerald.swiftUIColor.opacity(0.35), lineWidth: 1))
            .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))

        case let .downloading(progress, received, total):
            VStack(alignment: .leading, spacing: 10) {
                HStack {
                    Text("Downloading update…")
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundStyle(p.text.swiftUIColor)
                    Spacer()
                    Text("\(Int((progress * 100).rounded()))%")
                        .font(.system(size: 11.5, weight: .semibold, design: .monospaced))
                        .foregroundStyle(p.brandEmerald.swiftUIColor)
                }
                ProgressView(value: progress, total: 1.0)
                    .tint(p.brandEmerald.swiftUIColor)
                Text(total > 0 ? "\(formatBytes(received)) of \(formatBytes(total))" : formatBytes(received))
                    .font(.system(size: 11, design: .monospaced))
                    .foregroundStyle(p.muted.swiftUIColor)
            }
            .padding(14)
            .background(p.canvas.swiftUIColor)
            .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).stroke(p.border.swiftUIColor, lineWidth: 1))
            .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))

        case let .verifying(stage):
            HStack(spacing: 12) {
                ProgressView().controlSize(.small)
                VStack(alignment: .leading, spacing: 2) {
                    Text("Verifying integrity & signature")
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundStyle(p.text.swiftUIColor)
                    Text(stage)
                        .font(.system(size: 11.5))
                        .foregroundStyle(p.muted.swiftUIColor)
                }
                Spacer()
            }
            .padding(14)
            .background(p.canvas.swiftUIColor)
            .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).stroke(p.border.swiftUIColor, lineWidth: 1))
            .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))

        case let .readyToInstall(_, version, build):
            HStack(spacing: 12) {
                ZStack {
                    Circle()
                        .fill(p.brandEmerald.swiftUIColor.opacity(0.18))
                        .frame(width: 34, height: 34)
                    Image(systemName: "arrow.triangle.2.circlepath.circle.fill")
                        .font(.system(size: 17))
                        .foregroundStyle(p.brandEmerald.swiftUIColor)
                }
                VStack(alignment: .leading, spacing: 3) {
                    Text("Ready to install v\(version) (build \(build))")
                        .font(.system(size: 13.5, weight: .semibold))
                        .foregroundStyle(p.text.swiftUIColor)
                    Text("Checksum and Apple Developer ID signature verified. TermBase will swap in place and relaunch.")
                        .font(.system(size: 11.5))
                        .foregroundStyle(p.muted.swiftUIColor)
                }
                Spacer()
            }
            .padding(14)
            .background(p.canvas.swiftUIColor)
            .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).stroke(p.brandEmerald.swiftUIColor.opacity(0.45), lineWidth: 1))
            .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))

        case let .failed(msg):
            HStack(alignment: .top, spacing: 10) {
                Image(systemName: "exclamationmark.triangle.fill")
                    .font(.system(size: 15))
                    .foregroundStyle(EnvironmentTier.production.accentHex.swiftUIColor)
                VStack(alignment: .leading, spacing: 3) {
                    Text("Update Check Failed")
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundStyle(p.text.swiftUIColor)
                    Text(msg)
                        .font(.system(size: 11.5))
                        .foregroundStyle(p.muted.swiftUIColor)
                }
                Spacer()
            }
            .padding(14)
            .background(p.canvas.swiftUIColor)
            .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).stroke(EnvironmentTier.production.accentHex.swiftUIColor.opacity(0.45), lineWidth: 1))
            .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
        }
    }

    @ViewBuilder
    private var footerButtons: some View {
        switch state.updateStatus {
        case .checking, .downloading, .verifying:
            Button("Hide") { dismiss() }
                .buttonStyle(TBOutlineButtonStyle(palette: p))

        case let .available(resp, _):
            if let art = resp.artifact, let url = URL(string: art.download_url) {
                Button("Download in Browser") {
                    NSWorkspace.shared.open(url)
                }
                .buttonStyle(TBOutlineButtonStyle(palette: p))
            }
            Button("Download & Verify") {
                Task { await state.downloadAndStageUpdateAsync() }
            }
            .buttonStyle(TBPrimaryEmeraldButtonStyle())

        case .readyToInstall:
            Button("Later") { dismiss() }
                .buttonStyle(TBOutlineButtonStyle(palette: p))
            Button("Install & Relaunch") {
                state.installStagedUpdateAndQuit {
                    if let delegate = TermBaseAppDelegate.shared {
                        delegate.quitApplication(force: true)
                    } else {
                        state.dismissAllModals()
                        NSApplication.shared.terminate(nil)
                        DispatchQueue.main.asyncAfter(deadline: .now() + 0.8) {
                            Darwin.exit(0)
                        }
                    }
                }
            }
            .buttonStyle(TBPrimaryEmeraldButtonStyle())

        case .idle, .upToDate, .disabled, .failed:
            Button("Check Now") {
                Task { await state.checkForUpdatesAsync(silent: false) }
            }
            .buttonStyle(TBPrimaryEmeraldButtonStyle())
        }
    }

    private func formatBytes(_ bytes: Int64) -> String {
        ByteCountFormatter.string(fromByteCount: max(0, bytes), countStyle: .file)
    }
}

// MARK: - 2026 Termius-Style Group Editor Sheet

struct GroupEditorSheet: View {
    @Bindable var state: TermBaseAppState
    let existing: SavedGroup?
    @Environment(\.dismiss) private var dismiss

    @State private var name = ""
    @State private var parentGroupId: String? = nil
    @State private var defaultUsername = ""
    @State private var environment: EnvironmentTier? = nil
    @State private var tagsText = ""
    @State private var didLoad = false

    private var p: TermBasePalette { state.palette }

    private var eligibleParents: [SavedGroup] {
        state.groups
            .filter { $0.id != existing?.id }
            .sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 12) {
                ZStack {
                    RoundedRectangle(cornerRadius: 10, style: .continuous)
                        .fill((environment?.accentHex.swiftUIColor ?? p.brandEmerald.swiftUIColor).opacity(0.16))
                        .frame(width: 36, height: 36)
                    Image(systemName: "folder.fill")
                        .font(.system(size: 16))
                        .foregroundStyle(environment?.accentHex.swiftUIColor ?? p.brandEmerald.swiftUIColor)
                }
                VStack(alignment: .leading, spacing: 2) {
                    Text(existing == nil ? "New Host Group" : "Edit Group")
                        .font(.system(size: 15.5, weight: .bold))
                        .foregroundStyle(p.text.swiftUIColor)
                    Text("Organize hosts and subgroups with optional inherited defaults.")
                        .font(.system(size: 11.5))
                        .foregroundStyle(p.muted.swiftUIColor)
                }
                Spacer()
                TBModalCloseButton(palette: p) { dismiss() }
            }
            .padding(.horizontal, 20)
            .padding(.top, 18)
            .padding(.bottom, 14)

            Rectangle().fill(p.border.swiftUIColor).frame(height: 1)

            VStack(alignment: .leading, spacing: 14) {
                VStack(alignment: .leading, spacing: 5) {
                    Text("Group Name")
                        .font(.system(size: 11.5, weight: .semibold))
                        .foregroundStyle(p.muted.swiftUIColor)
                    TBTextInputField(placeholder: "e.g. Production, Homelab, Windows Servers", text: $name, icon: "folder", palette: p) {
                        saveGroup()
                    }
                }

                HStack(spacing: 12) {
                    VStack(alignment: .leading, spacing: 5) {
                        Text("Parent Group")
                            .font(.system(size: 11.5, weight: .semibold))
                            .foregroundStyle(p.muted.swiftUIColor)
                        let parentLabel = parentGroupId.flatMap { pid in state.groups.first(where: { $0.id == pid })?.name } ?? "None (Top Level)"
                        TBSelectMenu(title: parentLabel, icon: "arrow.turn.down.right", palette: p) {
                            Button("None (Top Level)") { parentGroupId = nil }
                            if !eligibleParents.isEmpty {
                                Divider()
                                ForEach(eligibleParents) { grp in
                                    Button(grp.name) { parentGroupId = grp.id }
                                }
                            }
                        }
                    }

                    VStack(alignment: .leading, spacing: 5) {
                        Text("Environment Accent")
                            .font(.system(size: 11.5, weight: .semibold))
                            .foregroundStyle(p.muted.swiftUIColor)
                        let envLabel = environment?.badgeTitle.capitalized ?? "Neutral (Default)"
                        TBSelectMenu(title: envLabel, icon: "circle.fill", palette: p) {
                            Button("Neutral (Default)") { environment = nil }
                            Divider()
                            ForEach(EnvironmentTier.allCases, id: \.self) { tier in
                                Button(tier.badgeTitle.capitalized) { environment = tier }
                            }
                        }
                    }
                }

                HStack(spacing: 12) {
                    VStack(alignment: .leading, spacing: 5) {
                        Text("Default Username (optional)")
                            .font(.system(size: 11.5, weight: .semibold))
                            .foregroundStyle(p.muted.swiftUIColor)
                        TBTextInputField(placeholder: "e.g. ubuntu, Administrator", text: $defaultUsername, icon: "person", mono: true, palette: p)
                    }

                    VStack(alignment: .leading, spacing: 5) {
                        Text("Tags (comma-separated)")
                            .font(.system(size: 11.5, weight: .semibold))
                            .foregroundStyle(p.muted.swiftUIColor)
                        TBTextInputField(placeholder: "aws, prod, rdp", text: $tagsText, icon: "tag", palette: p)
                    }
                }
            }
            .padding(20)

            Rectangle().fill(p.border.swiftUIColor).frame(height: 1)

            HStack(spacing: 10) {
                if let existing {
                    Button("Delete Group") {
                        state.deleteGroup(id: existing.id)
                        dismiss()
                    }
                    .buttonStyle(TBOutlineButtonStyle(palette: p))
                    .foregroundStyle(EnvironmentTier.production.accentHex.swiftUIColor)
                }
                Spacer()
                Button("Cancel") { dismiss() }
                    .buttonStyle(TBOutlineButtonStyle(palette: p))
                Button(existing == nil ? "Create Group" : "Save Group") {
                    saveGroup()
                }
                .buttonStyle(TBPrimaryEmeraldButtonStyle())
                .disabled(name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
            .padding(.horizontal, 20)
            .padding(.vertical, 12)
            .background(p.rail.swiftUIColor)
        }
        .frame(width: 480)
        .background(p.panel.swiftUIColor)
        .preferredColorScheme(state.themeMode == .dark ? .dark : .light)
        .onAppear {
            guard !didLoad else { return }
            didLoad = true
            if let g = existing {
                name = g.name
                parentGroupId = g.parentGroupId
                defaultUsername = g.defaultUsername
                environment = g.environment
                tagsText = g.tags.joined(separator: ", ")
            } else {
                parentGroupId = state.activeGroupId
            }
        }
    }

    private func saveGroup() {
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        let tags = tagsText
            .split(separator: ",")
            .map { $0.trimmingCharacters(in: .whitespaces) }
            .filter { !$0.isEmpty }
        let group = SavedGroup(
            id: existing?.id ?? "grp-\(UUID().uuidString.prefix(8).lowercased())",
            vaultId: state.effectiveWriteVaultScope,
            parentGroupId: parentGroupId,
            name: trimmed,
            defaultUsername: defaultUsername.trimmingCharacters(in: .whitespacesAndNewlines),
            environment: environment,
            safeMode: environment == .production ? .guarded : (environment == .staging ? .alert : nil),
            tags: tags
        )
        state.upsertGroup(group)
        dismiss()
    }
}

// MARK: - AI Agents & Local MCP Server Setup Sheet (Zero Keychain Access)

struct McpServerSheet: View {
    enum ClientPreset: String, CaseIterable, Identifiable {
        case claudeCode = "Claude Code"
        case claudeDesktop = "Claude Desktop"
        case cursor = "Cursor"
        case antigravity = "Antigravity"
        case codex = "Codex"
        case vsCode = "VS Code"

        var id: String { rawValue }

        var configPathHint: String {
            switch self {
            case .claudeCode: "Run in your terminal (registers globally for Claude Code)"
            case .claudeDesktop: "~/Library/Application Support/Claude/claude_desktop_config.json"
            case .cursor: "~/.cursor/mcp.json"
            case .antigravity: "~/.gemini/antigravity/mcp_config.json"
            case .codex: "~/.codex/config.toml"
            case .vsCode: ".vscode/mcp.json"
            }
        }
    }

    @Bindable var state: TermBaseAppState
    @Environment(\.dismiss) private var dismiss
    @State private var selectedClient: ClientPreset = .claudeCode
    @State private var allowMutating = false
    @State private var copied = false

    private var resolvedCliPath: String {
        let bundled = Bundle.main.bundleURL.appendingPathComponent("Contents/Helpers/termbase").path
        if FileManager.default.isExecutableFile(atPath: bundled) { return bundled }
        let installed = "/Applications/TermBase.app/Contents/Helpers/termbase"
        if FileManager.default.isExecutableFile(atPath: installed) { return installed }
        if FileManager.default.isExecutableFile(atPath: "/usr/local/bin/termbase") { return "/usr/local/bin/termbase" }
        return installed
    }

    private var mcpArgs: [String] {
        allowMutating ? ["mcp", "serve", "--allow-mutating"] : ["mcp", "serve"]
    }

    private var configSnippet: String {
        let bin = resolvedCliPath
        let argsJson = mcpArgs.map { "\"\($0)\"" }.joined(separator: ", ")
        switch selectedClient {
        case .claudeCode:
            return "claude mcp add termbase -- \"\(bin)\" \(mcpArgs.joined(separator: " "))"
        case .codex:
            return """
            [mcp_servers.termbase]
            command = "\(bin)"
            args = [\(argsJson)]
            """
        case .vsCode:
            return """
            {
              "servers": {
                "termbase": {
                  "type": "stdio",
                  "command": "\(bin)",
                  "args": [\(argsJson)]
                }
              }
            }
            """
        case .claudeDesktop, .cursor, .antigravity:
            return """
            {
              "mcpServers": {
                "termbase": {
                  "command": "\(bin)",
                  "args": [\(argsJson)]
                }
              }
            }
            """
        }
    }

    var body: some View {
        let p = state.palette
        let emerald = p.brandEmerald.swiftUIColor
        VStack(alignment: .leading, spacing: 14) {
            HStack(spacing: 10) {
                Image(systemName: "point.3.connected.trianglepath.dotted")
                    .font(.system(size: 18, weight: .semibold))
                    .foregroundStyle(emerald)
                    .frame(width: 34, height: 34)
                    .background(emerald.opacity(0.14), in: RoundedRectangle(cornerRadius: 8))
                VStack(alignment: .leading, spacing: 2) {
                    Text("AI Agents & MCP Server")
                        .font(.system(size: 16, weight: .bold))
                        .foregroundStyle(p.text.swiftUIColor)
                    Text("Let any MCP-compatible AI agent use your TermBase vaults, hosts, SSH, and SFTP.")
                        .font(.system(size: 12))
                        .foregroundStyle(p.muted.swiftUIColor)
                }
                Spacer()
                Button("Done") { dismiss() }
                    .keyboardShortcut(.cancelAction)
            }

            HStack(alignment: .top, spacing: 10) {
                Image(systemName: "lock.shield.fill")
                    .font(.system(size: 14))
                    .foregroundStyle(emerald)
                    .padding(.top, 1)
                VStack(alignment: .leading, spacing: 2) {
                    Text("Zero Keychain Access — Enforced in Core")
                        .font(.system(size: 12, weight: .semibold))
                        .foregroundStyle(p.text.swiftUIColor)
                    Text("Keychain entries, SSH private keys, passwords, passphrases, and OAuth tokens are NEVER exposed to MCP clients. Remote SSH & SFTP commands authenticate transparently inside TermBase's local process and are gated by Production Safe Mode.")
                        .font(.system(size: 11.5))
                        .foregroundStyle(p.muted.swiftUIColor)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            .padding(10)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(emerald.opacity(0.08), in: RoundedRectangle(cornerRadius: 8))
            .overlay(RoundedRectangle(cornerRadius: 8).stroke(emerald.opacity(0.35), lineWidth: 1))

            HStack(spacing: 6) {
                ForEach(ClientPreset.allCases) { preset in
                    let active = selectedClient == preset
                    Button {
                        selectedClient = preset
                        copied = false
                    } label: {
                        Text(preset.rawValue)
                            .font(.system(size: 11.5, weight: active ? .semibold : .medium))
                            .foregroundStyle(active ? Color.white : p.muted.swiftUIColor)
                            .padding(.horizontal, 10)
                            .padding(.vertical, 5)
                            .background(active ? emerald : p.panel.swiftUIColor, in: RoundedRectangle(cornerRadius: 6))
                            .overlay(RoundedRectangle(cornerRadius: 6).stroke(active ? emerald : p.border.swiftUIColor, lineWidth: 1))
                    }
                    .buttonStyle(.plain)
                }
            }

            Toggle(isOn: $allowMutating) {
                VStack(alignment: .leading, spacing: 1) {
                    Text("Allow non-destructive mutating commands (--allow-mutating)")
                        .font(.system(size: 12, weight: .medium))
                        .foregroundStyle(p.text.swiftUIColor)
                    Text("Off by default (read-only diagnostics). Even when enabled, destructive commands remain blocked and Production requires explicit confirmation.")
                        .font(.system(size: 11))
                        .foregroundStyle(p.muted.swiftUIColor)
                }
            }
            .toggleStyle(.checkbox)

            VStack(alignment: .leading, spacing: 6) {
                HStack {
                    Text(selectedClient.configPathHint)
                        .font(.system(size: 11, design: .monospaced))
                        .foregroundStyle(p.muted.swiftUIColor)
                    Spacer()
                    Button {
                        NSPasteboard.general.clearContents()
                        NSPasteboard.general.setString(configSnippet, forType: .string)
                        copied = true
                        state.showToast("Copied \(selectedClient.rawValue) MCP config")
                    } label: {
                        Label(copied ? "Copied" : "Copy Config", systemImage: copied ? "checkmark" : "doc.on.doc")
                            .font(.system(size: 11.5, weight: .semibold))
                    }
                    .buttonStyle(.borderedProminent)
                    .tint(emerald)
                    .controlSize(.small)
                }

                ScrollView(.horizontal, showsIndicators: true) {
                    Text(configSnippet)
                        .font(.system(size: 11.5, design: .monospaced))
                        .foregroundStyle(p.text.swiftUIColor)
                        .textSelection(.enabled)
                        .padding(10)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                .background(p.panel.swiftUIColor, in: RoundedRectangle(cornerRadius: 8))
                .overlay(RoundedRectangle(cornerRadius: 8).stroke(p.border.swiftUIColor, lineWidth: 1))
            }

            VStack(alignment: .leading, spacing: 4) {
                Text("AVAILABLE TOOLS (14 · ZERO SECRETS)")
                    .font(.system(size: 10, weight: .bold))
                    .foregroundStyle(p.muted.swiftUIColor)
                Text("Vaults & Inventory: list_vaults, list_groups, list_hosts, get_host, list_snippets, list_tunnels, list_workspaces, list_known_hosts")
                    .font(.system(size: 11, design: .monospaced))
                    .foregroundStyle(p.text.swiftUIColor)
                    .fixedSize(horizontal: false, vertical: true)
                Text("Live Operations: check_safemode, test_connection, ssh_exec, sftp_list, sftp_read, sftp_stat")
                    .font(.system(size: 11, design: .monospaced))
                    .foregroundStyle(p.text.swiftUIColor)
                    .fixedSize(horizontal: false, vertical: true)
                Text("Blocked Always: Keychain entries, private keys, passwords, OAuth tokens, hosts with ai_policy=never, destructive commands.")
                    .font(.system(size: 11))
                    .foregroundStyle(p.muted.swiftUIColor)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .padding(20)
        .frame(width: 640)
        .background(p.canvas.swiftUIColor)
    }
}
#endif
