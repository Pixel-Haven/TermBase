#if os(macOS)
import AppKit
import SwiftUI
import TermBaseKit

struct HostEditorSheet: View {
    @Bindable var state: TermBaseAppState
    let existing: SavedHost?
    @Environment(\.dismiss) private var dismiss

    @State private var label = ""
    @State private var protocolKind: ConnectionProtocol = .ssh
    @State private var address = ""
    @State private var portText = "22"
    @State private var username = ""
    @State private var groupName = "General"
    @State private var environment: EnvironmentTier = .default
    @State private var safeMode: SafeModeLevel = .guarded
    @State private var tagsText = ""
    @State private var notes = ""
    @State private var password = ""
    @State private var keyPem = ""
    @State private var rdpDomain = ""
    @State private var rdpWidth = "1280"
    @State private var rdpHeight = "800"
    @State private var rdpEnableTls = true
    @State private var rdpEnableNla = true

    var body: some View {
        let p = state.palette
        VStack(alignment: .leading, spacing: 14) {
            Text(existing == nil ? "New Host Connection" : "Edit Host Connection")
                .font(.system(size: 16, weight: .semibold))
                .foregroundStyle(p.text.swiftUIColor)

            Form {
                TextField("Label", text: $label)
                Picker("Protocol", selection: $protocolKind) {
                    ForEach(ConnectionProtocol.allCases, id: \.self) { kind in
                        Text(kind.rawValue).tag(kind)
                    }
                }
                .onChange(of: protocolKind) { _, next in
                    if existing == nil || portText.isEmpty || portText == "22" || portText == "3389" || portText == "23" {
                        portText = next.defaultPort > 0 ? String(next.defaultPort) : ""
                    }
                }
                if protocolKind != .localPty {
                    TextField("Host / IP / Device", text: $address)
                    TextField("Port", text: $portText)
                    if protocolKind == .rdp {
                        TextField("Domain (optional)", text: $rdpDomain)
                    }
                    TextField("Username", text: $username)
                    SecureField("Password (saved to OS Keychain)", text: $password)
                    if protocolKind == .rdp {
                        HStack {
                            TextField("Width", text: $rdpWidth)
                            Text("×")
                            TextField("Height", text: $rdpHeight)
                        }
                        Toggle("Enable TLS Security", isOn: $rdpEnableTls)
                        Toggle("Enable CredSSP / NLA", isOn: $rdpEnableNla)
                    } else {
                        TextField("Private Key PEM (optional, Keychain)", text: $keyPem, axis: .vertical)
                            .lineLimit(2 ... 4)
                    }
                }
                TextField("Group", text: $groupName)
                Picker("Environment", selection: $environment) {
                    ForEach(EnvironmentTier.allCases, id: \.self) { tier in
                        Text(tier.badgeTitle).tag(tier)
                    }
                }
                Picker("Safe Mode", selection: $safeMode) {
                    ForEach(SafeModeLevel.allCases, id: \.self) { lvl in
                        Text(lvl.label).tag(lvl)
                    }
                }
                TextField("Tags (comma separated)", text: $tagsText)
                TextField("Notes", text: $notes)
            }
            .formStyle(.grouped)
            .scrollContentBackground(.hidden)

            HStack {
                if let existing {
                    Button("Delete", role: .destructive) {
                        state.deleteHost(id: existing.id)
                        dismiss()
                    }
                }
                Spacer()
                Button("Cancel") { dismiss() }
                Button("Save Host") {
                    let trimmedLabel = label.trimmingCharacters(in: .whitespacesAndNewlines)
                    let trimmedAddr = protocolKind == .localPty ? "localhost" : address.trimmingCharacters(in: .whitespacesAndNewlines)
                    guard !trimmedLabel.isEmpty, !trimmedAddr.isEmpty else { return }
                    let host = SavedHost(
                        id: existing?.id ?? UUID().uuidString.lowercased(),
                        vaultId: existing?.vaultId ?? "personal",
                        groupId: groupName.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? nil : groupName,
                        label: trimmedLabel,
                        username: username.trimmingCharacters(in: .whitespacesAndNewlines),
                        address: trimmedAddr,
                        port: UInt16(portText) ?? protocolKind.defaultPort,
                        protocolKind: protocolKind,
                        environment: environment,
                        safeMode: safeMode,
                        groupName: groupName.isEmpty ? "General" : groupName,
                        jumpSummary: protocolKind == .localPty ? "Unix openpty" : "Direct",
                        tags: tagsText.split(separator: ",").map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty },
                        favorite: existing?.favorite ?? false,
                        notes: notes,
                        rdpConfig: protocolKind == .rdp
                            ? RdpHostConfig(
                                domain: rdpDomain.trimmingCharacters(in: .whitespacesAndNewlines),
                                width: UInt16(rdpWidth) ?? 1280,
                                height: UInt16(rdpHeight) ?? 800,
                                enableTls: rdpEnableTls,
                                enableNla: rdpEnableNla
                            )
                            : nil
                    )
                    state.upsertHost(host, password: password.isEmpty ? nil : password, keyPem: keyPem.isEmpty ? nil : keyPem)
                    dismiss()
                }
                .buttonStyle(.borderedProminent)
                .tint(p.brandEmerald.swiftUIColor)
            }
        }
        .padding(18)
        .frame(width: 500, height: 540)
        .background(p.panel.swiftUIColor)
        .onAppear {
            if let h = existing {
                label = h.label
                protocolKind = h.protocolKind
                address = h.address
                portText = h.port == 0 ? "" : String(h.port)
                username = h.username
                groupName = h.groupName
                environment = h.environment
                safeMode = h.safeMode
                tagsText = h.tags.joined(separator: ", ")
                notes = h.notes
                if let r = h.rdpConfig {
                    rdpDomain = r.domain
                    rdpWidth = String(r.width)
                    rdpHeight = String(r.height)
                    rdpEnableTls = r.enableTls
                    rdpEnableNla = r.enableNla
                }
            }
        }
    }
}

