#if os(macOS)
import AppKit
import SwiftUI
import TermBaseKit

// MARK: - Shared 2026 Modal & Detail Inspector Chrome

private struct TBDetailRow: View {
    let label: String
    let value: String
    var mono: Bool = false
    var valueColor: Color? = nil
    var copyable: Bool = false
    let palette: TermBasePalette
    @State private var copied = false

    var body: some View {
        HStack(spacing: 12) {
            Text(label)
                .font(.system(size: 12.5))
                .foregroundStyle(palette.muted.swiftUIColor)
                .fixedSize(horizontal: true, vertical: false)
            Spacer(minLength: 12)
            Text(value.isEmpty ? "—" : value)
                .font(mono ? .system(size: 12, design: .monospaced) : .system(size: 12.5, weight: .medium))
                .foregroundStyle(valueColor ?? palette.text.swiftUIColor)
                .textSelection(.enabled)
                .lineLimit(2)
                .multilineTextAlignment(.trailing)
            if copyable && !value.isEmpty {
                Button {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(value, forType: .string)
                    copied = true
                    DispatchQueue.main.asyncAfter(deadline: .now() + 1.5) { copied = false }
                } label: {
                    Image(systemName: copied ? "checkmark" : "doc.on.doc")
                        .font(.system(size: 10.5))
                        .foregroundStyle(copied ? palette.brandEmerald.swiftUIColor : palette.muted.swiftUIColor)
                }
                .buttonStyle(.plain)
                .focusEffectDisabled()
                .help(copied ? "Copied" : "Copy \(label)")
            }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 9)
    }
}

private func tbSheetCard<Content: View>(palette p: TermBasePalette, @ViewBuilder content: () -> Content) -> some View {
    VStack(spacing: 0) { content() }
        .background(p.canvas.swiftUIColor)
        .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).stroke(p.border.swiftUIColor, lineWidth: 1))
        .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
}

private func tbSheetDivider(_ p: TermBasePalette) -> some View {
    Rectangle().fill(p.border.swiftUIColor.opacity(0.7)).frame(height: 1).padding(.leading, 14)
}

// MARK: - 1. Host Details Sheet (Read-Only Inspector + Connect / Edit / Duplicate / Delete)

struct HostDetailsSheet: View {
    @Bindable var state: TermBaseAppState
    let host: SavedHost
    @Environment(\.dismiss) private var dismiss

    private var p: TermBasePalette { state.palette }

    private var liveHost: SavedHost {
        state.hosts.first(where: { $0.id == host.id }) ?? host
    }

    private var linkedIdentity: KeychainEntry? {
        guard let kcId = liveHost.keychainItemId, !kcId.isEmpty else { return nil }
        return state.keychainItems.first(where: { $0.id == kcId })
    }

    private var vaultTitle: String {
        let scope = liveHost.vaultId.isEmpty ? "personal" : liveHost.vaultId
        if scope == "personal" { return "Personal Vault" }
        if scope.hasPrefix("org:"), let org = state.orgs.first(where: { "org:\($0.id)" == scope }) {
            return "Org · \(org.name)"
        }
        if scope.hasPrefix("team:"), let team = state.allTeams.first(where: { "team:\($0.id)" == scope }) {
            return "Team · \(team.name)"
        }
        return scope
    }

    var body: some View {
        let h = liveHost
        let portText = h.port > 0 ? String(h.port) : "Default"
        let hasPassword = state.hostPassword(for: h.id)?.isEmpty == false
        let hasKey = state.hostKeyPem(for: h.id)?.isEmpty == false
        let authSummary: String = {
            if let kc = linkedIdentity {
                return "TermBase Keychain · \(kc.label) (\(kc.kind.uppercased()))"
            }
            if hasKey { return "Private Key (AES-256-GCM Vault)" }
            if hasPassword { return "Password (AES-256-GCM Vault)" }
            return h.protocolKind == .localPty ? "Local Login Shell" : "None / SSH Agent"
        }()

        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 12) {
                TBProtocolBadge(proto: h.protocolKind, size: 38)
                VStack(alignment: .leading, spacing: 2) {
                    HStack(spacing: 7) {
                        Text(h.label)
                            .font(.system(size: 16, weight: .bold))
                            .foregroundStyle(p.text.swiftUIColor)
                        Text(h.environment.badgeTitle)
                            .font(.system(size: 9.5, weight: .bold, design: .monospaced))
                            .foregroundStyle(h.environment == .default ? p.muted.swiftUIColor : h.environment.accentHex.swiftUIColor)
                            .padding(.horizontal, 7)
                            .padding(.vertical, 2)
                            .background(h.environment.accentHex.swiftUIColor.opacity(0.14))
                            .clipShape(Capsule())
                    }
                    Text("\(h.protocolKind.displayName) · \(h.username.isEmpty ? NSUserName() : h.username)@\(h.address)\(h.port > 0 ? ":\(h.port)" : "")")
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

            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    tbSheetCard(palette: p) {
                        TBDetailRow(label: "Protocol", value: h.protocolKind.displayName, palette: p)
                        tbSheetDivider(p)
                        TBDetailRow(label: "Host / Address", value: h.address, mono: true, copyable: true, palette: p)
                        tbSheetDivider(p)
                        TBDetailRow(label: "Port", value: portText, mono: true, palette: p)
                        tbSheetDivider(p)
                        TBDetailRow(label: "Username", value: h.username.isEmpty ? NSUserName() : h.username, mono: true, copyable: true, palette: p)
                        tbSheetDivider(p)
                        TBDetailRow(label: "Credentials", value: authSummary, valueColor: (hasPassword || hasKey) ? p.brandEmerald.swiftUIColor : nil, palette: p)
                    }

                    tbSheetCard(palette: p) {
                        TBDetailRow(label: "Vault Scope", value: vaultTitle, palette: p)
                        tbSheetDivider(p)
                        TBDetailRow(label: "Folder / Group", value: state.groupDisplayName(for: h), palette: p)
                        tbSheetDivider(p)
                        TBDetailRow(label: "Route / Jump", value: h.jumpSummary, mono: true, palette: p)
                        tbSheetDivider(p)
                        TBDetailRow(label: "Safe Mode", value: h.safeMode.label, valueColor: h.safeMode == .guarded ? EnvironmentTier.production.accentHex.swiftUIColor : nil, palette: p)
                        if let rdp = h.rdpConfig {
                            tbSheetDivider(p)
                            TBDetailRow(label: "RDP Display", value: "\(rdp.width) × \(rdp.height) · \(rdp.enableTls ? "TLS" : "RAW") · \(rdp.enableNla ? "NLA" : "No-NLA")", mono: true, palette: p)
                            if !rdp.domain.isEmpty {
                                tbSheetDivider(p)
                                TBDetailRow(label: "Windows Domain", value: rdp.domain, mono: true, palette: p)
                            }
                        }
                        if !h.tags.isEmpty {
                            tbSheetDivider(p)
                            TBDetailRow(label: "Tags", value: h.tags.joined(separator: ", "), palette: p)
                        }
                        if !h.notes.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                            tbSheetDivider(p)
                            TBDetailRow(label: "Notes", value: h.notes, palette: p)
                        }
                    }

                    if !h.preConnectHook.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                        || !h.postDisconnectHook.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                    {
                        tbSheetCard(palette: p) {
                            if !h.preConnectHook.isEmpty {
                                TBDetailRow(label: "Pre-Connect Hook", value: h.preConnectHook, mono: true, palette: p)
                            }
                            if !h.preConnectHook.isEmpty && !h.postDisconnectHook.isEmpty {
                                tbSheetDivider(p)
                            }
                            if !h.postDisconnectHook.isEmpty {
                                TBDetailRow(label: "Post-Disconnect Hook", value: h.postDisconnectHook, mono: true, palette: p)
                            }
                        }
                    }
                }
                .padding(20)
            }

            Rectangle().fill(p.border.swiftUIColor).frame(height: 1)

            HStack(spacing: 8) {
                Button("Delete") {
                    state.deleteHost(id: h.id)
                    dismiss()
                }
                .buttonStyle(TBOutlineButtonStyle(palette: p))
                .foregroundStyle(EnvironmentTier.production.accentHex.swiftUIColor)

                Button("Duplicate") {
                    state.duplicateHost(h.id)
                    dismiss()
                }
                .buttonStyle(TBOutlineButtonStyle(palette: p))

                Spacer()

                Button("Edit…") {
                    dismiss()
                    state.editingHost = h
                    state.newHostSheetVisible = true
                }
                .buttonStyle(TBOutlineButtonStyle(palette: p))

                if h.protocolKind == .ssh {
                    Button("SFTP") {
                        dismiss()
                        state.openSftpTab(host: h)
                    }
                    .buttonStyle(TBOutlineButtonStyle(palette: p))
                }

                Button("Connect") {
                    dismiss()
                    state.openHostTab(h)
                }
                .buttonStyle(
                    TBPrimaryEmeraldButtonStyle(
                        accent: h.environment == .production ? h.environment.accentHex.swiftUIColor : p.brandEmerald.swiftUIColor,
                        foreground: h.environment == .production ? .white : Color(red: 0x0D / 255.0, green: 0x0D / 255.0, blue: 0x0D / 255.0)
                    )
                )
            }
            .padding(.horizontal, 20)
            .padding(.vertical, 12)
            .background(p.rail.swiftUIColor)
        }
        .frame(width: 540, height: 480)
        .background(p.panel.swiftUIColor)
        .preferredColorScheme(state.themeMode == .dark ? .dark : .light)
    }
}

