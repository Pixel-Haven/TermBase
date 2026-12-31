#if os(macOS)
import AppKit
import Foundation
import SwiftUI
import TermBaseKit

// MARK: - 1. SFTP Dual-Pane Browser (Password + Key Auth, Local Navigation, Clear Feedback)

struct SftpBrowserPanel: View {
    @Bindable var state: TermBaseAppState
    let initialHostId: String?

    @State private var selectedHostId: String = ""
    @State private var localPath: String = NSHomeDirectory()
    @State private var remotePath: String = "."
    @State private var localEntries: [(name: String, isDir: Bool)] = []
    @State private var remoteEntries: [SftpEntryItem] = []
    @State private var statusText: String = "Select an SSH host and click Connect"
    @State private var statusIsError: Bool = false
    @State private var loading: Bool = false
    @State private var newFolderName: String = ""

    var body: some View {
        let p = state.palette
        let sshHosts = state.hosts.filter { $0.protocolKind == .ssh }
        VStack(spacing: 0) {
            HStack(spacing: 8) {
                let selectedHostTitle = sshHosts.first(where: { $0.id == selectedHostId }).map { "\($0.label) (\($0.address))" } ?? (sshHosts.isEmpty ? "No SSH hosts…" : "Choose SSH host…")
                TBSelectMenu(title: selectedHostTitle, icon: "server.rack", palette: p, width: 230) {
                    if sshHosts.isEmpty {
                        Button("Create New SSH Host…") {
                            state.editingHost = nil
                            state.newHostSheetVisible = true
                        }
                    } else {
                        ForEach(sshHosts) { h in
                            Button("\(h.label) (\(h.address))") { selectedHostId = h.id }
                        }
                    }
                }

                TextField("Remote path", text: $remotePath)
                    .textFieldStyle(.plain)
                    .font(.system(size: 12, design: .monospaced))
                    .padding(.horizontal, 8)
                    .frame(width: 170, height: 28)
                    .background(p.canvas.swiftUIColor)
                    .overlay(RoundedRectangle(cornerRadius: 6).stroke(p.border.swiftUIColor, lineWidth: 1))
                    .clipShape(RoundedRectangle(cornerRadius: 6))
                    .onSubmit { loadRemote() }

                TBAccentIconButton(
                    systemImage: loading ? "hourglass" : "play.fill",
                    tooltip: loading ? "Connecting & Listing Remote Directory…" : "Connect & List Remote Directory",
                    accent: p.brandEmerald.swiftUIColor,
                    width: 30,
                    height: 28,
                    iconSize: 11
                ) {
                    loadRemote()
                }
                .disabled(loading)

                TextField("New remote folder", text: $newFolderName)
                    .textFieldStyle(.plain)
                    .font(.system(size: 12))
                    .padding(.horizontal, 8)
                    .frame(width: 130, height: 28)
                    .background(p.canvas.swiftUIColor)
                    .overlay(RoundedRectangle(cornerRadius: 6).stroke(p.border.swiftUIColor, lineWidth: 1))
                    .clipShape(RoundedRectangle(cornerRadius: 6))
                    .onSubmit { createRemoteDir() }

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

                Spacer()
                Text(statusText)
                    .font(.system(size: 11))
                    .foregroundStyle(statusIsError ? EnvironmentTier.production.accentHex.swiftUIColor : p.muted.swiftUIColor)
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
                        TBChromeIconButton(
                            systemImage: "arrow.up",
                            tooltip: "Parent Local Folder",
                            palette: p,
                            width: 24,
                            height: 22,
                            iconSize: 10
                        ) {
                            localPath = URL(fileURLWithPath: localPath).deletingLastPathComponent().path
                            loadLocal()
                        }
                    }
                    .padding(.horizontal, 12)
                    .padding(.vertical, 8)
                    .background(p.panel.swiftUIColor)
                    .overlay(Rectangle().frame(height: 1).foregroundStyle(p.border.swiftUIColor), alignment: .bottom)

                    ScrollView {
                        LazyVStack(spacing: 1) {
                            ForEach(Array(localEntries.enumerated()), id: \.offset) { idx, entry in
                                HStack(spacing: 8) {
                                    Image(systemName: entry.isDir ? "folder.fill" : "doc")
                                        .font(.system(size: 11))
                                        .foregroundStyle(entry.isDir ? p.brandEmerald.swiftUIColor : p.muted.swiftUIColor)
                                    Text(entry.name)
                                        .font(.system(size: 12, design: .monospaced))
                                        .foregroundStyle(p.text.swiftUIColor)
                                        .lineLimit(1)
                                    Spacer()
                                    if !entry.isDir {
                                        TBChromeIconButton(
                                            systemImage: "arrow.up.circle",
                                            tooltip: "Upload to Remote Folder",
                                            palette: p,
                                            accent: p.brandEmerald.swiftUIColor,
                                            width: 24,
                                            height: 22,
                                            iconSize: 10
                                        ) {
                                            uploadLocalFile(entry.name)
                                        }
                                    }
                                }
                                .padding(.horizontal, 12)
                                .padding(.vertical, 5)
                                .background(idx.isMultiple(of: 2) ? p.canvas.swiftUIColor : p.zebra.swiftUIColor)
                                .contentShape(Rectangle())
                                .onTapGesture(count: 2) {
                                    if entry.isDir {
                                        localPath = URL(fileURLWithPath: localPath).appendingPathComponent(entry.name).path
                                        loadLocal()
                                    }
                                }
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
                        if remotePath != "." && remotePath != "/" {
                            TBChromeIconButton(
                                systemImage: "arrow.up",
                                tooltip: "Parent Remote Folder",
                                palette: p,
                                width: 24,
                                height: 22,
                                iconSize: 10
                            ) {
                                remotePath = URL(fileURLWithPath: remotePath).deletingLastPathComponent().path
                                loadRemote()
                            }
                        }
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
                                : "Pick an SSH host above and click Connect to browse files.",
                            palette: p,
                            primaryActionTitle: sshHosts.isEmpty ? "New SSH Host" : "Connect SFTP"
                        ) {
                            if sshHosts.isEmpty {
                                state.editingHost = nil
                                state.newHostSheetVisible = true
                            } else {
                                loadRemote()
                            }
                        }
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
                                            TBChromeIconButton(
                                                systemImage: "arrow.down.circle",
                                                tooltip: "Download to Local Folder",
                                                palette: p,
                                                accent: p.brandEmerald.swiftUIColor,
                                                width: 24,
                                                height: 22,
                                                iconSize: 10
                                            ) {
                                                downloadRemoteFile(entry)
                                            }
                                            TBChromeIconButton(
                                                systemImage: "trash",
                                                tooltip: "Delete Remote File",
                                                palette: p,
                                                accent: EnvironmentTier.production.accentHex.swiftUIColor,
                                                width: 24,
                                                height: 22,
                                                iconSize: 10
                                            ) {
                                                removeRemote(entry)
                                            }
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
            if selectedHostId.isEmpty {
                selectedHostId = initialHostId ?? sshHosts.first?.id ?? ""
            }
            loadLocal()
        }
    }

    private func loadLocal() {
        let fm = FileManager.default
        let items = (try? fm.contentsOfDirectory(atPath: localPath)) ?? []
        localEntries = items
            .filter { !$0.hasPrefix(".") }
            .sorted { $0.localizedCaseInsensitiveCompare($1) == .orderedAscending }
            .map { name in
                var isDir: ObjCBool = false
                let full = URL(fileURLWithPath: localPath).appendingPathComponent(name).path
                fm.fileExists(atPath: full, isDirectory: &isDir)
                return (name: name, isDir: isDir.boolValue)
            }
            .sorted { a, b in a.isDir != b.isDir ? a.isDir : a.name.localizedCaseInsensitiveCompare(b.name) == .orderedAscending }
    }

    private func loadRemote() {
        guard let host = state.hosts.first(where: { $0.id == selectedHostId && $0.protocolKind == .ssh }) else {
            statusIsError = true
            statusText = "Choose an SSH host first."
            state.showToast("Select an SSH host before connecting SFTP")
            return
        }
        let pw = state.hostPassword(for: host.id)
        let pem = state.hostKeyPem(for: host.id)
        let path = remotePath.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? "." : remotePath
        loading = true
        statusIsError = false
        statusText = "Connecting to \(host.label)…"
        Task {
            let res = await Task.detached(priority: .userInitiated) {
                NativeSFTP.listDir(
                    host: host.address,
                    port: host.port == 0 ? 22 : host.port,
                    username: host.username.isEmpty ? NSUserName() : host.username,
                    password: pw,
                    keyPem: pem,
                    remotePath: path
                )
            }.value
            loading = false
            switch res {
            case let .success(items):
                remoteEntries = items
                statusIsError = false
                statusText = "\(items.count) remote item(s)"
            case let .failure(err):
                statusIsError = true
                statusText = err.localizedDescription
            }
        }
    }

    private func createRemoteDir() {
        guard let host = state.hosts.first(where: { $0.id == selectedHostId && $0.protocolKind == .ssh }) else {
            statusIsError = true
            statusText = "Select an SSH host first."
            return
        }
        let cleanName = newFolderName.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !cleanName.isEmpty else {
            statusIsError = true
            statusText = "Enter a folder name first."
            return
        }
        let target = remotePath.hasSuffix("/") ? "\(remotePath)\(cleanName)" : "\(remotePath)/\(cleanName)"
        let pw = state.hostPassword(for: host.id)
        let pem = state.hostKeyPem(for: host.id)
        Task {
            let res = await Task.detached(priority: .userInitiated) {
                NativeSFTP.mkdir(host: host.address, port: host.port == 0 ? 22 : host.port, username: host.username.isEmpty ? NSUserName() : host.username, password: pw, keyPem: pem, remotePath: target)
            }.value
            switch res {
            case .success:
                newFolderName = ""
                statusIsError = false
                loadRemote()
            case let .failure(err):
                statusIsError = true
                statusText = err.localizedDescription
            }
        }
    }

    private func uploadLocalFile(_ name: String) {
        guard let host = state.hosts.first(where: { $0.id == selectedHostId && $0.protocolKind == .ssh }) else {
            statusIsError = true
            statusText = "Select an SSH host first."
            return
        }
        let localFile = URL(fileURLWithPath: localPath).appendingPathComponent(name).path
        let baseRemote = remotePath.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? "." : remotePath
        let remoteFile = baseRemote.hasSuffix("/") ? "\(baseRemote)\(name)" : "\(baseRemote)/\(name)"
        let pw = state.hostPassword(for: host.id)
        let pem = state.hostKeyPem(for: host.id)
        loading = true
        statusIsError = false
        statusText = "Uploading \(name)…"
        Task {
            let res = await Task.detached(priority: .userInitiated) {
                NativeSFTP.uploadFile(
                    host: host.address,
                    port: host.port == 0 ? 22 : host.port,
                    username: host.username.isEmpty ? NSUserName() : host.username,
                    password: pw,
                    keyPem: pem,
                    localPath: localFile,
                    remotePath: remoteFile
                )
            }.value
            loading = false
            switch res {
            case let .success(bytes):
                statusIsError = false
                statusText = "Uploaded \(name) (\(bytes) B)"
                state.showToast("Uploaded \(name)")
                loadRemote()
            case let .failure(err):
                statusIsError = true
                statusText = err.localizedDescription
            }
        }
    }

    private func downloadRemoteFile(_ entry: SftpEntryItem) {
        guard let host = state.hosts.first(where: { $0.id == selectedHostId && $0.protocolKind == .ssh }) else {
            statusIsError = true
            statusText = "Select an SSH host first."
            return
        }
        let localFile = URL(fileURLWithPath: localPath).appendingPathComponent(entry.name).path
        let pw = state.hostPassword(for: host.id)
        let pem = state.hostKeyPem(for: host.id)
        loading = true
        statusIsError = false
        statusText = "Downloading \(entry.name)…"
        Task {
            let res = await Task.detached(priority: .userInitiated) {
                NativeSFTP.downloadFile(
                    host: host.address,
                    port: host.port == 0 ? 22 : host.port,
                    username: host.username.isEmpty ? NSUserName() : host.username,
                    password: pw,
                    keyPem: pem,
                    remotePath: entry.path,
                    localPath: localFile
                )
            }.value
            loading = false
            switch res {
            case let .success(bytes):
                statusIsError = false
                statusText = "Downloaded \(entry.name) (\(bytes) B)"
                state.showToast("Downloaded \(entry.name)")
                loadLocal()
            case let .failure(err):
                statusIsError = true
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
            if case let .failure(err) = res {
                statusIsError = true
                statusText = err.localizedDescription
            } else {
                loadRemote()
            }
        }
    }
}

// MARK: - 2. Port Forwarding Panel (Working `+` Modal, Details / Edit / Delete / Start-Stop)

struct PortForwardingPanel: View {
    @Bindable var state: TermBaseAppState
    @State private var query = ""

    private var filtered: [PortForwardRule] {
        let base = state.scopedTunnels
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if q.isEmpty { return base }
        return base.filter {
            $0.label.lowercased().contains(q)
                || $0.bindEndpoint.lowercased().contains(q)
                || $0.targetEndpoint.lowercased().contains(q)
        }
    }

    var body: some View {
        let p = state.palette
        VStack(spacing: 0) {
            HStack(spacing: 8) {
                tbSearchField("Filter port forwarding rules…", text: $query, palette: p)

                TBAccentIconButton(
                    systemImage: "plus",
                    tooltip: "New Port Forwarding Rule",
                    accent: p.brandEmerald.swiftUIColor,
                    width: 32,
                    height: 30,
                    iconSize: 13
                ) {
                    state.editingTunnel = nil
                    state.tunnelEditorVisible = true
                }
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 10)
            .background(p.toolbar.swiftUIColor)
            .overlay(Rectangle().frame(height: 1).foregroundStyle(p.border.swiftUIColor), alignment: .bottom)

            if filtered.isEmpty {
                tbEmptyState(
                    icon: "point.3.connected.trianglepath.dotted",
                    title: query.isEmpty ? "No port forwarding rules yet" : "No rules matching \"\(query)\"",
                    message: "Create a Local (-L), Remote (-R), or Dynamic SOCKS5 (-D) tunnel to forward private services securely over SSH.",
                    palette: p,
                    primaryActionTitle: query.isEmpty ? "New Port Forwarding Rule" : nil
                ) {
                    state.editingTunnel = nil
                    state.tunnelEditorVisible = true
                }
                .contentShape(Rectangle())
                .contextMenu {
                    Button("New Port Forwarding Rule…") {
                        state.editingTunnel = nil
                        state.tunnelEditorVisible = true
                    }
                }
            } else {
                ScrollView {
                    LazyVStack(spacing: 8) {
                        ForEach(filtered) { rule in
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

                                TBChromeIconButton(
                                    systemImage: "info.circle",
                                    tooltip: "View Tunnel Details",
                                    palette: p,
                                    width: 28,
                                    height: 26,
                                    iconSize: 11.5
                                ) {
                                    state.inspectingTunnel = rule
                                }

                                TBChromeIconButton(
                                    systemImage: "slider.horizontal.3",
                                    tooltip: "Edit Tunnel Rule",
                                    palette: p,
                                    width: 28,
                                    height: 26,
                                    iconSize: 11
                                ) {
                                    state.editingTunnel = rule
                                    state.tunnelEditorVisible = true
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

                                if rule.active {
                                    TBChromeIconButton(
                                        systemImage: "stop.fill",
                                        tooltip: "Stop Tunnel",
                                        palette: p,
                                        accent: EnvironmentTier.staging.accentHex.swiftUIColor,
                                        width: 30,
                                        height: 26,
                                        iconSize: 10.5
                                    ) {
                                        state.toggleTunnel(id: rule.id)
                                    }
                                } else {
                                    TBAccentIconButton(
                                        systemImage: "play.fill",
                                        tooltip: "Connect / Start Tunnel",
                                        accent: p.brandEmerald.swiftUIColor,
                                        width: 30,
                                        height: 26,
                                        iconSize: 10.5
                                    ) {
                                        state.toggleTunnel(id: rule.id)
                                    }
                                }
                            }
                            .padding(.horizontal, 14)
                            .padding(.vertical, 10)
                            .background(p.panel.swiftUIColor)
                            .overlay(RoundedRectangle(cornerRadius: 9, style: .continuous).stroke(rule.active ? p.brandEmerald.swiftUIColor.opacity(0.45) : p.border.swiftUIColor, lineWidth: 1))
                            .clipShape(RoundedRectangle(cornerRadius: 9, style: .continuous))
                            .contextMenu {
                                Button(rule.active ? "Stop Tunnel" : "Start Tunnel") { state.toggleTunnel(id: rule.id) }
                                Button("View Details…") { state.inspectingTunnel = rule }
                                Button("Edit Rule…") {
                                    state.editingTunnel = rule
                                    state.tunnelEditorVisible = true
                                }
                                Divider()
                                Button("Delete Rule", role: .destructive) { state.deleteTunnel(id: rule.id) }
                            }
                        }
                    }
                    .padding(14)
                    .frame(maxWidth: .infinity, minHeight: 420, alignment: .top)
                }
                .contentShape(Rectangle())
                .contextMenu {
                    Button("New Port Forwarding Rule…") {
                        state.editingTunnel = nil
                        state.tunnelEditorVisible = true
                    }
                }
            }
        }
        .background(p.canvas.swiftUIColor)
        .task {
            while !Task.isCancelled {
                state.refreshTunnelStats()
                try? await Task.sleep(for: .seconds(1))
            }
        }
    }
}

// MARK: - 3. Keychain Panel (Fixed `+` Modal, Apple Keychain Migration, Details / Edit / Duplicate / Delete)

struct KeychainPanel: View {
    @Bindable var state: TermBaseAppState
    @State private var query = ""

    private var filtered: [KeychainEntry] {
        let base = state.scopedKeychainItems
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if q.isEmpty { return base }
        return base.filter {
            $0.label.lowercased().contains(q)
                || $0.kind.lowercased().contains(q)
                || $0.defaultUsername.lowercased().contains(q)
        }
    }

    var body: some View {
        let p = state.palette
        VStack(spacing: 0) {
            HStack(spacing: 8) {
                tbSearchField("Filter Keychain identities by label, type, or user…", text: $query, palette: p)

                TBChromeIconButton(
                    systemImage: "arrow.down.doc",
                    tooltip: "Migrate Any Legacy Apple Keychain Entries into TermBase Vault",
                    palette: p,
                    width: 30,
                    height: 30,
                    iconSize: 12
                ) {
                    _ = state.migrateAllLegacyAppleKeychainItems(silent: false)
                }

                TBAccentIconButton(
                    systemImage: "plus",
                    tooltip: "New Keychain Identity (Password or SSH Key)",
                    accent: p.brandEmerald.swiftUIColor,
                    width: 32,
                    height: 30,
                    iconSize: 13
                ) {
                    state.editingKeychainItem = nil
                    state.preselectedKeychainKind = "password"
                    state.keychainEditorVisible = true
                }
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 10)
            .background(p.toolbar.swiftUIColor)
            .overlay(Rectangle().frame(height: 1).foregroundStyle(p.border.swiftUIColor), alignment: .bottom)

            if filtered.isEmpty {
                tbEmptyState(
                    icon: "key.fill",
                    title: query.isEmpty ? "No reusable Keychain identities yet" : "No identities matching \"\(query)\"",
                    message: "Create reusable passwords and SSH keys encrypted inside TermBase's own AES-256-GCM vault (zero Apple Keychain dependency) and assign them to any host.",
                    palette: p,
                    primaryActionTitle: query.isEmpty ? "New Keychain Identity" : nil,
                    secondaryActionTitle: query.isEmpty ? "Migrate Apple Keychain" : nil,
                    secondaryAction: {
                        _ = state.migrateAllLegacyAppleKeychainItems(silent: false)
                    }
                ) {
                    state.editingKeychainItem = nil
                    state.preselectedKeychainKind = "password"
                    state.keychainEditorVisible = true
                }
                .contentShape(Rectangle())
                .contextMenu { keychainEmptyContextMenu() }
            } else {
                ScrollView {
                    LazyVStack(spacing: 8) {
                        ForEach(filtered) { item in
                            let linkedCount = state.hostsUsingKeychain(id: item.id).count
                            HStack(spacing: 12) {
                                ZStack {
                                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                                        .fill(p.brandEmerald.swiftUIColor.opacity(0.14))
                                        .frame(width: 34, height: 34)
                                    Image(systemName: item.kind == "password" ? "lock.fill" : "key.fill")
                                        .font(.system(size: 13))
                                        .foregroundStyle(p.brandEmerald.swiftUIColor)
                                }
                                VStack(alignment: .leading, spacing: 2) {
                                    HStack(spacing: 6) {
                                        Text(item.label)
                                            .font(.system(size: 13, weight: .semibold))
                                            .foregroundStyle(p.text.swiftUIColor)
                                        if linkedCount > 0 {
                                            Text("\(linkedCount) \(linkedCount == 1 ? "host" : "hosts")")
                                                .font(.system(size: 9.5, weight: .semibold, design: .monospaced))
                                                .foregroundStyle(p.brandEmerald.swiftUIColor)
                                                .padding(.horizontal, 6)
                                                .padding(.vertical, 1.5)
                                                .background(p.brandEmerald.swiftUIColor.opacity(0.12))
                                                .clipShape(Capsule())
                                        }
                                    }
                                    let vaultTag = state.activeVaultScope == "all" || (item.vaultId != "personal" && !item.vaultId.isEmpty)
                                        ? " · \(state.displayName(forVaultScope: item.vaultId))"
                                        : ""
                                    Text("\(item.kind.uppercased()) · \(item.defaultUsername.isEmpty ? "any user" : item.defaultUsername)\(vaultTag) · AES-256-GCM Vault")
                                        .font(.system(size: 11.5, design: .monospaced))
                                        .foregroundStyle(p.muted.swiftUIColor)
                                }
                                Spacer()

                                TBChromeIconButton(
                                    systemImage: "info.circle",
                                    tooltip: "View Identity Details & Reveal Secret",
                                    palette: p,
                                    width: 28,
                                    height: 26,
                                    iconSize: 11.5
                                ) {
                                    state.inspectingKeychainItem = item
                                }

                                TBChromeIconButton(
                                    systemImage: "slider.horizontal.3",
                                    tooltip: "Edit Identity",
                                    palette: p,
                                    width: 28,
                                    height: 26,
                                    iconSize: 11
                                ) {
                                    state.editingKeychainItem = item
                                    state.keychainEditorVisible = true
                                }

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
                            .overlay(RoundedRectangle(cornerRadius: 9, style: .continuous).stroke(p.border.swiftUIColor, lineWidth: 1))
                            .clipShape(RoundedRectangle(cornerRadius: 9, style: .continuous))
                            .contextMenu {
                                Button("View Details & Reveal…") { state.inspectingKeychainItem = item }
                                Button("Edit Identity…") {
                                    state.editingKeychainItem = item
                                    state.keychainEditorVisible = true
                                }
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
                .contextMenu { keychainEmptyContextMenu() }
            }
        }
        .background(p.canvas.swiftUIColor)
    }

    @ViewBuilder
    private func keychainEmptyContextMenu() -> some View {
        Button("New Password Identity…") {
            state.editingKeychainItem = nil
            state.preselectedKeychainKind = "password"
            state.keychainEditorVisible = true
        }
        Button("New Ed25519 SSH Key…") {
            state.editingKeychainItem = nil
            state.preselectedKeychainKind = "ed25519"
            state.keychainEditorVisible = true
        }
        Button("New RSA SSH Key…") {
            state.editingKeychainItem = nil
            state.preselectedKeychainKind = "rsa"
            state.keychainEditorVisible = true
        }
        Divider()
        Button("Migrate Legacy Apple Keychain…") {
            _ = state.migrateAllLegacyAppleKeychainItems(silent: false)
        }
    }
}

// MARK: - 4. Snippets Panel (Fixed `+` Modal, Details / Edit / Copy / Delete)

struct SnippetsPanel: View {
    @Bindable var state: TermBaseAppState
    @State private var query = ""

    private var filtered: [SnippetItem] {
        let base = state.scopedSnippets
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if q.isEmpty { return base }
        return base.filter {
            $0.name.lowercased().contains(q)
                || $0.body.lowercased().contains(q)
                || $0.folder.lowercased().contains(q)
        }
    }

    var body: some View {
        let p = state.palette
        VStack(spacing: 0) {
            HStack(spacing: 8) {
                tbSearchField("Filter command snippets…", text: $query, palette: p)

                TBAccentIconButton(
                    systemImage: "plus",
                    tooltip: "New Command Snippet",
                    accent: p.brandEmerald.swiftUIColor,
                    width: 32,
                    height: 30,
                    iconSize: 13
                ) {
                    state.editingSnippet = nil
                    state.snippetEditorVisible = true
                }
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 10)
            .background(p.toolbar.swiftUIColor)
            .overlay(Rectangle().frame(height: 1).foregroundStyle(p.border.swiftUIColor), alignment: .bottom)

            if filtered.isEmpty {
                tbEmptyState(
                    icon: "text.insert",
                    title: query.isEmpty ? "No command snippets yet" : "No snippets matching \"\(query)\"",
                    message: "Save reusable shell commands to run across single terminals or MultiExec split-pane broadcasts.",
                    palette: p,
                    primaryActionTitle: query.isEmpty ? "New Command Snippet" : nil
                ) {
                    state.editingSnippet = nil
                    state.snippetEditorVisible = true
                }
                .contentShape(Rectangle())
                .contextMenu {
                    Button("New Command Snippet…") {
                        state.editingSnippet = nil
                        state.snippetEditorVisible = true
                    }
                }
            } else {
                ScrollView {
                    LazyVStack(spacing: 8) {
                        ForEach(filtered) { s in
                            HStack(spacing: 12) {
                                VStack(alignment: .leading, spacing: 3) {
                                    HStack(spacing: 6) {
                                        Text(s.name).font(.system(size: 13, weight: .semibold))
                                        Text(s.folder)
                                            .font(.system(size: 9.5, weight: .medium))
                                            .foregroundStyle(p.muted.swiftUIColor)
                                            .padding(.horizontal, 6)
                                            .padding(.vertical, 1.5)
                                            .background(p.toolbar.swiftUIColor)
                                            .clipShape(Capsule())
                                    }
                                    Text(s.body)
                                        .font(.system(size: 11.5, design: .monospaced))
                                        .foregroundStyle(p.muted.swiftUIColor)
                                        .lineLimit(1)
                                }
                                Spacer()

                                TBChromeIconButton(
                                    systemImage: "info.circle",
                                    tooltip: "View Snippet Details",
                                    palette: p,
                                    width: 28,
                                    height: 26,
                                    iconSize: 11.5
                                ) {
                                    state.inspectingSnippet = s
                                }

                                TBChromeIconButton(
                                    systemImage: "slider.horizontal.3",
                                    tooltip: "Edit Snippet",
                                    palette: p,
                                    width: 28,
                                    height: 26,
                                    iconSize: 11
                                ) {
                                    state.editingSnippet = s
                                    state.snippetEditorVisible = true
                                }

                                TBChromeIconButton(
                                    systemImage: "doc.on.doc",
                                    tooltip: "Copy Command to Clipboard",
                                    palette: p,
                                    width: 28,
                                    height: 26,
                                    iconSize: 11
                                ) {
                                    NSPasteboard.general.clearContents()
                                    NSPasteboard.general.setString(s.body, forType: .string)
                                    state.showToast("Copied \"\(s.name)\" to clipboard")
                                }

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
                            .overlay(RoundedRectangle(cornerRadius: 9, style: .continuous).stroke(p.border.swiftUIColor, lineWidth: 1))
                            .clipShape(RoundedRectangle(cornerRadius: 9, style: .continuous))
                            .contextMenu {
                                Button("View Details…") { state.inspectingSnippet = s }
                                Button("Edit Snippet…") {
                                    state.editingSnippet = s
                                    state.snippetEditorVisible = true
                                }
                                Button("Copy Command") {
                                    NSPasteboard.general.clearContents()
                                    NSPasteboard.general.setString(s.body, forType: .string)
                                    state.showToast("Copied \"\(s.name)\"")
                                }
                                Button("Duplicate Snippet") { state.duplicateSnippet(id: s.id) }
                                Divider()
                                Button("Delete Snippet", role: .destructive) { state.deleteSnippet(id: s.id) }
                            }
                        }
                    }
                    .padding(14)
                    .frame(maxWidth: .infinity, minHeight: 420, alignment: .top)
                }
                .contentShape(Rectangle())
                .contextMenu {
                    Button("New Command Snippet…") {
                        state.editingSnippet = nil
                        state.snippetEditorVisible = true
                    }
                }
            }
        }
        .background(p.canvas.swiftUIColor)
    }
}

// MARK: - 5. Workspaces Panel (Fixed `+` Modal, Details / Edit / Delete / Connect)

struct WorkspacesPanel: View {
    @Bindable var state: TermBaseAppState
    @State private var query = ""

    private var filtered: [SavedWorkspace] {
        let base = state.scopedWorkspaces
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if q.isEmpty { return base }
        return base.filter { $0.name.lowercased().contains(q) }
    }

    var body: some View {
        let p = state.palette
        VStack(spacing: 0) {
            HStack(spacing: 8) {
                tbSearchField("Filter split workspaces…", text: $query, palette: p)

                TBAccentIconButton(
                    systemImage: "plus",
                    tooltip: "New Split Workspace Layout",
                    accent: p.brandEmerald.swiftUIColor,
                    width: 32,
                    height: 30,
                    iconSize: 13
                ) {
                    state.editingWorkspace = nil
                    state.workspaceEditorVisible = true
                }
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 10)
            .background(p.toolbar.swiftUIColor)
            .overlay(Rectangle().frame(height: 1).foregroundStyle(p.border.swiftUIColor), alignment: .bottom)

            if filtered.isEmpty {
                tbEmptyState(
                    icon: "rectangle.split.2x2",
                    title: query.isEmpty ? "No saved workspaces yet" : "No workspaces matching \"\(query)\"",
                    message: "Pair hosts into a reusable split-pane workspace and launch them together on demand.",
                    palette: p,
                    primaryActionTitle: query.isEmpty ? "New Split Workspace" : nil
                ) {
                    state.editingWorkspace = nil
                    state.workspaceEditorVisible = true
                }
                .contentShape(Rectangle())
                .contextMenu {
                    Button("New Split Workspace…") {
                        state.editingWorkspace = nil
                        state.workspaceEditorVisible = true
                    }
                }
            } else {
                ScrollView {
                    LazyVStack(spacing: 8) {
                        ForEach(filtered) { ws in
                            let paneNames = ws.hostIds.compactMap { id in state.hosts.first(where: { $0.id == id })?.label }.joined(separator: " | ")
                            HStack(spacing: 12) {
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(ws.name).font(.system(size: 13, weight: .semibold))
                                    Text("\(ws.hostIds.count) pane(s)\(paneNames.isEmpty ? "" : " · \(paneNames)")")
                                        .font(.system(size: 11, design: .monospaced))
                                        .foregroundStyle(p.muted.swiftUIColor)
                                        .lineLimit(1)
                                }
                                Spacer()

                                TBChromeIconButton(
                                    systemImage: "info.circle",
                                    tooltip: "View Workspace Details",
                                    palette: p,
                                    width: 28,
                                    height: 26,
                                    iconSize: 11.5
                                ) {
                                    state.inspectingWorkspace = ws
                                }

                                TBChromeIconButton(
                                    systemImage: "slider.horizontal.3",
                                    tooltip: "Edit Workspace",
                                    palette: p,
                                    width: 28,
                                    height: 26,
                                    iconSize: 11
                                ) {
                                    state.editingWorkspace = ws
                                    state.workspaceEditorVisible = true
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

                                TBAccentIconButton(
                                    systemImage: "play.fill",
                                    tooltip: "Connect Workspace (\(ws.name))",
                                    accent: p.brandEmerald.swiftUIColor,
                                    width: 30,
                                    height: 26,
                                    iconSize: 10.5
                                ) {
                                    state.openWorkspace(ws)
                                }
                            }
                            .padding(.horizontal, 14)
                            .padding(.vertical, 10)
                            .background(p.panel.swiftUIColor)
                            .overlay(RoundedRectangle(cornerRadius: 9, style: .continuous).stroke(p.border.swiftUIColor, lineWidth: 1))
                            .clipShape(RoundedRectangle(cornerRadius: 9, style: .continuous))
                            .contextMenu {
                                Button("Connect Workspace") { state.openWorkspace(ws) }
                                Button("View Details…") { state.inspectingWorkspace = ws }
                                Button("Edit Workspace…") {
                                    state.editingWorkspace = ws
                                    state.workspaceEditorVisible = true
                                }
                                Divider()
                                Button("Delete Workspace", role: .destructive) { state.deleteWorkspace(id: ws.id) }
                            }
                        }
                    }
                    .padding(14)
                    .frame(maxWidth: .infinity, minHeight: 420, alignment: .top)
                }
                .contentShape(Rectangle())
                .contextMenu {
                    Button("New Split Workspace…") {
                        state.editingWorkspace = nil
                        state.workspaceEditorVisible = true
                    }
                }
            }
        }
        .background(p.canvas.swiftUIColor)
    }
}

// MARK: - 6. Known Hosts Panel (SSH + RDP Fingerprints, Search, Details, Copy, Forget)

struct KnownHostsPanel: View {
    @Bindable var state: TermBaseAppState
    @State private var query = ""

    private var filtered: [KnownHostItem] {
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if q.isEmpty { return state.knownHosts }
        return state.knownHosts.filter {
            $0.host.lowercased().contains(q)
                || $0.fingerprint.lowercased().contains(q)
                || $0.protocolKind.lowercased().contains(q)
        }
    }

    var body: some View {
        let p = state.palette
        VStack(spacing: 0) {
            HStack(spacing: 8) {
                tbSearchField("Filter pinned SSH & RDP host fingerprints…", text: $query, palette: p)

                TBChromeIconButton(
                    systemImage: "arrow.clockwise",
                    tooltip: "Refresh Verified Host Keys",
                    palette: p,
                    width: 30,
                    height: 30,
                    iconSize: 12
                ) {
                    state.loadKnownHosts()
                    state.showToast("Loaded \(state.knownHosts.count) pinned host fingerprint(s)")
                }
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 10)
            .background(p.toolbar.swiftUIColor)
            .overlay(Rectangle().frame(height: 1).foregroundStyle(p.border.swiftUIColor), alignment: .bottom)

            if filtered.isEmpty {
                tbEmptyState(
                    icon: "checkmark.shield",
                    title: query.isEmpty ? "No pinned host keys yet" : "No fingerprints matching \"\(query)\"",
                    message: "SSH and RDP SHA-256 host fingerprints are pinned automatically under ~/.config/termbase/ on your first connection.",
                    palette: p
                )
            } else {
                ScrollView {
                    LazyVStack(spacing: 8) {
                        ForEach(filtered) { item in
                            HStack(spacing: 12) {
                                Text(item.protocolKind)
                                    .font(.system(size: 9.5, weight: .bold, design: .monospaced))
                                    .foregroundStyle(p.brandEmerald.swiftUIColor)
                                    .padding(.horizontal, 6)
                                    .padding(.vertical, 3)
                                    .background(p.brandEmerald.swiftUIColor.opacity(0.14))
                                    .clipShape(RoundedRectangle(cornerRadius: 5, style: .continuous))
                                VStack(alignment: .leading, spacing: 2) {
                                    Text("\(item.host):\(item.port)")
                                        .font(.system(size: 13, weight: .semibold, design: .monospaced))
                                    Text(item.fingerprint)
                                        .font(.system(size: 11, design: .monospaced))
                                        .foregroundStyle(p.muted.swiftUIColor)
                                        .lineLimit(1)
                                }
                                Spacer()

                                TBChromeIconButton(
                                    systemImage: "info.circle",
                                    tooltip: "View Fingerprint Details",
                                    palette: p,
                                    width: 28,
                                    height: 26,
                                    iconSize: 11.5
                                ) {
                                    state.inspectingKnownHost = item
                                }

                                TBChromeIconButton(
                                    systemImage: "doc.on.doc",
                                    tooltip: "Copy SHA-256 Fingerprint",
                                    palette: p,
                                    width: 28,
                                    height: 26,
                                    iconSize: 11
                                ) {
                                    NSPasteboard.general.clearContents()
                                    NSPasteboard.general.setString(item.fingerprint, forType: .string)
                                    state.showToast("Copied fingerprint for \(item.host):\(item.port)")
                                }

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
                            .overlay(RoundedRectangle(cornerRadius: 9, style: .continuous).stroke(p.border.swiftUIColor, lineWidth: 1))
                            .clipShape(RoundedRectangle(cornerRadius: 9, style: .continuous))
                            .contextMenu {
                                Button("View Details…") { state.inspectingKnownHost = item }
                                Button("Copy Fingerprint") {
                                    NSPasteboard.general.clearContents()
                                    NSPasteboard.general.setString(item.fingerprint, forType: .string)
                                    state.showToast("Copied fingerprint")
                                }
                                Divider()
                                Button("Forget Pinned Key", role: .destructive) { state.removeKnownHost(item) }
                            }
                        }
                    }
                    .padding(14)
                }
            }
        }
        .background(p.canvas.swiftUIColor)
        .onAppear { state.loadKnownHosts() }
    }
}

// MARK: - 7. Organizations & Nested Team Vaults Panel

struct OrgsAndTeamsPanel: View {
    @Bindable var state: TermBaseAppState
    @State private var showNewOrgForm: Bool = false
    @State private var newOrgName: String = ""
    @State private var newOrgSlug: String = ""
    @State private var newOrgServerId: String = ""
    @State private var showNewTeamForm: Bool = false
    @State private var newTeamName: String = ""
    @State private var newTeamSlug: String = ""
    @State private var showAddServerForm: Bool = false
    @State private var newServerOrigin: String = ""
    @State private var newServerLabel: String = ""
    @State private var newServerIncludePersonal: Bool = false
    @State private var tokenPromptServerId: String? = nil
    @State private var tokenPromptValue: String = ""

    private func slugify(_ raw: String) -> String {
        let lower = raw.lowercased()
        let mapped = lower.map { ch -> Character in
            (ch.isASCII && (ch.isLetter || ch.isNumber)) ? ch : "-"
        }
        return String(mapped)
            .replacingOccurrences(of: "--+", with: "-", options: .regularExpression)
            .trimmingCharacters(in: CharacterSet(charactersIn: "-"))
    }

    var body: some View {
        let p = state.palette
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Organizations & Nested Team Vaults")
                        .font(.system(size: 15, weight: .semibold))
                    Text("Share end-to-end encrypted vaults with role-based access across teams · \(state.syncStatusText)")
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
                    HStack(spacing: 6) {
                        TBChromeIconButton(
                            systemImage: "server.rack",
                            tooltip: "Connect Self-Hosted Server",
                            palette: p,
                            isActive: showAddServerForm,
                            width: 28,
                            height: 26,
                            iconSize: 11.5
                        ) {
                            showAddServerForm.toggle()
                        }
                        TBChromeIconButton(
                            systemImage: "building.2.crop.circle",
                            tooltip: "New Organization",
                            palette: p,
                            isActive: showNewOrgForm,
                            width: 28,
                            height: 26,
                            iconSize: 12
                        ) {
                            showNewOrgForm.toggle()
                        }
                        if state.selectedOrgId != nil {
                            TBChromeIconButton(
                                systemImage: "person.3",
                                tooltip: "New Nested Team",
                                palette: p,
                                isActive: showNewTeamForm,
                                width: 28,
                                height: 26,
                                iconSize: 11.5
                            ) {
                                showNewTeamForm.toggle()
                            }
                        }
                        TBChromeIconButton(
                            systemImage: "arrow.triangle.2.circlepath",
                            tooltip: "Sync Vaults & Refresh Organizations",
                            palette: p,
                            width: 28,
                            height: 26,
                            iconSize: 11.5
                        ) {
                            state.refreshCloudAccount()
                        }
                    }
                }
            }

            if let err = state.cloudError, !err.isEmpty {
                Text(err)
                    .font(.system(size: 12))
                    .foregroundStyle(EnvironmentTier.production.accentHex.swiftUIColor)
            }

            if showAddServerForm && state.isSignedIn {
                VStack(alignment: .leading, spacing: 8) {
                    Text("Connect Self-Hosted TermBase Server (Saved to Your Account)")
                        .font(.system(size: 11.5, weight: .semibold))
                        .foregroundStyle(p.muted.swiftUIColor)
                    HStack(spacing: 8) {
                        tbInputField("https://termbase.company.internal", text: $newServerOrigin, mono: true, palette: p)
                        tbInputField("Display name (optional)", text: $newServerLabel, width: 190, palette: p)
                        Button("Save Server") {
                            state.addLinkedServer(
                                origin: newServerOrigin,
                                label: newServerLabel,
                                includePersonalVault: newServerIncludePersonal
                            )
                            if !newServerOrigin.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                                newServerOrigin = ""
                                newServerLabel = ""
                                newServerIncludePersonal = false
                                showAddServerForm = false
                            }
                        }
                        .buttonStyle(TBPrimaryEmeraldButtonStyle())
                    }
                    Toggle("Also sync this server's Personal Vault (Primary server owns Personal Vault by default)", isOn: $newServerIncludePersonal)
                        .font(.system(size: 11))
                        .foregroundStyle(p.muted.swiftUIColor)
                        .toggleStyle(.checkbox)
                }
                .padding(10)
                .background(p.panel.swiftUIColor)
                .overlay(RoundedRectangle(cornerRadius: 8).stroke(p.border.swiftUIColor, lineWidth: 1))
                .clipShape(RoundedRectangle(cornerRadius: 8))
            }

            if showNewOrgForm && state.isSignedIn {
                HStack(spacing: 8) {
                    if !state.linkedServers.filter({ $0.signedIn }).isEmpty {
                        Picker("Server", selection: $newOrgServerId) {
                            Text(state.primaryServerDisplayName).tag("")
                            ForEach(state.linkedServers.filter { $0.signedIn }) { srv in
                                Text(srv.label).tag(srv.id)
                            }
                        }
                        .labelsHidden()
                        .frame(width: 160)
                    }
                    tbInputField("Organization name (e.g. Pixel Haven)", text: $newOrgName, palette: p)
                        .onChange(of: newOrgName) { _, next in
                            if newOrgSlug.isEmpty || newOrgSlug == slugify(String(next.dropLast())) {
                                newOrgSlug = slugify(next)
                            }
                        }
                    tbInputField("slug", text: $newOrgSlug, width: 150, mono: true, palette: p)
                    Button("Create") {
                        let s = newOrgSlug.isEmpty ? slugify(newOrgName) : newOrgSlug
                        state.createOrganization(name: newOrgName, slug: s, serverId: newOrgServerId.isEmpty ? nil : newOrgServerId)
                        if !newOrgName.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                            newOrgName = ""
                            newOrgSlug = ""
                            showNewOrgForm = false
                        }
                    }
                    .buttonStyle(TBPrimaryEmeraldButtonStyle())
                }
                .padding(10)
                .background(p.panel.swiftUIColor)
                .overlay(RoundedRectangle(cornerRadius: 8).stroke(p.border.swiftUIColor, lineWidth: 1))
                .clipShape(RoundedRectangle(cornerRadius: 8))
            }

            if showNewTeamForm && state.isSignedIn, let oid = state.selectedOrgId {
                HStack(spacing: 8) {
                    tbInputField("Team name (e.g. Platform SRE)", text: $newTeamName, palette: p)
                        .onChange(of: newTeamName) { _, next in
                            if newTeamSlug.isEmpty || newTeamSlug == slugify(String(next.dropLast())) {
                                newTeamSlug = slugify(next)
                            }
                        }
                    tbInputField("slug", text: $newTeamSlug, width: 150, mono: true, palette: p)
                    Button("Create Team") {
                        let s = newTeamSlug.isEmpty ? slugify(newTeamName) : newTeamSlug
                        state.createTeam(orgId: oid, name: newTeamName, slug: s)
                        if !newTeamName.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                            newTeamName = ""
                            newTeamSlug = ""
                            showNewTeamForm = false
                        }
                    }
                    .buttonStyle(TBPrimaryEmeraldButtonStyle())
                }
                .padding(10)
                .background(p.panel.swiftUIColor)
                .overlay(RoundedRectangle(cornerRadius: 8).stroke(p.border.swiftUIColor, lineWidth: 1))
                .clipShape(RoundedRectangle(cornerRadius: 8))
            }

            if !state.isSignedIn {
                tbEmptyState(
                    icon: "person.3.fill",
                    title: "Sign in to unlock Organization & Team Vaults",
                    message: "Use the Sign In / Sign Up panel at the bottom of the sidebar to connect with Google or Email/Password.",
                    palette: p,
                    primaryActionTitle: "Sign In"
                ) {
                    state.accountModalVisible = true
                }
            } else {
                // Connected Servers (Primary + Account-Synced Self-Hosted Servers)
                VStack(alignment: .leading, spacing: 6) {
                    HStack {
                        Text("Connected Servers (\(state.linkedServers.count + 1))")
                            .font(.system(size: 11.5, weight: .semibold))
                            .foregroundStyle(p.muted.swiftUIColor)
                        Spacer()
                        Button("+ Connect Server") { showAddServerForm.toggle() }
                            .buttonStyle(TBOutlineButtonStyle(palette: p))
                    }

                    // Primary server card
                    HStack(spacing: 10) {
                        Circle().fill(p.brandEmerald.swiftUIColor).frame(width: 7, height: 7)
                        VStack(alignment: .leading, spacing: 1) {
                            HStack(spacing: 6) {
                                Text(state.primaryServerDisplayName)
                                    .font(.system(size: 12.5, weight: .semibold))
                                Text("PRIMARY · PERSONAL + AI + OTA")
                                    .font(.system(size: 9, weight: .bold))
                                    .foregroundStyle(p.brandEmerald.swiftUIColor)
                            }
                            Text("\(state.serverOrigin) · \(state.account?.email ?? "")")
                                .font(.system(size: 10.5, design: .monospaced))
                                .foregroundStyle(p.muted.swiftUIColor)
                        }
                        Spacer()
                    }
                    .padding(10)
                    .background(p.panel.swiftUIColor)
                    .overlay(RoundedRectangle(cornerRadius: 8).stroke(p.border.swiftUIColor, lineWidth: 1))
                    .clipShape(RoundedRectangle(cornerRadius: 8))

                    ForEach(state.linkedServers) { srv in
                        VStack(alignment: .leading, spacing: 6) {
                            HStack(spacing: 10) {
                                Circle()
                                    .fill(srv.reachable && srv.signedIn ? p.brandEmerald.swiftUIColor : EnvironmentTier.staging.accentHex.swiftUIColor)
                                    .frame(width: 7, height: 7)
                                VStack(alignment: .leading, spacing: 1) {
                                    HStack(spacing: 6) {
                                        Text(srv.label)
                                            .font(.system(size: 12.5, weight: .semibold))
                                        Text(srv.reachable ? (srv.signedIn ? "ONLINE" : srv.reachabilityLabel.uppercased()) : srv.reachabilityLabel.uppercased())
                                            .font(.system(size: 9, weight: .bold))
                                            .foregroundStyle(srv.reachable && srv.signedIn ? p.brandEmerald.swiftUIColor : EnvironmentTier.staging.accentHex.swiftUIColor)
                                    }
                                    Text(srv.reachable
                                        ? "\(srv.origin)\(srv.accountEmail.map { " · \($0)" } ?? "")"
                                        : "\(srv.origin) · Not publicly exposed or VPN/LAN required")
                                        .font(.system(size: 10.5, design: .monospaced))
                                        .foregroundStyle(p.muted.swiftUIColor)
                                        .lineLimit(1)
                                }
                                Spacer()
                                if srv.reachable && !srv.signedIn {
                                    Button("Sign In") {
                                        if let url = state.beginOAuthSignIn(provider: nil, serverId: srv.id) {
                                            NSWorkspace.shared.open(url)
                                        }
                                    }
                                    .buttonStyle(TBPrimaryEmeraldButtonStyle())
                                    Button("Token") {
                                        tokenPromptServerId = tokenPromptServerId == srv.id ? nil : srv.id
                                        tokenPromptValue = ""
                                    }
                                    .buttonStyle(TBOutlineButtonStyle(palette: p))
                                } else if srv.signedIn {
                                    Button(srv.includePersonalVault ? "Personal: On" : "Orgs Only") {
                                        state.toggleLinkedServerPersonalVault(serverId: srv.id)
                                    }
                                    .buttonStyle(TBOutlineButtonStyle(palette: p))
                                    Button("Sign Out") { state.signOutLinkedServer(serverId: srv.id) }
                                        .buttonStyle(TBOutlineButtonStyle(palette: p))
                                } else {
                                    Button("Retry") { state.refreshCloudAccount(interactive: true) }
                                        .buttonStyle(TBOutlineButtonStyle(palette: p))
                                }
                                Button("Remove") { state.removeLinkedServer(serverId: srv.id) }
                                    .buttonStyle(TBOutlineButtonStyle(palette: p))
                            }
                            if tokenPromptServerId == srv.id {
                                HStack(spacing: 8) {
                                    tbInputField("Paste desktop access token from \(srv.label)", text: $tokenPromptValue, mono: true, palette: p)
                                    Button("Save Token") {
                                        state.signInLinkedServerWithToken(serverId: srv.id, rawToken: tokenPromptValue)
                                        tokenPromptServerId = nil
                                        tokenPromptValue = ""
                                    }
                                    .buttonStyle(TBPrimaryEmeraldButtonStyle())
                                }
                            }
                        }
                        .padding(10)
                        .background(p.panel.swiftUIColor)
                        .overlay(RoundedRectangle(cornerRadius: 8).stroke(srv.reachable ? p.border.swiftUIColor : EnvironmentTier.staging.accentHex.swiftUIColor.opacity(0.45), lineWidth: 1))
                        .clipShape(RoundedRectangle(cornerRadius: 8))
                    }
                }

                if !state.incomingInvitations.isEmpty {
                    VStack(alignment: .leading, spacing: 6) {
                        Text("Incoming Invitations")
                            .font(.system(size: 11.5, weight: .semibold))
                            .foregroundStyle(p.muted.swiftUIColor)
                        ForEach(state.incomingInvitations) { inv in
                            HStack {
                                VStack(alignment: .leading, spacing: 2) {
                                    HStack(spacing: 6) {
                                        Text("\(inv.targetName) (\(inv.kind.uppercased()) · \(inv.role))")
                                            .font(.system(size: 13, weight: .semibold))
                                        if let srvLbl = inv.serverLabel, !srvLbl.isEmpty {
                                            Text(srvLbl)
                                                .font(.system(size: 9.5, weight: .semibold))
                                                .padding(.horizontal, 6)
                                                .padding(.vertical, 2)
                                                .background(p.activeTab.swiftUIColor)
                                                .clipShape(RoundedRectangle(cornerRadius: 4))
                                        }
                                    }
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
                        Text("Organizations (\(state.orgs.count))")
                            .font(.system(size: 11.5, weight: .semibold))
                            .foregroundStyle(p.muted.swiftUIColor)
                        ForEach(state.orgs, id: \.uniqueKey) { org in
                            let scope = org.vaultScope
                            let role = VaultRole(rawValue: org.role.capitalized) ?? .member
                            let isActiveScope = state.activeVaultScope == scope
                            HStack(spacing: 8) {
                                Button {
                                    state.selectOrg(org.id)
                                } label: {
                                    HStack {
                                        Image(systemName: "building.2")
                                            .font(.system(size: 11))
                                            .foregroundStyle(p.brandEmerald.swiftUIColor)
                                        VStack(alignment: .leading, spacing: 1) {
                                            Text(org.name)
                                                .font(.system(size: 13, weight: state.selectedOrgId == org.id ? .semibold : .regular))
                                            Text(org.serverLabel.map { "\(org.slug) · \($0)" } ?? org.slug)
                                                .font(.system(size: 10, design: .monospaced))
                                                .foregroundStyle(p.muted.swiftUIColor)
                                        }
                                        Spacer()
                                        Text(org.role.uppercased())
                                            .font(.system(size: 9.5, weight: .bold))
                                            .foregroundStyle(p.brandEmerald.swiftUIColor)
                                    }
                                    .contentShape(Rectangle())
                                }
                                .buttonStyle(.plain)
                                .focusEffectDisabled()

                                TBChromeIconButton(
                                    systemImage: isActiveScope ? "checkmark.circle.fill" : "arrow.right.circle",
                                    tooltip: isActiveScope ? "Active Vault" : "Switch to \(org.name) Vault",
                                    palette: p,
                                    width: 24,
                                    height: 24,
                                    iconSize: 11
                                ) {
                                    state.selectWorkspace(scope: scope, name: org.name, role: role)
                                    state.activeSection = .hosts
                                }
                            }
                            .padding(10)
                            .background(state.selectedOrgId == org.id ? p.activeTab.swiftUIColor : p.panel.swiftUIColor)
                            .overlay(RoundedRectangle(cornerRadius: 8).stroke(isActiveScope ? p.brandEmerald.swiftUIColor : p.border.swiftUIColor, lineWidth: 1))
                            .clipShape(RoundedRectangle(cornerRadius: 8))
                        }
                        if state.orgs.isEmpty {
                            Text("No organizations yet.")
                                .font(.system(size: 12))
                                .foregroundStyle(p.muted.swiftUIColor)
                        }
                    }
                    .frame(width: 280)

                    VStack(alignment: .leading, spacing: 6) {
                        Text("Nested Teams (\(state.orgTeams.count))")
                            .font(.system(size: 11.5, weight: .semibold))
                            .foregroundStyle(p.muted.swiftUIColor)
                        ForEach(flattenedTeams(state.orgTeams), id: \.team.id) { item in
                            let scope = item.team.vaultScope
                            let role = VaultRole(rawValue: item.team.role.capitalized) ?? state.activeVaultRole
                            let isActiveScope = state.activeVaultScope == scope
                            HStack(spacing: 6) {
                                Image(systemName: "person.3")
                                    .font(.system(size: 11))
                                    .foregroundStyle(p.brandEmerald.swiftUIColor)
                                    .padding(.leading, CGFloat(item.depth * 18))
                                Text(item.team.name)
                                    .font(.system(size: 12.5))
                                Spacer()
                                TBChromeIconButton(
                                    systemImage: isActiveScope ? "checkmark.circle.fill" : "arrow.right.circle",
                                    tooltip: isActiveScope ? "Active Vault" : "Switch to \(item.team.name) Vault",
                                    palette: p,
                                    width: 24,
                                    height: 24,
                                    iconSize: 11
                                ) {
                                    state.selectWorkspace(scope: scope, name: item.team.name, role: role)
                                    state.activeSection = .hosts
                                }
                            }
                            .padding(.vertical, 8)
                            .padding(.horizontal, 10)
                            .background(p.panel.swiftUIColor)
                            .overlay(RoundedRectangle(cornerRadius: 8).stroke(isActiveScope ? p.brandEmerald.swiftUIColor : p.border.swiftUIColor, lineWidth: 1))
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
        .onAppear {
            if state.isSignedIn && state.orgs.isEmpty && !state.cloudLoading {
                state.refreshCloudAccount()
            }
        }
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
private func tbSearchField(_ placeholder: String, text: Binding<String>, palette: TermBasePalette) -> some View {
    HStack(spacing: 6) {
        Image(systemName: "magnifyingglass")
            .font(.system(size: 12))
            .foregroundStyle(palette.muted.swiftUIColor)
        TextField(placeholder, text: text)
            .textFieldStyle(.plain)
            .font(.system(size: 12.5))
            .foregroundStyle(palette.text.swiftUIColor)
        if !text.wrappedValue.isEmpty {
            Button { text.wrappedValue = "" } label: {
                Image(systemName: "xmark.circle.fill")
                    .font(.system(size: 11))
                    .foregroundStyle(palette.muted.swiftUIColor)
            }
            .buttonStyle(.plain)
            .focusEffectDisabled()
            .help("Clear Filter")
        }
    }
    .padding(.horizontal, 10)
    .frame(height: 30)
    .background(palette.canvas.swiftUIColor)
    .overlay(RoundedRectangle(cornerRadius: 7, style: .continuous).stroke(palette.border.swiftUIColor, lineWidth: 1))
    .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
}

@MainActor
private func tbEmptyState(
    icon: String,
    title: String,
    message: String,
    palette: TermBasePalette,
    primaryActionTitle: String? = nil,
    secondaryActionTitle: String? = nil,
    secondaryAction: (() -> Void)? = nil,
    primaryAction: (() -> Void)? = nil
) -> some View {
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
            .frame(maxWidth: 420)
        if primaryActionTitle != nil || secondaryActionTitle != nil {
            HStack(spacing: 8) {
                if let secTitle = secondaryActionTitle, let secondaryAction {
                    Button(secTitle, action: secondaryAction)
                        .buttonStyle(TBOutlineButtonStyle(palette: palette))
                }
                if let priTitle = primaryActionTitle, let primaryAction {
                    Button(priTitle, action: primaryAction)
                        .buttonStyle(TBPrimaryEmeraldButtonStyle())
                }
            }
            .padding(.top, 4)
        }
        Spacer()
    }
    .frame(maxWidth: .infinity, maxHeight: .infinity)
    .padding(24)
}
#endif