struct CommandPaletteSheet: View {
    @Bindable var state: TermBaseAppState
    @Environment(\.dismiss) private var dismiss
    @State private var query = ""

    var body: some View {
        let p = state.palette
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        let matchedHosts = state.hosts.filter { q.isEmpty || $0.label.lowercased().contains(q) || $0.address.lowercased().contains(q) }
        VStack(spacing: 0) {
            TextField("Type a host, action, or section…", text: $query)
                .textFieldStyle(.plain)
                .font(.system(size: 14))
                .padding(14)
                .background(p.toolbar.swiftUIColor)
                .overlay(Rectangle().frame(height: 1).foregroundStyle(p.border.swiftUIColor), alignment: .bottom)

            ScrollView {
                VStack(alignment: .leading, spacing: 2) {
                    sectionLabel("Actions")
                    paletteRow("New Host Connection", detail: "SSH / Mosh / Serial / PTY") {
                        state.editingHost = nil
                        state.newHostSheetVisible = true
                        dismiss()
                    }
                    paletteRow("Open Inline AI Composer", detail: "⌘⇧K") {
                        state.aiComposerVisible = true
                        dismiss()
                    }
                    paletteRow("Account, Orgs & Nested Teams", detail: state.account?.email ?? "Sign In") {
                        state.accountModalVisible = true
                        dismiss()
                    }
                    paletteRow("Toggle Dark / Light Theme", detail: state.themeMode.rawValue) {
                        state.themeMode = state.themeMode == .dark ? .light : .dark
                        dismiss()
                    }
                    paletteRow("Check Signed OTA Updates", detail: "Ed25519") {
                        state.performOtaCheck()
                        dismiss()
                    }
                    if !matchedHosts.isEmpty {
                        sectionLabel("Hosts")
                        ForEach(matchedHosts) { host in
                            paletteRow(host.label, detail: "\(host.protocolKind.rawValue) · \(host.address)") {
                                state.openHostTab(host)
                                dismiss()
                            }
                        }
                    }
                }
                .padding(10)
            }
            .frame(maxHeight: 320)
        }
        .frame(width: 520)
        .background(p.panel.swiftUIColor)
    }

    private func sectionLabel(_ title: String) -> some View {
        Text(title.uppercased())
            .font(.system(size: 10, weight: .semibold))
            .foregroundStyle(state.palette.muted.swiftUIColor)
            .padding(.horizontal, 8)
            .padding(.top, 8)
            .padding(.bottom, 4)
    }

    private func paletteRow(_ title: String, detail: String, action: @escaping () -> Void) -> some View {
        let p = state.palette
        return Button(action: action) {
            HStack {
                Text(title).font(.system(size: 13)).foregroundStyle(p.text.swiftUIColor)
                Spacer()
                Text(detail).font(.system(size: 11, design: .monospaced)).foregroundStyle(p.muted.swiftUIColor)
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 7)
            .background(p.canvas.swiftUIColor)
            .clipShape(RoundedRectangle(cornerRadius: 6))
        }
        .buttonStyle(.plain)
    }
}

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
                } else if state.aiProvider == "ollama" {
                    TextField("Base URL", text: $state.aiBaseUrl, prompt: Text("http://127.0.0.1:11434"))
                }
            }

            TextField("Describe the shell command (e.g. find logs larger than 500MB)…", text: $prompt, axis: .vertical)
                .lineLimit(2 ... 4)
                .textFieldStyle(.roundedBorder)

            HStack {
                Spacer()
                Button("Close") { dismiss() }
                Button(state.aiLoading ? "Synthesizing…" : "Generate Command") {
                    if !apiKey.isEmpty {
                        KeychainHygiene.saveSecret(apiKey, account: "ai:\(state.aiProvider)", service: "app.termbase.ai")
                    }
                    state.composeAICommand(prompt: prompt, apiKey: apiKey.isEmpty ? nil : apiKey, host: activeHost)
                }
                .disabled(prompt.trimmingCharacters(in: .whitespaces).isEmpty || state.aiLoading)
                .buttonStyle(.borderedProminent)
                .tint(p.brandEmerald.swiftUIColor)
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
                        .buttonStyle(.borderedProminent)
                    }
                }
                .padding(10)
                .background(p.toolbar.swiftUIColor)
                .clipShape(RoundedRectangle(cornerRadius: 8))
            }
        }
        .padding(18)
        .frame(width: 560)
        .background(p.panel.swiftUIColor)
    }
}