// MARK: - 2. Keychain Identity Editor Sheet (Create & Edit, Pure-Rust Ed25519 Keygen, Zero Apple Keychain)

struct KeychainEditorSheet: View {
    @Bindable var state: TermBaseAppState
    let existing: KeychainEntry?
    let initialKind: String
    @Environment(\.dismiss) private var dismiss

    @State private var label = ""
    @State private var kind = "password"
    @State private var defaultUsername = ""
    @State private var vaultScope = "personal"
    @State private var secret = ""
    @State private var showSecret = false
    @State private var publicKeyOpenSSH = ""
    @State private var fingerprint = ""
    @State private var validationError = ""
    @State private var didLoad = false

    private var p: TermBasePalette { state.palette }

    private let supportedKinds: [(id: String, title: String)] = [
        ("password", "Password"),
        ("ed25519", "Ed25519 SSH Key"),
        ("rsa", "RSA SSH Key"),
        ("ecdsa", "ECDSA SSH Key"),
        ("open_ssh_certificate", "OpenSSH Certificate"),
    ]

    private var kindLabel: String {
        supportedKinds.first(where: { $0.id == kind })?.title ?? kind.uppercased()
    }

    private var isPasswordKind: Bool { kind == "password" }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 12) {
                ZStack {
                    RoundedRectangle(cornerRadius: 10, style: .continuous)
                        .fill(p.brandEmerald.swiftUIColor.opacity(0.16))
                        .frame(width: 36, height: 36)
                    Image(systemName: isPasswordKind ? "lock.fill" : "key.fill")
                        .font(.system(size: 16))
                        .foregroundStyle(p.brandEmerald.swiftUIColor)
                }
                VStack(alignment: .leading, spacing: 2) {
                    Text(existing == nil ? "New Keychain Identity" : "Edit Keychain Identity")
                        .font(.system(size: 15.5, weight: .bold))
                        .foregroundStyle(p.text.swiftUIColor)
                    Text("Encrypted locally inside TermBase's own AES-256-GCM vault (zero Apple Keychain dependency).")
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

            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    if !validationError.isEmpty {
                        HStack(spacing: 7) {
                            Image(systemName: "exclamationmark.triangle.fill")
                                .font(.system(size: 11.5))
                            Text(validationError)
                                .font(.system(size: 12))
                        }
                        .foregroundStyle(EnvironmentTier.production.accentHex.swiftUIColor)
                        .padding(10)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(EnvironmentTier.production.accentHex.swiftUIColor.opacity(0.10))
                        .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                    }

                    VStack(alignment: .leading, spacing: 5) {
                        Text("Identity Label")
                            .font(.system(size: 11.5, weight: .semibold))
                            .foregroundStyle(p.muted.swiftUIColor)
                        TBTextInputField(placeholder: "e.g. Production Deploy Key, Windows Admin", text: $label, icon: "tag", palette: p)
                    }

                    HStack(spacing: 12) {
                        VStack(alignment: .leading, spacing: 5) {
                            Text("Credential Type")
                                .font(.system(size: 11.5, weight: .semibold))
                                .foregroundStyle(p.muted.swiftUIColor)
                            TBSelectMenu(title: kindLabel, icon: "key", palette: p) {
                                ForEach(supportedKinds, id: \.id) { opt in
                                    Button(opt.title) { kind = opt.id }
                                }
                            }
                        }

                        VStack(alignment: .leading, spacing: 5) {
                            Text("Default Username (optional)")
                                .font(.system(size: 11.5, weight: .semibold))
                                .foregroundStyle(p.muted.swiftUIColor)
                            TBTextInputField(placeholder: "e.g. deploy, root, user@domain", text: $defaultUsername, icon: "person", mono: true, palette: p)
                        }
                    }

                    VStack(alignment: .leading, spacing: 5) {
                        Text("Vault Scope")
                            .font(.system(size: 11.5, weight: .semibold))
                            .foregroundStyle(p.muted.swiftUIColor)
                        TBSelectMenu(title: scopeLabel(vaultScope), icon: "lock.shield", palette: p) {
                            Button("Personal Vault") { vaultScope = "personal" }
                            ForEach(state.orgs) { org in
                                Button("Org · \(org.name)") { vaultScope = "org:\(org.id)" }
                            }
                            ForEach(state.allTeams) { team in
                                Button("Team · \(team.name)") { vaultScope = "team:\(team.id)" }
                            }
                        }
                    }

                    if isPasswordKind {
                        VStack(alignment: .leading, spacing: 5) {
                            HStack {
                                Text("Password")
                                    .font(.system(size: 11.5, weight: .semibold))
                                    .foregroundStyle(p.muted.swiftUIColor)
                                Spacer()
                                Button {
                                    showSecret.toggle()
                                } label: {
                                    Label(showSecret ? "Hide" : "Reveal", systemImage: showSecret ? "eye.slash" : "eye")
                                        .font(.system(size: 11))
                                        .foregroundStyle(p.muted.swiftUIColor)
                                }
                                .buttonStyle(.plain)
                                .focusEffectDisabled()
                            }
                            TBTextInputField(
                                placeholder: existing == nil ? "Enter password" : "Leave unchanged or enter new password",
                                text: $secret,
                                icon: "lock",
                                isSecure: !showSecret,
                                palette: p
                            )
                        }
                    } else {
                        VStack(alignment: .leading, spacing: 6) {
                            HStack(spacing: 8) {
                                Text("Private Key (PEM / OpenSSH)")
                                    .font(.system(size: 11.5, weight: .semibold))
                                    .foregroundStyle(p.muted.swiftUIColor)
                                Spacer()
                                if kind == "ed25519" {
                                    Button {
                                        let comment = defaultUsername.isEmpty ? (label.isEmpty ? "termbase" : label) : defaultUsername
                                        if let kp = NativeSSHKeygen.generateEd25519(comment: comment) {
                                            secret = kp.privateKeyPem
                                            publicKeyOpenSSH = kp.publicKeyOpenSSH
                                            fingerprint = kp.fingerprint
                                            validationError = ""
                                            state.showToast("Generated Ed25519 keypair (\(kp.fingerprint))")
                                        } else {
                                            validationError = "Failed to generate Ed25519 keypair."
                                        }
                                    } label: {
                                        Label("Generate Ed25519", systemImage: "wand.and.stars")
                                    }
                                    .buttonStyle(TBOutlineButtonStyle(palette: p))
                                }
                                Button {
                                    let panel = NSOpenPanel()
                                    panel.title = "Choose SSH Private Key"
                                    panel.showsHiddenFiles = true
                                    panel.directoryURL = URL(fileURLWithPath: NSHomeDirectory()).appendingPathComponent(".ssh")
                                    if panel.runModal() == .OK, let url = panel.url,
                                       let content = try? String(contentsOf: url, encoding: .utf8)
                                    {
                                        secret = content
                                        if label.isEmpty { label = url.lastPathComponent }
                                        let pubURL = URL(fileURLWithPath: url.path + ".pub")
                                        if let pub = try? String(contentsOf: pubURL, encoding: .utf8) {
                                            publicKeyOpenSSH = pub.trimmingCharacters(in: .whitespacesAndNewlines)
                                        }
                                    }
                                } label: {
                                    Label("Browse ~/.ssh…", systemImage: "folder")
                                }
                                .buttonStyle(TBOutlineButtonStyle(palette: p))
                            }
                            TextEditor(text: $secret)
                                .font(.system(size: 11, design: .monospaced))
                                .foregroundStyle(p.text.swiftUIColor)
                                .scrollContentBackground(.hidden)
                                .padding(8)
                                .frame(height: 130)
                                .background(p.canvas.swiftUIColor)
                                .overlay(RoundedRectangle(cornerRadius: 8, style: .continuous).stroke(p.border.swiftUIColor, lineWidth: 1))
                                .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                            if !fingerprint.isEmpty {
                                Text("Fingerprint: \(fingerprint)")
                                    .font(.system(size: 10.5, design: .monospaced))
                                    .foregroundStyle(p.brandEmerald.swiftUIColor)
                            }
                        }
                    }
                }
                .padding(20)
            }

            Rectangle().fill(p.border.swiftUIColor).frame(height: 1)

            HStack(spacing: 10) {
                if let existing {
                    Button("Delete") {
                        state.deleteKeychainEntry(id: existing.id)
                        dismiss()
                    }
                    .buttonStyle(TBOutlineButtonStyle(palette: p))
                    .foregroundStyle(EnvironmentTier.production.accentHex.swiftUIColor)
                }
                Spacer()
                Button("Cancel") { dismiss() }
                    .buttonStyle(TBOutlineButtonStyle(palette: p))
                Button(existing == nil ? "Save Identity" : "Save Changes") {
                    saveIdentity()
                }
                .buttonStyle(TBPrimaryEmeraldButtonStyle())
                .keyboardShortcut(.defaultAction)
            }
            .padding(.horizontal, 20)
            .padding(.vertical, 12)
            .background(p.rail.swiftUIColor)
        }
        .frame(width: 560, height: isPasswordKind ? 410 : 515)
        .background(p.panel.swiftUIColor)
        .preferredColorScheme(state.themeMode == .dark ? .dark : .light)
        .onAppear {
            guard !didLoad else { return }
            didLoad = true
            vaultScope = state.effectiveWriteVaultScope
            if let item = existing {
                label = item.label
                kind = item.kind
                defaultUsername = item.defaultUsername
                vaultScope = item.vaultId
                publicKeyOpenSSH = item.publicKeyOpenSSH
                fingerprint = item.publicKeyFingerprint
                secret = state.keychainSecret(for: item.id) ?? ""
            } else {
                kind = initialKind.isEmpty ? "password" : initialKind
            }
        }
    }

    private func scopeLabel(_ scope: String) -> String {
        if scope == "personal" { return "Personal Vault" }
        if scope.hasPrefix("org:"), let org = state.orgs.first(where: { "org:\($0.id)" == scope }) {
            return "Org · \(org.name)"
        }
        if scope.hasPrefix("team:"), let team = state.allTeams.first(where: { "team:\($0.id)" == scope }) {
            return "Team · \(team.name)"
        }
        return scope
    }

    private func saveIdentity() {
        let cleanLabel = label.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !cleanLabel.isEmpty else {
            validationError = "Enter an Identity Label before saving."
            return
        }
        if existing == nil && secret.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            validationError = isPasswordKind
                ? "Enter a password to store in TermBase's encrypted vault."
                : "Paste a private key, browse ~/.ssh, or generate an Ed25519 keypair."
            return
        }
        let entry = KeychainEntry(
            id: existing?.id ?? UUID().uuidString.lowercased(),
            vaultId: vaultScope,
            label: cleanLabel,
            kind: kind,
            defaultUsername: defaultUsername.trimmingCharacters(in: .whitespacesAndNewlines),
            publicKeyFingerprint: fingerprint,
            publicKeyOpenSSH: publicKeyOpenSSH,
            hardwareBacked: existing?.hardwareBacked ?? false
        )
        state.upsertKeychainEntry(entry, secret: secret.isEmpty ? nil : secret)
        dismiss()
    }
}

