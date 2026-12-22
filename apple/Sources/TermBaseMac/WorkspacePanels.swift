#if os(macOS)
import Foundation
import SwiftUI
import TermBaseKit

struct SftpBrowserPanel: View {
    @Bindable var state: TermBaseAppState
    let initialHostId: String?

    @State private var selectedHostId: String = ""
    @State private var localPath: String = NSHomeDirectory()
    @State private var remotePath: String = "."
    @State private var localEntries: [String] = []
    @State private var remoteEntries: [SftpEntryItem] = []
    @State private var statusText: String = "Select an SSH host and click Connect"
    @State private var loading: Bool = false
    @State private var newFolderName: String = ""

    var body: some View {
        let p = state.palette
        let sshHosts = state.hosts.filter { $0.protocolKind == .ssh }
        VStack(spacing: 0) {
            HStack(spacing: 8) {
                let selectedHostTitle = sshHosts.first(where: { $0.id == selectedHostId }).map { "\($0.label) (\($0.address))" } ?? "Choose SSH host…"
                TBSelectMenu(title: selectedHostTitle, icon: "server.rack", palette: p, width: 240) {
                    Button("Choose SSH host…") { selectedHostId = "" }
                    ForEach(sshHosts) { h in
                        Button("\(h.label) (\(h.address))") { selectedHostId = h.id }
                    }
                }

                TextField("Remote path", text: $remotePath)
                    .textFieldStyle(.plain)
                    .font(.system(size: 12, design: .monospaced))
                    .padding(.horizontal, 8)
                    .frame(width: 180, height: 28)
                    .background(p.canvas.swiftUIColor)
                    .overlay(RoundedRectangle(cornerRadius: 6).stroke(p.border.swiftUIColor, lineWidth: 1))
                    .clipShape(RoundedRectangle(cornerRadius: 6))

                TBAccentIconButton(
                    systemImage: loading ? "hourglass" : "arrow.clockwise",
                    tooltip: loading ? "Loading Remote Directory…" : "List Remote Directory",
                    accent: p.brandEmerald.swiftUIColor,
                    width: 30,
                    height: 28,
                    iconSize: 11.5
                ) {
                    loadRemote()
                }
                .disabled(selectedHostId.isEmpty || loading)
                .opacity((selectedHostId.isEmpty || loading) ? 0.45 : 1)

                TextField("New folder", text: $newFolderName)
                    .textFieldStyle(.plain)
                    .font(.system(size: 12))
                    .padding(.horizontal, 8)
                    .frame(width: 120, height: 28)
                    .background(p.canvas.swiftUIColor)
                    .overlay(RoundedRectangle(cornerRadius: 6).stroke(p.border.swiftUIColor, lineWidth: 1))
                    .clipShape(RoundedRectangle(cornerRadius: 6))

                TBChromeIconButton(
                    systemImage: "folder.badge.plus",
                    tooltip: "Create Remote Folder",
                    palette: p,
                    width: 30,
                    height: 28,
                    iconSize: 12
                ) {
                    createRemoteDir()
                }
                .disabled(selectedHostId.isEmpty || newFolderName.isEmpty)
                .opacity((selectedHostId.isEmpty || newFolderName.isEmpty) ? 0.45 : 1)

                Spacer()
                Text(statusText)
                    .font(.system(size: 11))
                    .foregroundStyle(p.muted.swiftUIColor)
                    .lineLimit(1)
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 10)
            .background(p.toolbar.swiftUIColor)
            .overlay(Rectangle().frame(height: 1).foregroundStyle(p.border.swiftUIColor), alignment: .bottom)

            HSplitView {
                // Local Pane
                VStack(alignment: .leading, spacing: 0) {
                    HStack {
                        Image(systemName: "laptopcomputer")
                            .font(.system(size: 11))
                            .foregroundStyle(p.muted.swiftUIColor)
                        Text(localPath)
                            .font(.system(size: 11, weight: .semibold, design: .monospaced))
                            .foregroundStyle(p.text.swiftUIColor)
                            .lineLimit(1)
                        Spacer()
                        Button {
                            localPath = URL(fileURLWithPath: localPath).deletingLastPathComponent().path
                            loadLocal()
                        } label: {
                            Image(systemName: "arrow.up")
                                .font(.system(size: 10.5, weight: .semibold))
                        }
                        .buttonStyle(TBOutlineButtonStyle(palette: p))
                        .help("Parent folder")
                    }
                    .padding(.horizontal, 12)
                    .padding(.vertical, 8)
                    .background(p.panel.swiftUIColor)
                    .overlay(Rectangle().frame(height: 1).foregroundStyle(p.border.swiftUIColor), alignment: .bottom)

                    ScrollView {
                        LazyVStack(spacing: 1) {
                            ForEach(Array(localEntries.enumerated()), id: \.offset) { idx, name in
                                HStack(spacing: 8) {
                                    Image(systemName: "doc")
                                        .font(.system(size: 11))
                                        .foregroundStyle(p.muted.swiftUIColor)
                                    Text(name)
                                        .font(.system(size: 12, design: .monospaced))
                                        .foregroundStyle(p.text.swiftUIColor)
                                        .lineLimit(1)
                                    Spacer()
                                }
                                .padding(.horizontal, 12)
                                .padding(.vertical, 5)
                                .background(idx.isMultiple(of: 2) ? p.canvas.swiftUIColor : p.zebra.swiftUIColor)
                            }
                        }
                    }
                }
                .background(p.canvas.swiftUIColor)

                // Remote Pane
                VStack(alignment: .leading, spacing: 0) {
                    HStack {
                        Image(systemName: "server.rack")
                            .font(.system(size: 11))
                            .foregroundStyle(p.brandEmerald.swiftUIColor)
                        Text("Remote · \(remotePath)")
                            .font(.system(size: 11, weight: .semibold, design: .monospaced))
                            .foregroundStyle(p.brandEmerald.swiftUIColor)
                            .lineLimit(1)
                        Spacer()
                    }
                    .padding(.horizontal, 12)
                    .padding(.vertical, 8)
                    .background(p.panel.swiftUIColor)
                    .overlay(Rectangle().frame(height: 1).foregroundStyle(p.border.swiftUIColor), alignment: .bottom)

                    if remoteEntries.isEmpty {
                        tbEmptyState(
                            icon: "folder.badge.gearshape",
                            title: "No remote directory loaded",
                            message: sshHosts.isEmpty
                                ? "Add an SSH host first to browse and transfer files over SFTP."
                                : "Pick an SSH host above and click List Remote to browse files.",
                            palette: p
                        )
                    } else {
                        ScrollView {
                            LazyVStack(spacing: 1) {
                                ForEach(Array(remoteEntries.enumerated()), id: \.element.id) { idx, entry in
                                    HStack(spacing: 8) {
                                        Image(systemName: entry.isDir ? "folder.fill" : "doc")
                                            .font(.system(size: 11.5))
                                            .foregroundStyle(entry.isDir ? p.brandEmerald.swiftUIColor : p.muted.swiftUIColor)
                                        Text(entry.name)
                                            .font(.system(size: 12, design: .monospaced))
                                            .foregroundStyle(p.text.swiftUIColor)
                                        Spacer()
                                        Text(entry.mode)
                                            .font(.system(size: 10.5, design: .monospaced))
                                            .foregroundStyle(p.muted.swiftUIColor)
                                        Text("\(entry.size) B")
                                            .font(.system(size: 10.5, design: .monospaced))
                                            .foregroundStyle(p.muted.swiftUIColor)
                                            .frame(width: 72, alignment: .trailing)
                                        if !entry.isDir {
                                            Button {
                                                removeRemote(entry)
                                            } label: {
                                                Image(systemName: "trash")
                                                    .font(.system(size: 10.5))
                                                    .foregroundStyle(EnvironmentTier.production.accentHex.swiftUIColor)
                                            }
                                            .buttonStyle(.plain)
                                            .focusEffectDisabled()
                                            .help("Delete Remote File")
                                        }
                                    }
                                    .padding(.horizontal, 12)
                                    .padding(.vertical, 5)
                                    .background(idx.isMultiple(of: 2) ? p.canvas.swiftUIColor : p.zebra.swiftUIColor)
                                    .contentShape(Rectangle())
                                    .onTapGesture(count: 2) {
                                        if entry.isDir {
                                            remotePath = entry.path
                                            loadRemote()
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                .background(p.canvas.swiftUIColor)
            }
        }
        .onAppear {
            selectedHostId = initialHostId ?? sshHosts.first?.id ?? ""
            loadLocal()
        }
    }

    private func loadLocal() {
        let items = (try? FileManager.default.contentsOfDirectory(atPath: localPath)) ?? []
        localEntries = items.filter { !$0.hasPrefix(".") }.sorted()
    }

    private func loadRemote() {
        guard let host = state.hosts.first(where: { $0.id == selectedHostId }) else { return }
        let pw = state.hostPassword(for: host.id)
        let path = remotePath
        loading = true
        Task {
            let res = await Task.detached(priority: .userInitiated) {
                NativeSFTP.listDir(host: host.address, port: host.port == 0 ? 22 : host.port, username: host.username.isEmpty ? NSUserName() : host.username, password: pw, remotePath: path)
            }.value
            loading = false
            switch res {
            case let .success(items):
                remoteEntries = items
                statusText = "\(items.count) remote item(s)"
            case let .failure(err):
                statusText = err.localizedDescription
            }
        }
    }

    private func createRemoteDir() {
        guard let host = state.hosts.first(where: { $0.id == selectedHostId }) else { return }
        let target = remotePath.hasSuffix("/") ? "\(remotePath)\(newFolderName)" : "\(remotePath)/\(newFolderName)"
        let pw = state.hostPassword(for: host.id)
        let pem = state.hostKeyPem(for: host.id)
        Task {
            let res = await Task.detached(priority: .userInitiated) {
                NativeSFTP.mkdir(host: host.address, port: host.port == 0 ? 22 : host.port, username: host.username.isEmpty ? NSUserName() : host.username, password: pw, keyPem: pem, remotePath: target)
            }.value
            switch res {
            case .success:
                newFolderName = ""
                loadRemote()
            case let .failure(err):
                statusText = err.localizedDescription
            }
        }
    }

    private func removeRemote(_ entry: SftpEntryItem) {
        guard let host = state.hosts.first(where: { $0.id == selectedHostId }) else { return }
        let pw = state.hostPassword(for: host.id)
        let pem = state.hostKeyPem(for: host.id)
        Task {
            let res = await Task.detached(priority: .userInitiated) {
                NativeSFTP.remove(host: host.address, port: host.port == 0 ? 22 : host.port, username: host.username.isEmpty ? NSUserName() : host.username, password: pw, keyPem: pem, remotePath: entry.path)
            }.value
            if case let .failure(err) = res { statusText = err.localizedDescription }
            else { loadRemote() }
        }
    }
}

struct PortForwardingPanel: View {
    @Bindable var state: TermBaseAppState
    @State private var label = ""
    @State private var hostId = ""
    @State private var direction: TunnelDirectionKind = .local
    @State private var bindPort = "5432"
    @State private var targetHost = "127.0.0.1"
    @State private var targetPort = "5432"

    var body: some View {
        let p = state.palette
        let sshHosts = state.hosts.filter { $0.protocolKind == .ssh }
        VStack(spacing: 0) {
            HStack(spacing: 8) {
                tbInputField("Rule label", text: $label, width: 140, palette: p)
                let bastionLabel = sshHosts.first(where: { $0.id == hostId })?.label ?? "Bastion…"
                TBSelectMenu(title: bastionLabel, icon: "server.rack", palette: p, width: 150) {
                    Button("Bastion…") { hostId = "" }
                    ForEach(sshHosts) { h in Button(h.label) { hostId = h.id } }
                }
                TBSelectMenu(title: direction.rawValue, icon: "arrow.left.arrow.right", palette: p, width: 132) {
                    ForEach(TunnelDirectionKind.allCases, id: \.self) { d in Button(d.rawValue) { direction = d } }
                }
                tbInputField("Bind", text: $bindPort, width: 68, mono: true, palette: p)
                if direction != .dynamicSocks5 {
                    tbInputField("Target host", text: $targetHost, width: 130, mono: true, palette: p)
                    tbInputField("Port", text: $targetPort, width: 68, mono: true, palette: p)
                }
                TBAccentIconButton(
                    systemImage: "plus",
                    tooltip: "Add Port Forwarding Rule",
                    accent: p.brandEmerald.swiftUIColor,
                    width: 30,
                    height: 28,
                    iconSize: 12
                ) {
                    guard !label.isEmpty, !hostId.isEmpty, let bp = UInt16(bindPort) else { return }
                    let env = state.hosts.first(where: { $0.id == hostId })?.environment ?? .default
                    state.addTunnel(PortForwardRule(hostId: hostId, label: label, direction: direction, bindPort: bp, targetHost: targetHost, targetPort: UInt16(targetPort) ?? 0, environment: env))
                    label = ""
                }
                Spacer()
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 10)
            .background(p.toolbar.swiftUIColor)
            .overlay(Rectangle().frame(height: 1).foregroundStyle(p.border.swiftUIColor), alignment: .bottom)

            if state.tunnels.isEmpty {
                tbEmptyState(
                    icon: "point.3.connected.trianglepath.dotted",
                    title: "No port forwarding rules yet",
                    message: "Create a Local (-L), Remote (-R), or Dynamic SOCKS5 (-D) tunnel above to forward private services securely over SSH.",
                    palette: p
                )
            } else {
                ScrollView {
                    LazyVStack(spacing: 8) {
                        ForEach(state.tunnels) { rule in
                            HStack(spacing: 12) {
                                Circle()
                                    .fill(rule.active ? p.brandEmerald.swiftUIColor : p.subtle.swiftUIColor)
                                    .frame(width: 8, height: 8)
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(rule.label)
                                        .font(.system(size: 13, weight: .semibold))
                                        .foregroundStyle(p.text.swiftUIColor)
                                    Text("\(rule.direction.rawValue) · \(rule.bindEndpoint) → \(rule.targetEndpoint)")
                                        .font(.system(size: 11.5, design: .monospaced))
                                        .foregroundStyle(p.muted.swiftUIColor)
                                    if let err = rule.lastError {
                                        Text(err)
                                            .font(.system(size: 10.5))
                                            .foregroundStyle(EnvironmentTier.production.accentHex.swiftUIColor)
                                    }
                                }
                                Spacer()
                                Text("RX \(rule.bytesRx)B · TX \(rule.bytesTx)B · \(rule.activeConnections) conn")
                                    .font(.system(size: 10.5, design: .monospaced))
                                    .foregroundStyle(p.muted.swiftUIColor)
                                if rule.active {
                                    TBChromeIconButton(
                                        systemImage: "stop.fill",
                                        tooltip: "Stop Tunnel",
                                        palette: p,
                                        width: 28,
                                        height: 26,
                                        iconSize: 10.5
                                    ) {
                                        state.toggleTunnel(id: rule.id)
                                    }
                                } else {
                                    TBAccentIconButton(
                                        systemImage: "play.fill",
                                        tooltip: "Start Tunnel",
                                        accent: p.brandEmerald.swiftUIColor,
                                        width: 28,
                                        height: 26,
                                        iconSize: 10.5
                                    ) {
                                        state.toggleTunnel(id: rule.id)
                                    }
                                }
                                TBChromeIconButton(
                                    systemImage: "trash",
                                    tooltip: "Delete Tunnel Rule",
                                    palette: p,
                                    accent: EnvironmentTier.production.accentHex.swiftUIColor,
                                    width: 28,
                                    height: 26,
                                    iconSize: 11
                                ) {
                                    state.deleteTunnel(id: rule.id)
                                }
                            }
                            .padding(.horizontal, 14)
                            .padding(.vertical, 10)
                            .background(p.panel.swiftUIColor)
                            .overlay(RoundedRectangle(cornerRadius: 8).stroke(p.border.swiftUIColor, lineWidth: 1))
                            .clipShape(RoundedRectangle(cornerRadius: 8))
                        }
                    }
                    .padding(14)
                }
            }
        }
        .background(p.canvas.swiftUIColor)
        .onAppear { if hostId.isEmpty { hostId = sshHosts.first?.id ?? "" } }
        .task {
            while !Task.isCancelled {
                state.refreshTunnelStats()
                try? await Task.sleep(for: .seconds(1))
            }
        }
    }
}

struct KeychainPanel: View {
    @Bindable var state: TermBaseAppState
    @State private var label = ""
    @State private var kind = "ed25519"
    @State private var username = ""
    @State private var secret = ""

    var body: some View {
        let p = state.palette
        VStack(spacing: 0) {
            HStack(spacing: 8) {
                tbInputField("Identity label", text: $label, width: 170, palette: p)
                let kindTitle = kind == "ed25519" ? "Ed25519" : (kind == "rsa" ? "RSA" : "Password")
                TBSelectMenu(title: kindTitle, icon: "key", palette: p, width: 116) {
                    Button("Ed25519") { kind = "ed25519" }
                    Button("RSA") { kind = "rsa" }
                    Button("Password") { kind = "password" }
                }
                tbInputField("Default user", text: $username, width: 120, mono: true, palette: p)
                SecureField("Secret / PEM (TermBase AES-256-GCM Vault)", text: $secret)
                    .textFieldStyle(.plain)
                    .font(.system(size: 12))
                    .padding(.horizontal, 8)
                    .frame(height: 28)
                    .background(p.canvas.swiftUIColor)
                    .overlay(RoundedRectangle(cornerRadius: 6).stroke(p.border.swiftUIColor, lineWidth: 1))
                    .clipShape(RoundedRectangle(cornerRadius: 6))
                TBAccentIconButton(
                    systemImage: "plus",
                    tooltip: "Save Reusable Identity",
                    accent: p.brandEmerald.swiftUIColor,
                    width: 30,
                    height: 28,
                    iconSize: 12
                ) {
                    guard !label.isEmpty else { return }
                    state.addKeychainEntry(KeychainEntry(label: label, kind: kind, defaultUsername: username), secret: secret)
                    label = ""; username = ""; secret = ""
                }
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 10)
            .background(p.toolbar.swiftUIColor)
            .overlay(Rectangle().frame(height: 1).foregroundStyle(p.border.swiftUIColor), alignment: .bottom)

            if state.keychainItems.isEmpty {
                tbEmptyState(
                    icon: "key.fill",
                    title: "No reusable Keychain identities yet",
                    message: "Create reusable SSH keys and passwords encrypted inside TermBase's own AES-256-GCM vault (zero Apple Keychain dependency) and assign them to any number of hosts.",
                    palette: p
                )
                .contentShape(Rectangle())
                .contextMenu {
                    Button("New Password Identity") { kind = "password" }
                    Button("New Ed25519 SSH Key") { kind = "ed25519" }
                    Button("New RSA SSH Key") { kind = "rsa" }
                }
            } else {
                ScrollView {
                    LazyVStack(spacing: 8) {
                        ForEach(state.keychainItems) { item in
                            HStack(spacing: 12) {
                                ZStack {
                                    RoundedRectangle(cornerRadius: 7)
                                        .fill(p.brandEmerald.swiftUIColor.opacity(0.14))
                                        .frame(width: 30, height: 30)
                                    Image(systemName: "key.fill")
                                        .font(.system(size: 12))
                                        .foregroundStyle(p.brandEmerald.swiftUIColor)
                                }
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(item.label).font(.system(size: 13, weight: .semibold))
                                    Text("\(item.kind.uppercased()) · \(item.defaultUsername.isEmpty ? "any user" : item.defaultUsername) · AES-256-GCM")
                                        .font(.system(size: 11.5, design: .monospaced))
                                        .foregroundStyle(p.muted.swiftUIColor)
                                }
                                Spacer()
                                TBChromeIconButton(
                                    systemImage: "doc.on.doc",
                                    tooltip: "Duplicate Identity",
                                    palette: p,
                                    width: 28,
                                    height: 26,
                                    iconSize: 11
                                ) {
                                    state.duplicateKeychainEntry(id: item.id)
                                }
                                TBChromeIconButton(
                                    systemImage: "trash",
                                    tooltip: "Delete Identity",
                                    palette: p,
                                    accent: EnvironmentTier.production.accentHex.swiftUIColor,
                                    width: 28,
                                    height: 26,
                                    iconSize: 11
                                ) {
                                    state.deleteKeychainEntry(id: item.id)
                                }
                            }
                            .padding(.horizontal, 14)
                            .padding(.vertical, 10)
                            .background(p.panel.swiftUIColor)
                            .overlay(RoundedRectangle(cornerRadius: 8).stroke(p.border.swiftUIColor, lineWidth: 1))
                            .clipShape(RoundedRectangle(cornerRadius: 8))
                            .contextMenu {
                                Button("Duplicate Identity") { state.duplicateKeychainEntry(id: item.id) }
                                Divider()
                                Button("Delete Identity", role: .destructive) { state.deleteKeychainEntry(id: item.id) }
                            }
                        }
                    }
                    .padding(14)
                    .frame(maxWidth: .infinity, minHeight: 420, alignment: .top)
                }
                .contentShape(Rectangle())
                .contextMenu {
                    Button("New Password Identity") { kind = "password" }
                    Button("New Ed25519 SSH Key") { kind = "ed25519" }
                    Button("New RSA SSH Key") { kind = "rsa" }
                }
            }
        }
        .background(p.canvas.swiftUIColor)
    }
}

struct SnippetsPanel: View {
    @Bindable var state: TermBaseAppState
    @State private var name = ""
    @State private var bodyText = ""

    var body: some View {
        let p = state.palette
        VStack(spacing: 0) {
            HStack(spacing: 8) {
                tbInputField("Snippet name", text: $name, width: 180, palette: p)
                tbInputField("Command template…", text: $bodyText, mono: true, palette: p)
                TBAccentIconButton(
                    systemImage: "plus",
                    tooltip: "Save Command Snippet",
                    accent: p.brandEmerald.swiftUIColor,
                    width: 30,
                    height: 28,
                    iconSize: 12
                ) {
                    guard !name.isEmpty, !bodyText.isEmpty else { return }
                    state.addSnippet(SnippetItem(name: name, body: bodyText))
                    name = ""; bodyText = ""
                }
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 10)
            .background(p.toolbar.swiftUIColor)
            .overlay(Rectangle().frame(height: 1).foregroundStyle(p.border.swiftUIColor), alignment: .bottom)

            if state.snippets.isEmpty {
                tbEmptyState(
                    icon: "text.insert",
                    title: "No command snippets yet",
                    message: "Save reusable shell commands above to run across single terminals or MultiExec split-pane broadcasts.",
                    palette: p
                )
            } else {
                ScrollView {
                    LazyVStack(spacing: 8) {
                        ForEach(state.snippets) { s in
                            HStack(spacing: 12) {
                                VStack(alignment: .leading, spacing: 3) {
                                    Text(s.name).font(.system(size: 13, weight: .semibold))
                                    Text(s.body)
                                        .font(.system(size: 11.5, design: .monospaced))
                                        .foregroundStyle(p.muted.swiftUIColor)
                                }
                                Spacer()
                                TBChromeIconButton(
                                    systemImage: "trash",
                                    tooltip: "Delete Snippet",
                                    palette: p,
                                    accent: EnvironmentTier.production.accentHex.swiftUIColor,
                                    width: 28,
                                    height: 26,
                                    iconSize: 11
                                ) {
                                    state.deleteSnippet(id: s.id)
                                }
                            }
                            .padding(.horizontal, 14)
                            .padding(.vertical, 10)
                            .background(p.panel.swiftUIColor)
                            .overlay(RoundedRectangle(cornerRadius: 8).stroke(p.border.swiftUIColor, lineWidth: 1))
                            .clipShape(RoundedRectangle(cornerRadius: 8))
                        }
                    }
                    .padding(14)
                }
            }
        }
        .background(p.canvas.swiftUIColor)
    }
}

struct WorkspacesPanel: View {
    @Bindable var state: TermBaseAppState
    @State private var name = ""
    @State private var primaryId = ""
    @State private var secondaryId = ""

    var body: some View {
        let p = state.palette
        VStack(spacing: 0) {
            HStack(spacing: 8) {
                tbInputField("Workspace name", text: $name, width: 180, palette: p)
                let primaryTitle = state.hosts.first(where: { $0.id == primaryId })?.label ?? "Primary host…"
                let secondaryTitle = state.hosts.first(where: { $0.id == secondaryId })?.label ?? "Single Pane"
                TBSelectMenu(title: primaryTitle, icon: "rectangle.lefthalf.filled", palette: p, width: 170) {
                    ForEach(state.hosts) { h in Button(h.label) { primaryId = h.id } }
                }
                TBSelectMenu(title: secondaryTitle, icon: "rectangle.righthalf.filled", palette: p, width: 170) {
                    Button("Single Pane") { secondaryId = "" }
                    ForEach(state.hosts) { h in Button(h.label) { secondaryId = h.id } }
                }
                TBAccentIconButton(
                    systemImage: "plus",
                    tooltip: "Save Split Workspace Layout",
                    accent: p.brandEmerald.swiftUIColor,
                    width: 30,
                    height: 28,
                    iconSize: 12
                ) {
                    guard !name.isEmpty, !primaryId.isEmpty else { return }
                    let ids = secondaryId.isEmpty ? [primaryId] : [primaryId, secondaryId]
                    state.addWorkspace(SavedWorkspace(name: name, hostIds: ids))
                    name = ""
                }
                Spacer()
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 10)
            .background(p.toolbar.swiftUIColor)
            .overlay(Rectangle().frame(height: 1).foregroundStyle(p.border.swiftUIColor), alignment: .bottom)

            if state.workspaces.isEmpty {
                tbEmptyState(
                    icon: "rectangle.split.2x2",
                    title: "No saved workspaces yet",
                    message: "Pair two hosts into a reusable split-pane workspace and launch them together in one click.",
                    palette: p
                )
            } else {
                ScrollView {
                    LazyVStack(spacing: 8) {
                        ForEach(state.workspaces) { ws in
                            HStack(spacing: 12) {
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(ws.name).font(.system(size: 13, weight: .semibold))
                                    Text("\(ws.hostIds.count) pane(s)")
                                        .font(.system(size: 11, design: .monospaced))
                                        .foregroundStyle(p.muted.swiftUIColor)
                                }
                                Spacer()
                                TBAccentIconButton(
                                    systemImage: "play.fill",
                                    tooltip: "Launch Workspace (\(ws.name))",
                                    accent: p.brandEmerald.swiftUIColor,
                                    width: 28,
                                    height: 26,
                                    iconSize: 10.5
                                ) {
                                    state.openWorkspace(ws)
                                }
                                TBChromeIconButton(
                                    systemImage: "trash",
                                    tooltip: "Delete Workspace",
                                    palette: p,
                                    accent: EnvironmentTier.production.accentHex.swiftUIColor,
                                    width: 28,
                                    height: 26,
                                    iconSize: 11
                                ) {
                                    state.deleteWorkspace(id: ws.id)
                                }
                            }
                            .padding(.horizontal, 14)
                            .padding(.vertical, 10)
                            .background(p.panel.swiftUIColor)
                            .overlay(RoundedRectangle(cornerRadius: 8).stroke(p.border.swiftUIColor, lineWidth: 1))
                            .clipShape(RoundedRectangle(cornerRadius: 8))
                        }
                    }
                    .padding(14)
                }
            }
        }
        .background(p.canvas.swiftUIColor)
        .onAppear { if primaryId.isEmpty { primaryId = state.hosts.first?.id ?? "" } }
    }
}

struct KnownHostsPanel: View {
    @Bindable var state: TermBaseAppState

    var body: some View {
        let p = state.palette
        VStack(spacing: 0) {
            HStack {
                Text("Verified SSH Host Fingerprints")
                    .font(.system(size: 12.5, weight: .semibold))
                Spacer()
                TBChromeIconButton(
                    systemImage: "arrow.clockwise",
                    tooltip: "Refresh Verified Host Keys",
                    palette: p,
                    width: 28,
                    height: 26,
                    iconSize: 11.5
                ) {
                    state.loadKnownHosts()
                }
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 10)
            .background(p.toolbar.swiftUIColor)
            .overlay(Rectangle().frame(height: 1).foregroundStyle(p.border.swiftUIColor), alignment: .bottom)

            if state.knownHosts.isEmpty {
                tbEmptyState(
                    icon: "checkmark.shield",
                    title: "No pinned SSH host keys yet",
                    message: "Host SHA-256 fingerprints are pinned automatically under ~/.config/termbase/known_hosts.json on your first SSH connection.",
                    palette: p
                )
            } else {
                ScrollView {
                    LazyVStack(spacing: 8) {
                        ForEach(state.knownHosts) { item in
                            HStack(spacing: 12) {
                                VStack(alignment: .leading, spacing: 2) {
                                    Text("\(item.host):\(item.port)")
                                        .font(.system(size: 13, weight: .semibold, design: .monospaced))
                                    Text(item.fingerprint)
                                        .font(.system(size: 11, design: .monospaced))
                                        .foregroundStyle(p.muted.swiftUIColor)
                                }
                                Spacer()
                                TBChromeIconButton(
                                    systemImage: "trash",
                                    tooltip: "Forget Pinned Host Fingerprint",
                                    palette: p,
                                    accent: EnvironmentTier.production.accentHex.swiftUIColor,
                                    width: 28,
                                    height: 26,
                                    iconSize: 11
                                ) {
                                    state.removeKnownHost(item)
                                }
                            }
                            .padding(.horizontal, 14)
                            .padding(.vertical, 10)
                            .background(p.panel.swiftUIColor)
                            .overlay(RoundedRectangle(cornerRadius: 8).stroke(p.border.swiftUIColor, lineWidth: 1))
                            .clipShape(RoundedRectangle(cornerRadius: 8))
                        }
                    }
                    .padding(14)
                }
            }
        }
        .background(p.canvas.swiftUIColor)
    }
}

struct OrgsAndTeamsPanel: View {
    @Bindable var state: TermBaseAppState

    var body: some View {
        let p = state.palette
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Organizations & Nested Team Vaults")
                        .font(.system(size: 15, weight: .semibold))
                    Text("Share end-to-end encrypted vaults with role-based access across teams.")
                        .font(.system(size: 11.5))
                        .foregroundStyle(p.muted.swiftUIColor)
                }
                Spacer()
                if !state.isSignedIn {
                    TBAccentIconButton(
                        systemImage: "person.badge.key",
                        tooltip: "Sign In to TermBase Cloud",
                        accent: p.brandEmerald.swiftUIColor,
                        width: 30,
                        height: 28,
                        iconSize: 12
                    ) {
                        state.accountModalVisible = true
                    }
                } else {
                    TBChromeIconButton(
                        systemImage: "arrow.clockwise",
                        tooltip: "Refresh Organizations & Teams",
                        palette: p,
                        width: 28,
                        height: 26,
                        iconSize: 11.5
                    ) {
                        state.refreshCloudAccount()
                    }
                }
            }

            if !state.isSignedIn {
                tbEmptyState(
                    icon: "person.3.fill",
                    title: "Sign in to unlock Organization & Team Vaults",
                    message: "Use the Sign In / Sign Up panel at the bottom of the sidebar to connect with Google or Email/Password.",
                    palette: p
                )
            } else {
                if !state.incomingInvitations.isEmpty {
                    VStack(alignment: .leading, spacing: 6) {
                        Text("Incoming Invitations")
                            .font(.system(size: 11.5, weight: .semibold))
                            .foregroundStyle(p.muted.swiftUIColor)
                        ForEach(state.incomingInvitations) { inv in
                            HStack {
                                VStack(alignment: .leading, spacing: 2) {
                                    Text("\(inv.targetName) (\(inv.kind.uppercased()) · \(inv.role))")
                                        .font(.system(size: 13, weight: .semibold))
                                    Text(inv.email)
                                        .font(.system(size: 11, design: .monospaced))
                                        .foregroundStyle(p.muted.swiftUIColor)
                                }
                                Spacer()
                                Button("Decline") { state.declineInvitation(inv) }
                                    .buttonStyle(TBOutlineButtonStyle(palette: p))
                                Button("Accept") { state.acceptInvitation(inv) }
                                    .buttonStyle(TBPrimaryEmeraldButtonStyle())
                            }
                            .padding(12)
                            .background(p.panel.swiftUIColor)
                            .overlay(RoundedRectangle(cornerRadius: 8).stroke(p.brandEmerald.swiftUIColor.opacity(0.4), lineWidth: 1))
                            .clipShape(RoundedRectangle(cornerRadius: 8))
                        }
                    }
                }

                HStack(alignment: .top, spacing: 14) {
                    VStack(alignment: .leading, spacing: 6) {
                        Text("Organizations")
                            .font(.system(size: 11.5, weight: .semibold))
                            .foregroundStyle(p.muted.swiftUIColor)
                        ForEach(state.orgs) { org in
                            Button {
                                state.selectOrg(org.id)
                            } label: {
                                HStack {
                                    Text(org.name).font(.system(size: 13, weight: state.selectedOrgId == org.id ? .semibold : .regular))
                                    Spacer()
                                    Text(org.role.uppercased()).font(.system(size: 10, weight: .bold)).foregroundStyle(p.brandEmerald.swiftUIColor)
                                }
                                .padding(10)
                                .background(state.selectedOrgId == org.id ? p.activeTab.swiftUIColor : p.panel.swiftUIColor)
                                .overlay(RoundedRectangle(cornerRadius: 8).stroke(p.border.swiftUIColor, lineWidth: 1))
                                .clipShape(RoundedRectangle(cornerRadius: 8))
                            }
                            .buttonStyle(.plain)
                            .focusEffectDisabled()
                        }
                        if state.orgs.isEmpty {
                            Text("No organizations yet.")
                                .font(.system(size: 12))
                                .foregroundStyle(p.muted.swiftUIColor)
                        }
                    }
                    .frame(width: 250)

                    VStack(alignment: .leading, spacing: 6) {
                        Text("Nested Teams")
                            .font(.system(size: 11.5, weight: .semibold))
                            .foregroundStyle(p.muted.swiftUIColor)
                        ForEach(flattenedTeams(state.orgTeams), id: \.team.id) { item in
                            HStack(spacing: 6) {
                                Image(systemName: "person.3")
                                    .font(.system(size: 11))
                                    .foregroundStyle(p.brandEmerald.swiftUIColor)
                                    .padding(.leading, CGFloat(item.depth * 18))
                                Text(item.team.name)
                                    .font(.system(size: 12.5))
                                Spacer()
                            }
                            .padding(.vertical, 8)
                            .padding(.horizontal, 10)
                            .background(p.panel.swiftUIColor)
                            .overlay(RoundedRectangle(cornerRadius: 8).stroke(p.border.swiftUIColor, lineWidth: 1))
                            .clipShape(RoundedRectangle(cornerRadius: 8))
                        }
                        if state.orgTeams.isEmpty {
                            Text("No teams in this organization yet.")
                                .font(.system(size: 12))
                                .foregroundStyle(p.muted.swiftUIColor)
                        }
                    }
                    Spacer()
                }
            }
            Spacer()
        }
        .padding(16)
        .background(p.canvas.swiftUIColor)
    }

    private func flattenedTeams(_ teams: [CloudTeamSummary]) -> [(team: CloudTeamSummary, depth: Int)] {
        var result: [(team: CloudTeamSummary, depth: Int)] = []
        func visit(parent: String?, depth: Int) {
            for t in teams where t.parentTeamId == parent {
                result.append((t, depth))
                visit(parent: t.id, depth: depth + 1)
            }
        }
        visit(parent: nil, depth: 0)
        return result
    }
}

// MARK: - Shared Helpers

private struct AnyButtonStyle: ButtonStyle {
    private let builder: (Configuration) -> AnyView
    init<S: ButtonStyle>(_ style: S) {
        self.builder = { AnyView(style.makeBody(configuration: $0)) }
    }
    func makeBody(configuration: Configuration) -> some View {
        builder(configuration)
    }
}

@MainActor
private func tbInputField(_ placeholder: String, text: Binding<String>, width: CGFloat? = nil, mono: Bool = false, palette: TermBasePalette) -> some View {
    TextField(placeholder, text: text)
        .textFieldStyle(.plain)
        .font(mono ? .system(size: 12, design: .monospaced) : .system(size: 12))
        .padding(.horizontal, 8)
        .frame(height: 28)
        .frame(width: width)
        .background(palette.canvas.swiftUIColor)
        .overlay(RoundedRectangle(cornerRadius: 6).stroke(palette.border.swiftUIColor, lineWidth: 1))
        .clipShape(RoundedRectangle(cornerRadius: 6))
}

@MainActor
private func tbEmptyState(icon: String, title: String, message: String, palette: TermBasePalette) -> some View {
    VStack(spacing: 10) {
        Spacer()
        Image(systemName: icon)
            .font(.system(size: 28))
            .foregroundStyle(palette.subtle.swiftUIColor)
        Text(title)
            .font(.system(size: 14, weight: .semibold))
            .foregroundStyle(palette.text.swiftUIColor)
        Text(message)
            .font(.system(size: 12))
            .foregroundStyle(palette.muted.swiftUIColor)
            .multilineTextAlignment(.center)
            .frame(maxWidth: 400)
        Spacer()
    }
    .frame(maxWidth: .infinity, maxHeight: .infinity)
    .padding(24)
}
#endif