struct AccountModalSheet: View {
    @Bindable var state: TermBaseAppState
    @Environment(\.dismiss) private var dismiss
    @State private var originDraft = ""

    var body: some View {
        let p = state.palette
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                Text("TermBase Account & Server")
                    .font(.system(size: 16, weight: .semibold))
                Spacer()
                Button("Done") { dismiss() }
            }

            // Runtime Server Origin Switcher (Managed Cloud vs Self-Hosted air-gapped)
            VStack(alignment: .leading, spacing: 6) {
                Text("CLOUD / SELF-HOSTED SERVER ORIGIN")
                    .font(.system(size: 10, weight: .semibold))
                    .foregroundStyle(p.muted.swiftUIColor)
                HStack {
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
                }
            }
            .padding(10)
            .background(p.toolbar.swiftUIColor)
            .clipShape(RoundedRectangle(cornerRadius: 8))

            if let err = state.cloudError {
                Text(err).font(.system(size: 12)).foregroundStyle(EnvironmentTier.production.accentHex.swiftUIColor)
            }

            if let acct = state.account {
                VStack(alignment: .leading, spacing: 8) {
                    Text(acct.displayName).font(.system(size: 14, weight: .semibold))
                    Text(acct.email).font(.system(size: 12, design: .monospaced)).foregroundStyle(p.muted.swiftUIColor)
                    HStack {
                        Button("Refresh Orgs & Invitations") { state.refreshCloudAccount() }
                        Spacer()
                        Button("Sign Out", role: .destructive) { state.signOut() }
                    }
                }
                .padding(12)
                .background(p.canvas.swiftUIColor)
                .clipShape(RoundedRectangle(cornerRadius: 8))
            } else if state.isSignedIn {
                HStack(spacing: 10) {
                    ProgressView().controlSize(.small)
                    Text("Restoring encrypted TermBase session…")
                        .font(.system(size: 12.5))
                        .foregroundStyle(p.muted.swiftUIColor)
                    Spacer()
                    Button("Sign Out", role: .destructive) { state.signOut() }
                }
                .padding(12)
                .background(p.canvas.swiftUIColor)
                .clipShape(RoundedRectangle(cornerRadius: 8))
            } else {
                VStack(alignment: .leading, spacing: 10) {
                    Text("Sign in via OAuth2 PKCE S256 to sync zero-knowledge Suite tb1 vaults, organizations, and nested teams.")
                        .font(.system(size: 12))
                        .foregroundStyle(p.muted.swiftUIColor)
                    HStack(spacing: 10) {
                        if state.authProviders.google {
                            Button("Continue with Google") {
                                if let url = state.beginOAuthSignIn(provider: "google") {
                                    NSWorkspace.shared.open(url)
                                }
                            }
                            .buttonStyle(.borderedProminent)
                        }
                        Button("Sign In with Email / Password") {
                            if let url = state.beginOAuthSignIn(provider: nil) {
                                NSWorkspace.shared.open(url)
                            }
                        }
                        .buttonStyle(.bordered)
                    }
                    Button("Open Web Account Portal") {
                        let portalURL = state.isSelfHosted ? state.serverOrigin : "https://account.termbase.app"
                        if let u = URL(string: portalURL) { NSWorkspace.shared.open(u) }
                    }
                    .buttonStyle(.plain)
                    .font(.system(size: 11))
                    .foregroundStyle(p.brandEmerald.swiftUIColor)
                }
                .padding(12)
                .background(p.canvas.swiftUIColor)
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
                        Text("Built by")
                            .foregroundStyle(p.muted.swiftUIColor)
                        Text("Pixel Haven")
                            .fontWeight(.semibold)
                            .foregroundStyle(p.text.swiftUIColor)
                    }
                    .font(.system(size: 11))
                }
                .buttonStyle(.plain)
                Spacer()
            }
            .padding(.top, 2)
        }
        .padding(18)
        .frame(width: 520)
        .background(p.panel.swiftUIColor)
        .onAppear {
            originDraft = state.serverOrigin
            state.refreshAuthProviders()
        }
    }
}
#endif