// MARK: - 3. Keychain Identity Details Sheet (Masked Secret Reveal + Copy + Linked Hosts)

struct KeychainDetailsSheet: View {
    @Bindable var state: TermBaseAppState
    let item: KeychainEntry
    @Environment(\.dismiss) private var dismiss

    @State private var revealSecret = false
    @State private var copiedSecret = false
    @State private var copiedPub = false

    private var p: TermBasePalette { state.palette }

    private var liveItem: KeychainEntry {
        state.keychainItems.first(where: { $0.id == item.id }) ?? item
    }

    var body: some View {
        let entry = liveItem
        let rawSecret = state.keychainSecret(for: entry.id) ?? ""
        let linkedHosts = state.hostsUsingKeychain(id: entry.id)

        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 12) {
                ZStack {
                    RoundedRectangle(cornerRadius: 10, style: .continuous)
                        .fill(p.brandEmerald.swiftUIColor.opacity(0.16))
                        .frame(width: 36, height: 36)
                    Image(systemName: entry.kind == "password" ? "lock.fill" : "key.fill")
                        .font(.system(size: 16))
                        .foregroundStyle(p.brandEmerald.swiftUIColor)
                }
                VStack(alignment: .leading, spacing: 2) {
                    Text(entry.label)
                        .font(.system(size: 15.5, weight: .bold))
                        .foregroundStyle(p.text.swiftUIColor)
                    Text("\(entry.kind.uppercased()) · Encrypted in TermBase AES-256-GCM Vault")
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

            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    tbSheetCard(palette: p) {
                        TBDetailRow(label: "Label", value: entry.label, palette: p)
                        tbSheetDivider(p)
                        TBDetailRow(label: "Type", value: entry.kind.uppercased(), mono: true, palette: p)
                        tbSheetDivider(p)
                        TBDetailRow(label: "Default Username", value: entry.defaultUsername.isEmpty ? "Any user" : entry.defaultUsername, mono: true, copyable: !entry.defaultUsername.isEmpty, palette: p)
                        tbSheetDivider(p)
                        TBDetailRow(label: "Vault Scope", value: entry.vaultId, mono: true, palette: p)
                        if !entry.publicKeyFingerprint.isEmpty {
                            tbSheetDivider(p)
                            TBDetailRow(label: "Fingerprint", value: entry.publicKeyFingerprint, mono: true, copyable: true, palette: p)
                        }
                    }

                    VStack(alignment: .leading, spacing: 6) {
                        HStack {
                            Text(entry.kind == "password" ? "STORED PASSWORD" : "STORED PRIVATE KEY")
                                .font(.system(size: 10.5, weight: .bold))
                                .tracking(0.5)
                                .foregroundStyle(p.muted.swiftUIColor)
                            Spacer()
                            Button {
                                revealSecret.toggle()
                            } label: {
                                Label(revealSecret ? "Hide" : "Reveal", systemImage: revealSecret ? "eye.slash" : "eye")
                                    .font(.system(size: 11))
                            }
                            .buttonStyle(TBOutlineButtonStyle(palette: p))
                            .disabled(rawSecret.isEmpty)

                            Button {
                                NSPasteboard.general.clearContents()
                                NSPasteboard.general.setString(rawSecret, forType: .string)
                                copiedSecret = true
                                DispatchQueue.main.asyncAfter(deadline: .now() + 1.5) { copiedSecret = false }
                            } label: {
                                Label(copiedSecret ? "Copied" : "Copy", systemImage: copiedSecret ? "checkmark" : "doc.on.doc")
                                    .font(.system(size: 11))
                            }
                            .buttonStyle(TBOutlineButtonStyle(palette: p))
                            .disabled(rawSecret.isEmpty)
                        }

                        Text(rawSecret.isEmpty ? "(No secret stored)" : (revealSecret ? rawSecret : String(repeating: "•", count: min(max(rawSecret.count, 12), 28))))
                            .font(.system(size: 11.5, design: .monospaced))
                            .foregroundStyle(p.text.swiftUIColor)
                            .textSelection(.enabled)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .padding(10)
                            .background(p.canvas.swiftUIColor)
                            .overlay(RoundedRectangle(cornerRadius: 8, style: .continuous).stroke(p.border.swiftUIColor, lineWidth: 1))
                            .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                    }

                    if !entry.publicKeyOpenSSH.isEmpty {
                        VStack(alignment: .leading, spacing: 6) {
                            HStack {
                                Text("OPENSSH PUBLIC KEY")
                                    .font(.system(size: 10.5, weight: .bold))
                                    .tracking(0.5)
                                    .foregroundStyle(p.muted.swiftUIColor)
                                Spacer()
                                Button {
                                    NSPasteboard.general.clearContents()
                                    NSPasteboard.general.setString(entry.publicKeyOpenSSH, forType: .string)
                                    copiedPub = true
                                    DispatchQueue.main.asyncAfter(deadline: .now() + 1.5) { copiedPub = false }
                                } label: {
                                    Label(copiedPub ? "Copied" : "Copy Public Key", systemImage: copiedPub ? "checkmark" : "doc.on.doc")
                                        .font(.system(size: 11))
                                }
                                .buttonStyle(TBOutlineButtonStyle(palette: p))
                            }
                            Text(entry.publicKeyOpenSSH)
                                .font(.system(size: 11, design: .monospaced))
                                .foregroundStyle(p.muted.swiftUIColor)
                                .textSelection(.enabled)
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .padding(10)
                                .background(p.canvas.swiftUIColor)
                                .overlay(RoundedRectangle(cornerRadius: 8, style: .continuous).stroke(p.border.swiftUIColor, lineWidth: 1))
                                .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                        }
                    }

                    VStack(alignment: .leading, spacing: 6) {
                        Text("ASSIGNED HOSTS (\(linkedHosts.count))")
                            .font(.system(size: 10.5, weight: .bold))
                            .tracking(0.5)
                            .foregroundStyle(p.muted.swiftUIColor)
                        if linkedHosts.isEmpty {
                            Text("Not assigned to any host yet. Pick this identity in a host's Auth & Keys settings.")
                                .font(.system(size: 11.5))
                                .foregroundStyle(p.muted.swiftUIColor)
                        } else {
                            tbSheetCard(palette: p) {
                                ForEach(Array(linkedHosts.enumerated()), id: \.element.id) { idx, h in
                                    if idx > 0 { tbSheetDivider(p) }
                                    HStack(spacing: 8) {
                                        TBProtocolBadge(proto: h.protocolKind, size: 22)
                                        Text(h.label)
                                            .font(.system(size: 12.5, weight: .semibold))
                                        Text("\(h.username)@\(h.address)")
                                            .font(.system(size: 11, design: .monospaced))
                                            .foregroundStyle(p.muted.swiftUIColor)
                                        Spacer()
                                        TBAccentIconButton(
                                            systemImage: "play.fill",
                                            tooltip: "Connect to \(h.label)",
                                            accent: p.brandEmerald.swiftUIColor,
                                            width: 26,
                                            height: 24,
                                            iconSize: 10
                                        ) {
                                            dismiss()
                                            state.openHostTab(h)
                                        }
                                    }
                                    .padding(.horizontal, 12)
                                    .padding(.vertical, 8)
                                }
                            }
                        }
                    }
                }
                .padding(20)
            }

