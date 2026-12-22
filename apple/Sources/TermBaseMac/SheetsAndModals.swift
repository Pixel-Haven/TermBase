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
                TextField("General", text: $groupName)
                    .textFieldStyle(.plain)
                    .multilineTextAlignment(.trailing)
                    .font(.system(size: 13))
                    .foregroundStyle(p.text.swiftUIColor)
                    .frame(maxWidth: .infinity)
            }
            settingsDivider
            settingsRow("Vault Scope") {
                Menu {
                    Button {
                        vaultScope = "personal"
                    } label: {
                        Text(vaultScope == "personal" ? "✓ Personal Vault" : "Personal Vault")
                    }
                    ForEach(state.orgs) { org in
                        let sc = "org:\(org.id)"
                        Button {
                            vaultScope = sc
                        } label: {
                            Text(vaultScope == sc ? "✓ Org: \(org.name)" : "Org: \(org.name)")
                        }
                    }
                    ForEach(state.orgTeams) { team in
                        let sc = "team:\(team.id)"
                        Button {
                            vaultScope = sc
                        } label: {
                            Text(vaultScope == sc ? "✓ Team: \(team.name)" : "Team: \(team.name)")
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
                        TextField("Optional (e.g. CORP)", text: $rdpDomain)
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
                            TextField("Saved in macOS Keychain", text: $password)
                                .textFieldStyle(.plain)
                                .multilineTextAlignment(.trailing)
                                .font(.system(size: 13))
                        } else {
                            SecureField("Saved in macOS Keychain", text: $password)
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
                    }
                }
            }
            settingsFootnote("Passwords and private keys are stored exclusively in macOS Keychain (ThisDeviceOnly) — never written to plaintext vault JSON.")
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
                    Menu {
                        Button("None") { selectedKeychainId = "" }
                        ForEach(state.keychainItems) { item in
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
        vaultScope = state.activeVaultScope
        if let h = existing {
            label = h.label
            protocolKind = h.protocolKind
            address = h.address
            portText = h.port == 0 ? "" : String(h.port)
            username = h.username
            groupName = h.groupName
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
            if !selectedKeychainId.isEmpty {
                authMethod = .keychainRef
            }
            if let savedPw = state.hostPassword(for: h.id) { password = savedPw }
            if let savedPem = state.hostKeyPem(for: h.id), !savedPem.isEmpty {
                keyPem = savedPem
                authMethod = .privateKey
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
        if scope == "personal" { return "Personal Vault" }
        if scope.hasPrefix("org:"), let org = state.orgs.first(where: { "org:\($0.id)" == scope }) {
            return "Org: \(org.name)"
        }
        if scope.hasPrefix("team:"), let team = state.orgTeams.first(where: { "team:\($0.id)" == scope }) {
            return "Team: \(team.name)"
        }
        return scope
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

        let host = SavedHost(
            id: existing?.id ?? UUID().uuidString.lowercased(),
            vaultId: vaultScope,
            groupId: groupName.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? nil : groupName,
            label: resolvedLabel,
            username: username.trimmingCharacters(in: .whitespacesAndNewlines),
            address: trimmedAddr,
            port: UInt16(portText.trimmingCharacters(in: .whitespacesAndNewlines)) ?? protocolKind.defaultPort,
            protocolKind: protocolKind,
            environment: environment,
            safeMode: safeMode,
            groupName: groupName.isEmpty ? "General" : groupName,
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
        state.upsertHost(host, password: password.isEmpty ? nil : password, keyPem: keyPem.isEmpty ? nil : keyPem)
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

// MARK: - Command Palette

struct CommandPaletteSheet: View {
    @Bindable var state: TermBaseAppState
    @Environment(\.dismiss) private var dismiss
    @State private var query = ""

    var body: some View {
        let p = state.palette
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        let matchedHosts = state.hosts.filter { q.isEmpty || $0.label.lowercased().contains(q) || $0.address.lowercased().contains(q) }
        VStack(spacing: 0) {
            HStack(spacing: 8) {
                Image(systemName: "magnifyingglass")
                    .font(.system(size: 13))
                    .foregroundStyle(p.muted.swiftUIColor)
                TextField("Type a host, action, or section…", text: $query)
                    .textFieldStyle(.plain)
                    .font(.system(size: 14))
            }
            .padding(14)
            .background(p.toolbar.swiftUIColor)
            .overlay(Rectangle().frame(height: 1).foregroundStyle(p.border.swiftUIColor), alignment: .bottom)

            ScrollView {
                VStack(alignment: .leading, spacing: 3) {
                    sectionLabel("Actions")
                    paletteRow("New Local Shell Tab", icon: "apple.terminal", detail: "⌘T") {
                        state.openLocalShellTab()
                        dismiss()
                    }
                    paletteRow("New Host Connection", icon: "plus.circle", detail: "⌘N · SSH / RDP / Mosh / Serial") {
                        state.editingHost = nil
                        state.newHostSheetVisible = true
                        dismiss()
                    }
                    paletteRow("Import Connections from Competitors…", icon: "square.and.arrow.down", detail: "⌘⇧I · Termius, PuTTY, MobaXterm…") {
                        state.importSheetVisible = true
                        dismiss()
                    }
                    paletteRow("Open Inline AI Composer", icon: "sparkles", detail: "⌘⇧K") {
                        state.aiComposerVisible = true
                        dismiss()
                    }
                    paletteRow("Toggle Side Panel", icon: "sidebar.left", detail: "⌘B") {
                        state.sidebarVisible.toggle()
                        dismiss()
                    }
                    paletteRow("Account, Orgs & Nested Teams", icon: "person.3", detail: state.account?.email ?? "Sign In") {
                        state.accountModalVisible = true
                        dismiss()
                    }
                    paletteRow("Toggle Dark / Light Theme", icon: "circle.lefthalf.filled", detail: state.themeMode.rawValue) {
                        state.themeMode = state.themeMode == .dark ? .light : .dark
                        dismiss()
                    }
                    if !matchedHosts.isEmpty {
                        sectionLabel("Hosts")
                        ForEach(matchedHosts) { host in
                            paletteRow(host.label, icon: host.protocolKind.systemImage, detail: "\(host.protocolKind.rawValue) · \(host.address)") {
                                state.openHostTab(host)
                                dismiss()
                            }
                        }
                    }
                }
                .padding(10)
            }
            .frame(maxHeight: 340)
        }
        .frame(width: 540)
        .background(p.panel.swiftUIColor)
        .tint(p.brandEmerald.swiftUIColor)
    }

    private func sectionLabel(_ title: String) -> some View {
        Text(title.uppercased())
            .font(.system(size: 10, weight: .semibold))
            .foregroundStyle(state.palette.muted.swiftUIColor)
            .padding(.horizontal, 8)
            .padding(.top, 8)
            .padding(.bottom, 3)
    }

    private func paletteRow(_ title: String, icon: String, detail: String, action: @escaping () -> Void) -> some View {
        let p = state.palette
        return Button(action: action) {
            HStack(spacing: 9) {
                Image(systemName: icon)
                    .font(.system(size: 12))
                    .foregroundStyle(p.brandEmerald.swiftUIColor)
                    .frame(width: 16)
                Text(title).font(.system(size: 13)).foregroundStyle(p.text.swiftUIColor)
                Spacer()
                Text(detail).font(.system(size: 11, design: .monospaced)).foregroundStyle(p.muted.swiftUIColor)
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 7)
            .background(p.canvas.swiftUIColor)
            .overlay(RoundedRectangle(cornerRadius: 6).stroke(p.border.swiftUIColor.opacity(0.6), lineWidth: 1))
            .clipShape(RoundedRectangle(cornerRadius: 6))
        }
        .buttonStyle(.plain)
    }
}

// MARK: - Inline AI Shell Composer

struct AiComposerSheet: View {
    @Bindable var state: TermBaseAppState
    let activeHost: SavedHost?
    let onInsertCommand: (String) -> Void
    @Environment(\.dismiss) private var dismiss

    @State private var prompt = ""
    @State private var apiKey = ""

    var body: some View {
        let p = state.palette
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                Image(systemName: "sparkles")
                    .foregroundStyle(p.brandEmerald.swiftUIColor)
                Text("Inline AI Shell Composer")
                    .font(.system(size: 15, weight: .semibold))
                Spacer()
                Text(activeHost?.environment.badgeTitle ?? "LOCAL")
                    .font(.system(size: 10, weight: .bold))
                    .padding(.horizontal, 6)
                    .padding(.vertical, 2)
                    .background((activeHost?.environment ?? .local).bannerHex.swiftUIColor)
                    .foregroundStyle(.white)
                    .clipShape(RoundedRectangle(cornerRadius: 4))
            }

            HStack(spacing: 10) {
                Picker("Provider", selection: $state.aiProvider) {
                    Text("TermBase Cloud Free").tag("cloudflare")
                    Text("OpenAI").tag("openai")
                    Text("Google Gemini").tag("gemini")
                    Text("Anthropic Claude").tag("claude")
                    Text("Ollama (Local)").tag("ollama")
                }
                .frame(width: 220)
                if state.aiProvider != "cloudflare" && state.aiProvider != "ollama" {
                    SecureField("API Key (Keychain)", text: $apiKey)
                        .textFieldStyle(.roundedBorder)
                } else if state.aiProvider == "ollama" {
                    TextField("Base URL", text: $state.aiBaseUrl, prompt: Text("http://127.0.0.1:11434"))
                        .textFieldStyle(.roundedBorder)
                }
            }

            TextField("Describe the shell command (e.g. find logs larger than 500MB)…", text: $prompt, axis: .vertical)
                .lineLimit(2 ... 4)
                .textFieldStyle(.roundedBorder)

            HStack {
                Spacer()
                Button("Close") { dismiss() }
                    .buttonStyle(TBOutlineButtonStyle(palette: p))
                Button(state.aiLoading ? "Synthesizing…" : "Generate Command") {
                    if !apiKey.isEmpty {
                        KeychainHygiene.saveSecret(apiKey, account: "ai:\(state.aiProvider)", service: "app.termbase.ai")
                    }
                    state.composeAICommand(prompt: prompt, apiKey: apiKey.isEmpty ? nil : apiKey, host: activeHost)
                }
                .disabled(prompt.trimmingCharacters(in: .whitespaces).isEmpty || state.aiLoading)
                .buttonStyle(TBPrimaryEmeraldButtonStyle())
            }

            if let err = state.aiError {
                Text(err).font(.system(size: 12)).foregroundStyle(EnvironmentTier.production.accentHex.swiftUIColor)
            }
            if let res = state.aiResult {
                VStack(alignment: .leading, spacing: 8) {
                    HStack {
                        Text("RISK: \(res.risk.uppercased())")
                            .font(.system(size: 10, weight: .bold))
                            .foregroundStyle(res.blockedBySafeMode ? EnvironmentTier.production.accentHex.swiftUIColor : p.brandEmerald.swiftUIColor)
                        Spacer()
                        if res.blockedBySafeMode {
                            Text("Safe Mode will challenge before execution")
                                .font(.system(size: 10))
                                .foregroundStyle(EnvironmentTier.production.accentHex.swiftUIColor)
                        }
                    }
                    Text(res.command)
                        .font(.system(size: 13, design: .monospaced))
                        .padding(10)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(p.canvas.swiftUIColor)
                        .overlay(RoundedRectangle(cornerRadius: 6).stroke(p.border.swiftUIColor, lineWidth: 1))
                        .clipShape(RoundedRectangle(cornerRadius: 6))
                    if !res.explanation.isEmpty {
                        Text(res.explanation).font(.system(size: 12)).foregroundStyle(p.muted.swiftUIColor)
                    }
                    HStack {
                        Spacer()
                        Button("Run Through Safe Mode") {
                            onInsertCommand(res.command)
                            dismiss()
                        }
                        .buttonStyle(TBPrimaryEmeraldButtonStyle())
                    }
                }
                .padding(10)
                .background(p.toolbar.swiftUIColor)
                .overlay(RoundedRectangle(cornerRadius: 8).stroke(p.border.swiftUIColor, lineWidth: 1))
                .clipShape(RoundedRectangle(cornerRadius: 8))
            }
        }
        .padding(18)
        .frame(width: 560)
        .background(p.panel.swiftUIColor)
        .tint(p.brandEmerald.swiftUIColor)
    }
}

// MARK: - Account, Sign In, Sign Up & Server Origin Sheet

struct AccountModalSheet: View {
    @Bindable var state: TermBaseAppState
    @Environment(\.dismiss) private var dismiss
    @State private var originDraft = ""

    var body: some View {
        let p = state.palette
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                VStack(alignment: .leading, spacing: 2) {
                    Text("TermBase Account & Sync")
                        .font(.system(size: 16, weight: .bold))
                    Text("Zero-knowledge Suite tb1 E2EE vaults for Personal, Organizations & Teams")
                        .font(.system(size: 11.5))
                        .foregroundStyle(p.muted.swiftUIColor)
                }
                Spacer()
                Button("Done") { dismiss() }
                    .buttonStyle(TBOutlineButtonStyle(palette: p))
            }

            // Runtime Server Origin Switcher (Managed Cloud vs Self-Hosted air-gapped)
            VStack(alignment: .leading, spacing: 6) {
                Text("CLOUD / SELF-HOSTED SERVER ORIGIN")
                    .font(.system(size: 10, weight: .bold))
                    .foregroundStyle(p.muted.swiftUIColor)
                HStack(spacing: 8) {
                    TextField("https://api.termbase.app", text: $originDraft)
                        .textFieldStyle(.roundedBorder)
                        .font(.system(size: 12, design: .monospaced))
                    Button("Apply") {
                        if state.switchServerOrigin(originDraft) {
                            state.showToast("Switched origin to \(state.serverOrigin)")
                        } else {
                            state.cloudError = "Server origin must use https://"
                        }
                    }
                    .buttonStyle(TBOutlineButtonStyle(palette: p))
                }
            }
            .padding(12)
            .background(p.toolbar.swiftUIColor)
            .overlay(RoundedRectangle(cornerRadius: 8).stroke(p.border.swiftUIColor, lineWidth: 1))
            .clipShape(RoundedRectangle(cornerRadius: 8))

            if let err = state.cloudError {
                Text(err).font(.system(size: 12)).foregroundStyle(EnvironmentTier.production.accentHex.swiftUIColor)
            }

            if let acct = state.account {
                VStack(alignment: .leading, spacing: 10) {
                    HStack(spacing: 10) {
                        ZStack {
                            Circle().fill(p.brandEmerald.swiftUIColor.opacity(0.2)).frame(width: 34, height: 34)
                            Image(systemName: "person.fill").foregroundStyle(p.brandEmerald.swiftUIColor)
                        }
                        VStack(alignment: .leading, spacing: 2) {
                            Text(acct.displayName).font(.system(size: 14, weight: .semibold))
                            Text(acct.email).font(.system(size: 12, design: .monospaced)).foregroundStyle(p.muted.swiftUIColor)
                        }
                        Spacer()
                        Text("\(state.orgs.count) org(s)")
                            .font(.system(size: 11, design: .monospaced))
                            .foregroundStyle(p.brandEmerald.swiftUIColor)
                    }
                    HStack(spacing: 8) {
                        Button("Refresh Orgs & Teams") { state.refreshCloudAccount() }
                            .buttonStyle(TBOutlineButtonStyle(palette: p))
                        Button("Open Web Portal ↗") {
                            let portalURL = state.isSelfHosted ? state.serverOrigin : "https://account.termbase.app"
                            if let u = URL(string: portalURL) { NSWorkspace.shared.open(u) }
                        }
                        .buttonStyle(TBOutlineButtonStyle(palette: p))
                        Spacer()
                        Button("Sign Out", role: .destructive) { state.signOut() }
                            .buttonStyle(TBOutlineButtonStyle(palette: p))
                    }
                }
                .padding(12)
                .background(p.canvas.swiftUIColor)
                .overlay(RoundedRectangle(cornerRadius: 8).stroke(p.border.swiftUIColor, lineWidth: 1))
                .clipShape(RoundedRectangle(cornerRadius: 8))
            } else if state.isSignedIn {
                HStack(spacing: 10) {
                    ProgressView().controlSize(.small)
                    Text("Restoring encrypted TermBase session…")
                        .font(.system(size: 12.5))
                        .foregroundStyle(p.muted.swiftUIColor)
                    Spacer()
                    Button("Sign Out", role: .destructive) { state.signOut() }
                        .buttonStyle(TBOutlineButtonStyle(palette: p))
                }
                .padding(12)
                .background(p.canvas.swiftUIColor)
                .overlay(RoundedRectangle(cornerRadius: 8).stroke(p.border.swiftUIColor, lineWidth: 1))
                .clipShape(RoundedRectangle(cornerRadius: 8))
            } else {
                VStack(alignment: .leading, spacing: 10) {
                    Text("Sign in or create an account via OAuth2 PKCE S256 to sync zero-knowledge Suite tb1 vaults, organizations, and nested teams.")
                        .font(.system(size: 12))
                        .foregroundStyle(p.muted.swiftUIColor)
                    HStack(spacing: 8) {
                        if state.authProviders.google {
                            Button("Continue with Google") {
                                if let url = state.beginOAuthSignIn(provider: "google") {
                                    NSWorkspace.shared.open(url)
                                }
                            }
                            .buttonStyle(TBPrimaryEmeraldButtonStyle())
                        }
                        Button("Sign In with Email") {
                            if let url = state.beginOAuthSignIn(provider: nil) {
                                NSWorkspace.shared.open(url)
                            }
                        }
                        .buttonStyle(TBOutlineButtonStyle(palette: p))
                        Button("Sign Up / Create Account ↗") {
                            let portalURL = state.isSelfHosted ? "\(state.serverOrigin)/portal" : "https://account.termbase.app/?mode=register"
                            if let u = URL(string: portalURL) { NSWorkspace.shared.open(u) }
                        }
                        .buttonStyle(TBOutlineButtonStyle(palette: p))
                    }
                }
                .padding(12)
                .background(p.canvas.swiftUIColor)
                .overlay(RoundedRectangle(cornerRadius: 8).stroke(p.border.swiftUIColor, lineWidth: 1))
                .clipShape(RoundedRectangle(cornerRadius: 8))
            }

            HStack {
                Spacer()
                Button {
                    if let url = URL(string: "https://pixelhaven.mv/") {
                        NSWorkspace.shared.open(url)
                    }
                } label: {
                    HStack(spacing: 5) {
                        PixelHavenLogoMark().frame(width: 14, height: 14)
                        Text("Built by").foregroundStyle(p.muted.swiftUIColor)
                        Text("Pixel Haven").fontWeight(.semibold).foregroundStyle(p.text.swiftUIColor)
                    }
                    .font(.system(size: 11))
                }
                .buttonStyle(.plain)
                Spacer()
            }
            .padding(.top, 2)
        }
        .padding(18)
        .frame(width: 560)
        .background(p.panel.swiftUIColor)
        .tint(p.brandEmerald.swiftUIColor)
        .onAppear {
            originDraft = state.serverOrigin
            state.refreshAuthProviders()
        }
    }
}

// MARK: - Multi-Competitor Connection Importer Sheet

struct ImportConnectionsSheet: View {
    @Bindable var state: TermBaseAppState
    @Environment(\.dismiss) private var dismiss

    @State private var formats: [ImportFormatOption] = []
    @State private var localSources: [LocalImportSource] = []
    @State private var selectedFormatId: String = "auto"
    @State private var rawContent: String = ""
    @State private var filenameHint: String?
    @State private var preview: ImportPreviewResult?
    @State private var errorMessage: String?

    private var selectedFormat: ImportFormatOption? {
        formats.first(where: { $0.id == selectedFormatId })
    }

    var body: some View {
        let p = state.palette
        VStack(alignment: .leading, spacing: 14) {
            HStack(alignment: .top) {
                VStack(alignment: .leading, spacing: 3) {
                    Text("Import Connections")
                        .font(.system(size: 16, weight: .semibold))
                        .foregroundStyle(p.text.swiftUIColor)
                    Text("Import from clients with verified native exports: OpenSSH, PuTTY, MobaXterm, Tabby, SecureCRT, Royal TSX/TS, mRemoteNG, Electerm, iTerm2, Microsoft .rdp, or CSV/JSON.")
                        .font(.system(size: 11.5))
                        .foregroundStyle(p.muted.swiftUIColor)
                }
                Spacer()
                Button("Close") { dismiss() }
                    .buttonStyle(TBOutlineButtonStyle(palette: p))
            }

            VStack(alignment: .leading, spacing: 8) {
                HStack(spacing: 10) {
                    Text("Source Client")
                        .font(.system(size: 12, weight: .medium))
                        .foregroundStyle(p.muted.swiftUIColor)
                    Picker("Source Client", selection: $selectedFormatId) {
                        ForEach(formats) { fmt in
                            Text(fmt.name).tag(fmt.id)
                        }
                    }
                    .labelsHidden()
                    .frame(maxWidth: 280)
                    .onChange(of: selectedFormatId) { _, _ in runPreview() }

                    Spacer()

                    Button("Choose File…") { pickImportFile() }
                        .buttonStyle(TBOutlineButtonStyle(palette: p))

                    Button("Paste Clipboard") {
                        if let clip = NSPasteboard.general.string(forType: .string), !clip.isEmpty {
                            filenameHint = nil
                            rawContent = clip
                            runPreview()
                        }
                    }
                    .buttonStyle(TBOutlineButtonStyle(palette: p))
                }

                if let hint = selectedFormat?.exportHint, !hint.isEmpty {
                    Text(hint)
                        .font(.system(size: 11))
                        .foregroundStyle(p.muted.swiftUIColor)
                }
            }
            .padding(10)
            .background(p.toolbar.swiftUIColor)
            .overlay(RoundedRectangle(cornerRadius: 8).stroke(p.border.swiftUIColor, lineWidth: 1))
            .clipShape(RoundedRectangle(cornerRadius: 8))

            if !localSources.isEmpty {
                VStack(alignment: .leading, spacing: 6) {
                    Text("DETECTED ON THIS MAC")
                        .font(.system(size: 10, weight: .semibold))
                        .foregroundStyle(p.muted.swiftUIColor)
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 6) {
                            ForEach(localSources) { src in
                                Button {
                                    loadFromPath(URL(fileURLWithPath: src.path), formatOverride: src.formatId)
                                } label: {
                                    HStack(spacing: 5) {
                                        Image(systemName: "doc.text")
                                            .font(.system(size: 10))
                                            .foregroundStyle(p.brandEmerald.swiftUIColor)
                                        Text(src.label)
                                            .font(.system(size: 11, weight: .medium))
                                            .foregroundStyle(p.text.swiftUIColor)
                                    }
                                    .padding(.horizontal, 9)
                                    .padding(.vertical, 5)
                                    .background(p.canvas.swiftUIColor)
                                    .overlay(RoundedRectangle(cornerRadius: 6).stroke(p.border.swiftUIColor, lineWidth: 1))
                                    .clipShape(RoundedRectangle(cornerRadius: 6))
                                }
                                .buttonStyle(.plain)
                                .help(src.path)
                            }
                        }
                    }
                }
            }

            VStack(alignment: .leading, spacing: 4) {
                HStack {
                    Text(filenameHint.map { "Loaded: \($0)" } ?? "Paste Export Text (JSON, CSV, ~/.ssh/config, .reg, .mxtsessions, YAML, XML, .rdp)")
                        .font(.system(size: 11, weight: .medium))
                        .foregroundStyle(p.muted.swiftUIColor)
                    Spacer()
                    if !rawContent.isEmpty {
                        Button("Clear") {
                            rawContent = ""; filenameHint = nil; preview = nil; errorMessage = nil
                        }
                        .buttonStyle(.plain)
                        .font(.system(size: 11))
                        .foregroundStyle(p.muted.swiftUIColor)
                    }
                }
                TextEditor(text: $rawContent)
                    .font(.system(size: 11.5, design: .monospaced))
                    .scrollContentBackground(.hidden)
                    .padding(6)
                    .frame(height: 112)
                    .background(p.canvas.swiftUIColor)
                    .overlay(RoundedRectangle(cornerRadius: 6).stroke(p.border.swiftUIColor, lineWidth: 1))
                    .clipShape(RoundedRectangle(cornerRadius: 6))
                    .onChange(of: rawContent) { _, _ in runPreview() }
            }

            if let errorMessage {
                Text(errorMessage)
                    .font(.system(size: 12))
                    .foregroundStyle(EnvironmentTier.production.accentHex.swiftUIColor)
                    .padding(10)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(p.canvas.swiftUIColor)
                    .clipShape(RoundedRectangle(cornerRadius: 6))
            } else if let preview {
                VStack(alignment: .leading, spacing: 6) {
                    HStack(spacing: 8) {
                        Text(preview.detectedFormatName)
                            .font(.system(size: 10.5, weight: .bold))
                            .padding(.horizontal, 7)
                            .padding(.vertical, 2)
                            .background(p.brandEmerald.swiftUIColor.opacity(0.18))
                            .foregroundStyle(p.brandEmerald.swiftUIColor)
                            .clipShape(Capsule())
                        Text("\(preview.hosts.count) host(s) · \(preview.tunnels.count) tunnel(s)")
                            .font(.system(size: 11.5, weight: .semibold, design: .monospaced))
                            .foregroundStyle(p.text.swiftUIColor)
                        Spacer()
                        if !preview.warnings.isEmpty {
                            Text("\(preview.warnings.count) warning(s)")
                                .font(.system(size: 10.5))
                                .foregroundStyle(EnvironmentTier.staging.accentHex.swiftUIColor)
                        }
                    }

                    if preview.hosts.isEmpty {
                        Text("No importable hosts found in this payload. Try selecting a specific source format above.")
                            .font(.system(size: 11.5))
                            .foregroundStyle(p.muted.swiftUIColor)
                            .padding(10)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .background(p.canvas.swiftUIColor)
                            .clipShape(RoundedRectangle(cornerRadius: 6))
                    } else {
                        ScrollView {
                            VStack(spacing: 4) {
                                ForEach(preview.hosts.prefix(100)) { host in
                                    HStack(spacing: 8) {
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
                                        Text(host.environment.badgeTitle)
                                            .font(.system(size: 9, weight: .bold))
                                            .padding(.horizontal, 6)
                                            .padding(.vertical, 2)
                                            .background(host.environment.bannerHex.swiftUIColor)
                                            .foregroundStyle(.white)
                                            .clipShape(RoundedRectangle(cornerRadius: 4))
                                    }
                                    .padding(.horizontal, 8)
                                    .padding(.vertical, 5)
                                    .background(p.canvas.swiftUIColor)
                                    .clipShape(RoundedRectangle(cornerRadius: 5))
                                }
                            }
                        }
                        .frame(maxHeight: 170)
                    }
                }
            }

            HStack {
                Text("Credentials & private keys stay local (`0600`) and are never sent unencrypted.")
                    .font(.system(size: 10.5))
                    .foregroundStyle(p.muted.swiftUIColor)
                Spacer()
                Button("Cancel") { dismiss() }
                    .buttonStyle(TBOutlineButtonStyle(palette: p))
                Button(importButtonTitle) {
                    if let preview, !preview.hosts.isEmpty {
                        state.commitImport(preview)
                        dismiss()
                    }
                }
                .disabled(preview?.hosts.isEmpty ?? true)
                .buttonStyle(TBPrimaryEmeraldButtonStyle())
            }
        }
        .padding(18)
        .frame(width: 680)
        .background(p.panel.swiftUIColor)
        .tint(p.brandEmerald.swiftUIColor)
        .onAppear {
            formats = NativeImport.supportedFormats()
            localSources = NativeImport.discoverLocalSources()
        }
    }

    private var importButtonTitle: String {
        guard let count = preview?.hosts.count, count > 0 else { return "Import Hosts" }
        return count == 1 ? "Import 1 Host" : "Import \(count) Hosts"
    }

    private func pickImportFile() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.canChooseDirectories = true
        panel.allowsMultipleSelection = false
        panel.prompt = "Select Export"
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
            errorMessage = nil
            return
        }
        switch NativeImport.parse(
            format: selectedFormatId,
            content: rawContent,
            filename: filenameHint,
            vaultId: state.activeVaultScope
        ) {
        case let .success(res):
            preview = res
            errorMessage = nil
        case let .failure(err):
            preview = nil
            errorMessage = err.localizedDescription
        }
    }
}
#endif