            Rectangle().fill(p.border.swiftUIColor).frame(height: 1)

            HStack(spacing: 8) {
                Button("Delete") {
                    state.deleteKeychainEntry(id: entry.id)
                    dismiss()
                }
                .buttonStyle(TBOutlineButtonStyle(palette: p))
                .foregroundStyle(EnvironmentTier.production.accentHex.swiftUIColor)

                Button("Duplicate") {
                    state.duplicateKeychainEntry(id: entry.id)
                    dismiss()
                }
                .buttonStyle(TBOutlineButtonStyle(palette: p))

                Spacer()

                Button("Edit…") {
                    dismiss()
                    state.editingKeychainItem = entry
                    state.keychainEditorVisible = true
                }
                .buttonStyle(TBPrimaryEmeraldButtonStyle())
            }
            .padding(.horizontal, 20)
            .padding(.vertical, 12)
            .background(p.rail.swiftUIColor)
        }
        .frame(width: 540, height: 470)
        .background(p.panel.swiftUIColor)
        .preferredColorScheme(state.themeMode == .dark ? .dark : .light)
    }
}

// MARK: - 4. Port Forwarding Rule Editor & Details Sheets

struct TunnelEditorSheet: View {
    @Bindable var state: TermBaseAppState
    let existing: PortForwardRule?
    @Environment(\.dismiss) private var dismiss

    @State private var label = ""
    @State private var hostId = ""
    @State private var direction: TunnelDirectionKind = .local
    @State private var bindAddress = "127.0.0.1"
    @State private var bindPort = "5432"
    @State private var targetHost = "127.0.0.1"
    @State private var targetPort = "5432"
    @State private var autoStart = false
    @State private var validationError = ""
    @State private var didLoad = false

    private var p: TermBasePalette { state.palette }
    private var sshHosts: [SavedHost] { state.hosts.filter { $0.protocolKind == .ssh } }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 12) {
                ZStack {
                    RoundedRectangle(cornerRadius: 10, style: .continuous)
                        .fill(p.brandEmerald.swiftUIColor.opacity(0.16))
                        .frame(width: 36, height: 36)
                    Image(systemName: "point.3.connected.trianglepath.dotted")
                        .font(.system(size: 16))
                        .foregroundStyle(p.brandEmerald.swiftUIColor)
                }
                VStack(alignment: .leading, spacing: 2) {
                    Text(existing == nil ? "New Port Forwarding Rule" : "Edit Port Forwarding Rule")
                        .font(.system(size: 15.5, weight: .bold))
                        .foregroundStyle(p.text.swiftUIColor)
                    Text("Forward private services securely over an SSH bastion (-L, -R, or -D SOCKS5).")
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
                if !validationError.isEmpty {
                    Text(validationError)
                        .font(.system(size: 12))
                        .foregroundStyle(EnvironmentTier.production.accentHex.swiftUIColor)
                        .padding(10)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(EnvironmentTier.production.accentHex.swiftUIColor.opacity(0.10))
                        .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                }

                if sshHosts.isEmpty {
                    HStack(spacing: 8) {
                        Image(systemName: "info.circle.fill")
                            .foregroundStyle(EnvironmentTier.staging.accentHex.swiftUIColor)
                        Text("You need at least one SSH host to create a port forwarding tunnel.")
                            .font(.system(size: 12))
                            .foregroundStyle(p.text.swiftUIColor)
                        Spacer()
                        Button("New SSH Host…") {
                            dismiss()
                            state.editingHost = nil
                            state.newHostSheetVisible = true
                        }
                        .buttonStyle(TBOutlineButtonStyle(palette: p))
                    }
                    .padding(10)
                    .background(EnvironmentTier.staging.accentHex.swiftUIColor.opacity(0.12))
                    .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                }

                VStack(alignment: .leading, spacing: 5) {
                    Text("Rule Label").font(.system(size: 11.5, weight: .semibold)).foregroundStyle(p.muted.swiftUIColor)
                    TBTextInputField(placeholder: "e.g. Prod Postgres Tunnel", text: $label, icon: "tag", palette: p)
                }

                HStack(spacing: 12) {
                    VStack(alignment: .leading, spacing: 5) {
                        Text("SSH Bastion Host").font(.system(size: 11.5, weight: .semibold)).foregroundStyle(p.muted.swiftUIColor)
                        let bastionTitle = sshHosts.first(where: { $0.id == hostId })?.label ?? "Select SSH host…"
                        TBSelectMenu(title: bastionTitle, icon: "server.rack", palette: p) {
                            ForEach(sshHosts) { h in
                                Button("\(h.label) (\(h.address))") { hostId = h.id }
                            }
                        }
                    }

                    VStack(alignment: .leading, spacing: 5) {
                        Text("Direction").font(.system(size: 11.5, weight: .semibold)).foregroundStyle(p.muted.swiftUIColor)
                        TBSelectMenu(title: direction.rawValue, icon: "arrow.left.arrow.right", palette: p) {
                            ForEach(TunnelDirectionKind.allCases, id: \.self) { d in
                                Button(d.rawValue) { direction = d }
                            }
                        }
                    }
                }

                HStack(spacing: 12) {
                    VStack(alignment: .leading, spacing: 5) {
                        Text("Bind Address").font(.system(size: 11.5, weight: .semibold)).foregroundStyle(p.muted.swiftUIColor)
                        TBTextInputField(placeholder: "127.0.0.1", text: $bindAddress, mono: true, palette: p)
                    }
                    VStack(alignment: .leading, spacing: 5) {
                        Text("Bind Port").font(.system(size: 11.5, weight: .semibold)).foregroundStyle(p.muted.swiftUIColor)
                        TBTextInputField(placeholder: "5432", text: $bindPort, mono: true, palette: p)
                    }
                }

                if direction != .dynamicSocks5 {
                    HStack(spacing: 12) {
                        VStack(alignment: .leading, spacing: 5) {
                            Text("Target Host").font(.system(size: 11.5, weight: .semibold)).foregroundStyle(p.muted.swiftUIColor)
                            TBTextInputField(placeholder: "127.0.0.1 or internal-db.local", text: $targetHost, mono: true, palette: p)
                        }
                        VStack(alignment: .leading, spacing: 5) {
                            Text("Target Port").font(.system(size: 11.5, weight: .semibold)).foregroundStyle(p.muted.swiftUIColor)
                            TBTextInputField(placeholder: "5432", text: $targetPort, mono: true, palette: p)
                        }
                    }
                }

                Toggle("Auto-start tunnel when vault opens", isOn: $autoStart)
                    .toggleStyle(.switch)
                    .font(.system(size: 12.5))
                    .tint(p.brandEmerald.swiftUIColor)
            }
            .padding(20)

            Rectangle().fill(p.border.swiftUIColor).frame(height: 1)

            HStack(spacing: 10) {
                if let existing {
                    Button("Delete") {
                        state.deleteTunnel(id: existing.id)
                        dismiss()
                    }
                    .buttonStyle(TBOutlineButtonStyle(palette: p))
                    .foregroundStyle(EnvironmentTier.production.accentHex.swiftUIColor)
                }
                Spacer()
                Button("Cancel") { dismiss() }
                    .buttonStyle(TBOutlineButtonStyle(palette: p))
                Button(existing == nil ? "Save Rule" : "Save Changes") {
                    saveRule()
                }
                .buttonStyle(TBPrimaryEmeraldButtonStyle())
            }
            .padding(.horizontal, 20)
            .padding(.vertical, 12)
            .background(p.rail.swiftUIColor)
        }
        .frame(width: 520)
        .background(p.panel.swiftUIColor)
        .preferredColorScheme(state.themeMode == .dark ? .dark : .light)
        .onAppear {
            guard !didLoad else { return }
            didLoad = true
            if let r = existing {
                label = r.label
                hostId = r.hostId
                direction = r.direction
                bindAddress = r.bindAddress
                bindPort = String(r.bindPort)
                targetHost = r.targetHost
                targetPort = r.targetPort > 0 ? String(r.targetPort) : ""
                autoStart = r.autoStart
            } else {
                hostId = sshHosts.first?.id ?? ""
            }
        }
    }

    private func saveRule() {
        let cleanLabel = label.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !cleanLabel.isEmpty else { validationError = "Enter a rule label."; return }
        guard !hostId.isEmpty else { validationError = "Select an SSH bastion host first."; return }
        guard let bp = UInt16(bindPort.trimmingCharacters(in: .whitespacesAndNewlines)), bp > 0 else {
            validationError = "Enter a valid Bind Port (1–65535)."; return
        }
        let tp: UInt16
        if direction == .dynamicSocks5 {
            tp = 0
        } else {
            guard !targetHost.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
                validationError = "Enter a Target Host."; return
            }
            guard let parsedTp = UInt16(targetPort.trimmingCharacters(in: .whitespacesAndNewlines)), parsedTp > 0 else {
                validationError = "Enter a valid Target Port (1–65535)."; return
            }
            tp = parsedTp
        }
        let env = state.hosts.first(where: { $0.id == hostId })?.environment ?? .default
        let rule = PortForwardRule(
            id: existing?.id ?? UUID().uuidString.lowercased(),
            vaultId: existing?.vaultId ?? state.effectiveWriteVaultScope,
            hostId: hostId,
            label: cleanLabel,
            direction: direction,
            bindAddress: bindAddress.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? "127.0.0.1" : bindAddress.trimmingCharacters(in: .whitespacesAndNewlines),
            bindPort: bp,
            targetHost: direction == .dynamicSocks5 ? "" : targetHost.trimmingCharacters(in: .whitespacesAndNewlines),
            targetPort: tp,
            autoStart: autoStart,
            active: false,
            environment: env
        )
        state.upsertTunnel(rule)
        dismiss()
    }
}

struct TunnelDetailsSheet: View {
    @Bindable var state: TermBaseAppState
    let rule: PortForwardRule
    @Environment(\.dismiss) private var dismiss

    private var p: TermBasePalette { state.palette }
    private var liveRule: PortForwardRule { state.tunnels.first(where: { $0.id == rule.id }) ?? rule }

    var body: some View {
        let r = liveRule
        let bastion = state.hosts.first(where: { $0.id == r.hostId })

        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 12) {
                Circle()
                    .fill(r.active ? p.brandEmerald.swiftUIColor : p.subtle.swiftUIColor)
                    .frame(width: 12, height: 12)
                VStack(alignment: .leading, spacing: 2) {
                    Text(r.label).font(.system(size: 15.5, weight: .bold))
                    Text(r.active ? "Running · \(r.activeConnections) active connection(s)" : "Stopped")
                        .font(.system(size: 11.5))
                        .foregroundStyle(r.active ? p.brandEmerald.swiftUIColor : p.muted.swiftUIColor)
                }
                Spacer()
                TBModalCloseButton(palette: p) { dismiss() }
            }
            .padding(.horizontal, 20)
            .padding(.top, 18)
            .padding(.bottom, 14)

            Rectangle().fill(p.border.swiftUIColor).frame(height: 1)

            VStack(alignment: .leading, spacing: 14) {
                tbSheetCard(palette: p) {
                    TBDetailRow(label: "Direction", value: r.direction.rawValue, palette: p)
                    tbSheetDivider(p)
                    TBDetailRow(label: "SSH Bastion", value: bastion.map { "\($0.label) (\($0.address))" } ?? r.hostId, mono: true, palette: p)
                    tbSheetDivider(p)
                    TBDetailRow(label: "Bind Endpoint", value: r.bindEndpoint, mono: true, copyable: true, palette: p)
                    tbSheetDivider(p)
                    TBDetailRow(label: "Target Endpoint", value: r.targetEndpoint, mono: true, copyable: true, palette: p)
                    tbSheetDivider(p)
                    TBDetailRow(label: "Traffic", value: "RX \(r.bytesRx) B · TX \(r.bytesTx) B", mono: true, palette: p)
                    if let err = r.lastError, !err.isEmpty {
                        tbSheetDivider(p)
                        TBDetailRow(label: "Last Error", value: err, valueColor: EnvironmentTier.production.accentHex.swiftUIColor, palette: p)
                    }
                }
            }
            .padding(20)

            Rectangle().fill(p.border.swiftUIColor).frame(height: 1)

            HStack(spacing: 8) {
                Button("Delete") {
                    state.deleteTunnel(id: r.id)
                    dismiss()
                }
                .buttonStyle(TBOutlineButtonStyle(palette: p))
                .foregroundStyle(EnvironmentTier.production.accentHex.swiftUIColor)
                Spacer()
                Button("Edit…") {
                    dismiss()
                    state.editingTunnel = r
                    state.tunnelEditorVisible = true
                }
                .buttonStyle(TBOutlineButtonStyle(palette: p))
                Button(r.active ? "Stop Tunnel" : "Start Tunnel") {
                    state.toggleTunnel(id: r.id)
                }
                .buttonStyle(TBPrimaryEmeraldButtonStyle(
                    accent: r.active ? EnvironmentTier.staging.accentHex.swiftUIColor : p.brandEmerald.swiftUIColor
                ))
            }
            .padding(.horizontal, 20)
            .padding(.vertical, 12)
            .background(p.rail.swiftUIColor)
        }
        .frame(width: 480)
        .background(p.panel.swiftUIColor)
        .preferredColorScheme(state.themeMode == .dark ? .dark : .light)
    }
}

// MARK: - 5. Snippet Editor & Details Sheets

struct SnippetEditorSheet: View {
    @Bindable var state: TermBaseAppState
    let existing: SnippetItem?
    @Environment(\.dismiss) private var dismiss

    @State private var name = ""
    @State private var folder = "Ops"
    @State private var bodyText = ""
    @State private var tagsText = ""
    @State private var executeImmediately = false
    @State private var validationError = ""
    @State private var didLoad = false

    private var p: TermBasePalette { state.palette }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 12) {
                ZStack {
                    RoundedRectangle(cornerRadius: 10, style: .continuous)
                        .fill(p.brandEmerald.swiftUIColor.opacity(0.16))
                        .frame(width: 36, height: 36)
                    Image(systemName: "text.insert")
                        .font(.system(size: 16))
                        .foregroundStyle(p.brandEmerald.swiftUIColor)
                }
                VStack(alignment: .leading, spacing: 2) {
                    Text(existing == nil ? "New Command Snippet" : "Edit Command Snippet")
                        .font(.system(size: 15.5, weight: .bold))
                    Text("Save reusable shell commands for single terminals or MultiExec broadcasts.")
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
                if !validationError.isEmpty {
                    Text(validationError)
                        .font(.system(size: 12))
                        .foregroundStyle(EnvironmentTier.production.accentHex.swiftUIColor)
                        .padding(10)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(EnvironmentTier.production.accentHex.swiftUIColor.opacity(0.10))
                        .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                }

                HStack(spacing: 12) {
                    VStack(alignment: .leading, spacing: 5) {
                        Text("Snippet Name").font(.system(size: 11.5, weight: .semibold)).foregroundStyle(p.muted.swiftUIColor)
                        TBTextInputField(placeholder: "e.g. Tail Nginx Errors", text: $name, icon: "tag", palette: p)
                    }
                    VStack(alignment: .leading, spacing: 5) {
                        Text("Folder").font(.system(size: 11.5, weight: .semibold)).foregroundStyle(p.muted.swiftUIColor)
                        TBTextInputField(placeholder: "Ops", text: $folder, icon: "folder", palette: p)
                    }
                }

                VStack(alignment: .leading, spacing: 5) {
                    Text("Command Template").font(.system(size: 11.5, weight: .semibold)).foregroundStyle(p.muted.swiftUIColor)
                    TextEditor(text: $bodyText)
                        .font(.system(size: 12, design: .monospaced))
                        .foregroundStyle(p.text.swiftUIColor)
                        .scrollContentBackground(.hidden)
                        .padding(8)
                        .frame(height: 110)
                        .background(p.canvas.swiftUIColor)
                        .overlay(RoundedRectangle(cornerRadius: 8, style: .continuous).stroke(p.border.swiftUIColor, lineWidth: 1))
                        .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                }

                VStack(alignment: .leading, spacing: 5) {
                    Text("Tags (comma-separated)").font(.system(size: 11.5, weight: .semibold)).foregroundStyle(p.muted.swiftUIColor)
                    TBTextInputField(placeholder: "nginx, logs, ops", text: $tagsText, icon: "number", palette: p)
                }

                Toggle("Execute immediately on insert", isOn: $executeImmediately)
                    .toggleStyle(.switch)
                    .font(.system(size: 12.5))
                    .tint(p.brandEmerald.swiftUIColor)
            }
            .padding(20)

            Rectangle().fill(p.border.swiftUIColor).frame(height: 1)

            HStack(spacing: 10) {
                if let existing {
                    Button("Delete") {
                        state.deleteSnippet(id: existing.id)
                        dismiss()
                    }
                    .buttonStyle(TBOutlineButtonStyle(palette: p))
                    .foregroundStyle(EnvironmentTier.production.accentHex.swiftUIColor)
                }
                Spacer()
                Button("Cancel") { dismiss() }
                    .buttonStyle(TBOutlineButtonStyle(palette: p))
                Button(existing == nil ? "Save Snippet" : "Save Changes") {
                    saveSnippet()
                }
                .buttonStyle(TBPrimaryEmeraldButtonStyle())
            }
            .padding(.horizontal, 20)
            .padding(.vertical, 12)
            .background(p.rail.swiftUIColor)
        }
        .frame(width: 520)
        .background(p.panel.swiftUIColor)
        .preferredColorScheme(state.themeMode == .dark ? .dark : .light)
        .onAppear {
            guard !didLoad else { return }
            didLoad = true
            if let s = existing {
                name = s.name
                folder = s.folder
                bodyText = s.body
                tagsText = s.tags.joined(separator: ", ")
                executeImmediately = s.executeImmediately
            }
        }
    }

    private func saveSnippet() {
        let cleanName = name.trimmingCharacters(in: .whitespacesAndNewlines)
        let cleanBody = bodyText.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !cleanName.isEmpty else { validationError = "Enter a snippet name."; return }
        guard !cleanBody.isEmpty else { validationError = "Enter the shell command template."; return }
        let tags = tagsText.split(separator: ",").map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }
        let item = SnippetItem(
            id: existing?.id ?? UUID().uuidString.lowercased(),
            vaultId: existing?.vaultId ?? state.effectiveWriteVaultScope,
            name: cleanName,
            folder: folder.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? "Ops" : folder.trimmingCharacters(in: .whitespacesAndNewlines),
            body: cleanBody,
            executeImmediately: executeImmediately,
            tags: tags
        )
        state.upsertSnippet(item)
        dismiss()
    }
}

struct SnippetDetailsSheet: View {
    @Bindable var state: TermBaseAppState
    let snippet: SnippetItem
    @Environment(\.dismiss) private var dismiss
    @State private var copied = false

    private var p: TermBasePalette { state.palette }
    private var liveSnippet: SnippetItem { state.snippets.first(where: { $0.id == snippet.id }) ?? snippet }

    var body: some View {
        let s = liveSnippet
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 12) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(s.name).font(.system(size: 15.5, weight: .bold))
                    Text("Folder: \(s.folder)\(s.tags.isEmpty ? "" : " · " + s.tags.joined(separator: ", "))")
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

            VStack(alignment: .leading, spacing: 12) {
                Text("COMMAND")
                    .font(.system(size: 10.5, weight: .bold))
                    .foregroundStyle(p.muted.swiftUIColor)
                ScrollView {
                    Text(s.body)
                        .font(.system(size: 12.5, design: .monospaced))
                        .foregroundStyle(p.text.swiftUIColor)
                        .textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                .frame(maxHeight: 160)
                .padding(12)
                .background(p.canvas.swiftUIColor)
                .overlay(RoundedRectangle(cornerRadius: 8, style: .continuous).stroke(p.border.swiftUIColor, lineWidth: 1))
                .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
            }
            .padding(20)

            Rectangle().fill(p.border.swiftUIColor).frame(height: 1)

            HStack(spacing: 8) {
                Button("Delete") {
                    state.deleteSnippet(id: s.id)
                    dismiss()
                }
                .buttonStyle(TBOutlineButtonStyle(palette: p))
                .foregroundStyle(EnvironmentTier.production.accentHex.swiftUIColor)
                Button("Duplicate") {
                    state.duplicateSnippet(id: s.id)
                    dismiss()
                }
                .buttonStyle(TBOutlineButtonStyle(palette: p))
                Spacer()
                Button(copied ? "Copied" : "Copy Command") {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(s.body, forType: .string)
                    copied = true
                    state.showToast("Copied snippet \"\(s.name)\"")
                }
                .buttonStyle(TBOutlineButtonStyle(palette: p))
                Button("Edit…") {
                    dismiss()
                    state.editingSnippet = s
                    state.snippetEditorVisible = true
                }
                .buttonStyle(TBPrimaryEmeraldButtonStyle())
            }
            .padding(.horizontal, 20)
            .padding(.vertical, 12)
            .background(p.rail.swiftUIColor)
        }
        .frame(width: 500)
        .background(p.panel.swiftUIColor)
        .preferredColorScheme(state.themeMode == .dark ? .dark : .light)
    }
}

// MARK: - 6. Workspace Editor & Details Sheets

struct WorkspaceEditorSheet: View {
    @Bindable var state: TermBaseAppState
    let existing: SavedWorkspace?
    @Environment(\.dismiss) private var dismiss

    @State private var name = ""
    @State private var primaryId = ""
    @State private var secondaryId = ""
    @State private var splitAxis = "vertical"
    @State private var validationError = ""
    @State private var didLoad = false

    private var p: TermBasePalette { state.palette }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 12) {
                ZStack {
                    RoundedRectangle(cornerRadius: 10, style: .continuous)
                        .fill(p.brandEmerald.swiftUIColor.opacity(0.16))
                        .frame(width: 36, height: 36)
                    Image(systemName: "rectangle.split.2x2")
                        .font(.system(size: 16))
                        .foregroundStyle(p.brandEmerald.swiftUIColor)
                }
                VStack(alignment: .leading, spacing: 2) {
                    Text(existing == nil ? "New Split Workspace" : "Edit Split Workspace")
                        .font(.system(size: 15.5, weight: .bold))
                    Text("Pair hosts into a reusable split-pane workspace launched on demand.")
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
                if !validationError.isEmpty {
                    Text(validationError)
                        .font(.system(size: 12))
                        .foregroundStyle(EnvironmentTier.production.accentHex.swiftUIColor)
                        .padding(10)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(EnvironmentTier.production.accentHex.swiftUIColor.opacity(0.10))
                        .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                }

                VStack(alignment: .leading, spacing: 5) {
                    Text("Workspace Name").font(.system(size: 11.5, weight: .semibold)).foregroundStyle(p.muted.swiftUIColor)
                    TBTextInputField(placeholder: "e.g. Prod API + DB Split", text: $name, icon: "rectangle.split.2x2", palette: p)
                }

                HStack(spacing: 12) {
                    VStack(alignment: .leading, spacing: 5) {
                        Text("Primary Pane Host").font(.system(size: 11.5, weight: .semibold)).foregroundStyle(p.muted.swiftUIColor)
                        let primaryTitle = state.hosts.first(where: { $0.id == primaryId })?.label ?? "Choose host…"
                        TBSelectMenu(title: primaryTitle, icon: "rectangle.lefthalf.filled", palette: p) {
                            ForEach(state.hosts) { h in Button(h.label) { primaryId = h.id } }
                        }
                    }

                    VStack(alignment: .leading, spacing: 5) {
                        Text("Secondary Split Pane").font(.system(size: 11.5, weight: .semibold)).foregroundStyle(p.muted.swiftUIColor)
                        let secondaryTitle = state.hosts.first(where: { $0.id == secondaryId })?.label ?? "Single Pane (None)"
                        TBSelectMenu(title: secondaryTitle, icon: "rectangle.righthalf.filled", palette: p) {
                            Button("Single Pane (None)") { secondaryId = "" }
                            Divider()
                            ForEach(state.hosts) { h in Button(h.label) { secondaryId = h.id } }
                        }
                    }
                }
            }
            .padding(20)

            Rectangle().fill(p.border.swiftUIColor).frame(height: 1)

            HStack(spacing: 10) {
                if let existing {
                    Button("Delete") {
                        state.deleteWorkspace(id: existing.id)
                        dismiss()
                    }
                    .buttonStyle(TBOutlineButtonStyle(palette: p))
                    .foregroundStyle(EnvironmentTier.production.accentHex.swiftUIColor)
                }
                Spacer()
                Button("Cancel") { dismiss() }
                    .buttonStyle(TBOutlineButtonStyle(palette: p))
                Button(existing == nil ? "Save Workspace" : "Save Changes") {
                    saveWorkspace()
                }
                .buttonStyle(TBPrimaryEmeraldButtonStyle())
            }
            .padding(.horizontal, 20)
            .padding(.vertical, 12)
            .background(p.rail.swiftUIColor)
        }
        .frame(width: 500)
        .background(p.panel.swiftUIColor)
        .preferredColorScheme(state.themeMode == .dark ? .dark : .light)
        .onAppear {
            guard !didLoad else { return }
            didLoad = true
            if let ws = existing {
                name = ws.name
                primaryId = ws.hostIds.first ?? ""
                secondaryId = ws.hostIds.count > 1 ? ws.hostIds[1] : ""
                splitAxis = ws.splitAxis
            } else {
                primaryId = state.hosts.first?.id ?? ""
            }
        }
    }

    private func saveWorkspace() {
        let cleanName = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !cleanName.isEmpty else { validationError = "Enter a workspace name."; return }
        guard !primaryId.isEmpty else { validationError = "Select at least a primary host."; return }
        let ids = secondaryId.isEmpty ? [primaryId] : [primaryId, secondaryId]
        let ws = SavedWorkspace(
            id: existing?.id ?? UUID().uuidString.lowercased(),
            vaultId: existing?.vaultId ?? state.effectiveWriteVaultScope,
            name: cleanName,
            hostIds: ids,
            splitAxis: splitAxis
        )
        state.upsertWorkspace(ws)
        dismiss()
    }
}

struct WorkspaceDetailsSheet: View {
    @Bindable var state: TermBaseAppState
    let workspace: SavedWorkspace
    @Environment(\.dismiss) private var dismiss

    private var p: TermBasePalette { state.palette }
    private var liveWorkspace: SavedWorkspace { state.workspaces.first(where: { $0.id == workspace.id }) ?? workspace }

    var body: some View {
        let ws = liveWorkspace
        let hostLabels = ws.hostIds.map { id in
            state.hosts.first(where: { $0.id == id }).map { "\($0.label) (\($0.address))" } ?? id
        }
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 12) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(ws.name).font(.system(size: 15.5, weight: .bold))
                    Text("\(ws.hostIds.count) pane(s) · \(ws.splitAxis)")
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

            VStack(alignment: .leading, spacing: 12) {
                tbSheetCard(palette: p) {
                    TBDetailRow(label: "Workspace Name", value: ws.name, palette: p)
                    tbSheetDivider(p)
                    TBDetailRow(label: "Primary Pane", value: hostLabels.first ?? "—", mono: true, palette: p)
                    if hostLabels.count > 1 {
                        tbSheetDivider(p)
                        TBDetailRow(label: "Secondary Pane", value: hostLabels[1], mono: true, palette: p)
                    }
                    tbSheetDivider(p)
                    TBDetailRow(label: "Split Axis", value: ws.splitAxis, palette: p)
                }
            }
            .padding(20)

            Rectangle().fill(p.border.swiftUIColor).frame(height: 1)

            HStack(spacing: 8) {
                Button("Delete") {
                    state.deleteWorkspace(id: ws.id)
                    dismiss()
                }
                .buttonStyle(TBOutlineButtonStyle(palette: p))
                .foregroundStyle(EnvironmentTier.production.accentHex.swiftUIColor)
                Spacer()
                Button("Edit…") {
                    dismiss()
                    state.editingWorkspace = ws
                    state.workspaceEditorVisible = true
                }
                .buttonStyle(TBOutlineButtonStyle(palette: p))
                Button("Connect Workspace") {
                    dismiss()
                    state.openWorkspace(ws)
                }
                .buttonStyle(TBPrimaryEmeraldButtonStyle())
            }
            .padding(.horizontal, 20)
            .padding(.vertical, 12)
            .background(p.rail.swiftUIColor)
        }
        .frame(width: 480)
        .background(p.panel.swiftUIColor)
        .preferredColorScheme(state.themeMode == .dark ? .dark : .light)
    }
}

// MARK: - 7. Known Host Fingerprint Details Sheet

struct KnownHostDetailsSheet: View {
    @Bindable var state: TermBaseAppState
    let item: KnownHostItem
    @Environment(\.dismiss) private var dismiss

    private var p: TermBasePalette { state.palette }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 12) {
                Image(systemName: "checkmark.shield.fill")
                    .font(.system(size: 20))
                    .foregroundStyle(p.brandEmerald.swiftUIColor)
                VStack(alignment: .leading, spacing: 2) {
                    Text("\(item.host):\(item.port)")
                        .font(.system(size: 15, weight: .bold, design: .monospaced))
                    Text("Pinned \(item.protocolKind) TOFU Host Fingerprint")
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

            VStack(alignment: .leading, spacing: 12) {
                tbSheetCard(palette: p) {
                    TBDetailRow(label: "Protocol", value: item.protocolKind, mono: true, palette: p)
                    tbSheetDivider(p)
                    TBDetailRow(label: "Host", value: item.host, mono: true, copyable: true, palette: p)
                    tbSheetDivider(p)
                    TBDetailRow(label: "Port", value: String(item.port), mono: true, palette: p)
                    tbSheetDivider(p)
                    TBDetailRow(label: "SHA-256 Fingerprint", value: item.fingerprint, mono: true, copyable: true, palette: p)
                }
            }
            .padding(20)

            Rectangle().fill(p.border.swiftUIColor).frame(height: 1)

            HStack {
                Button("Forget Pinned Key") {
                    state.removeKnownHost(item)
                    dismiss()
                }
                .buttonStyle(TBOutlineButtonStyle(palette: p))
                .foregroundStyle(EnvironmentTier.production.accentHex.swiftUIColor)
                Spacer()
                Button("Done") { dismiss() }
                    .buttonStyle(TBPrimaryEmeraldButtonStyle())
            }
            .padding(.horizontal, 20)
            .padding(.vertical, 12)
            .background(p.rail.swiftUIColor)
        }
        .frame(width: 500)
        .background(p.panel.swiftUIColor)
        .preferredColorScheme(state.themeMode == .dark ? .dark : .light)
    }
}
#endif
