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
            HStack(spacing: 10) {
                Picker("Remote Host", selection: $selectedHostId) {
                    Text("Choose SSH host…").tag("")
                    ForEach(sshHosts) { h in
                        Text("\(h.label) (\(h.address))").tag(h.id)
                    }
                }
                .frame(width: 260)
                TextField("Remote path", text: $remotePath)
                    .textFieldStyle(.roundedBorder)
                    .font(.system(size: 12, design: .monospaced))
                    .frame(width: 200)
                Button(loading ? "Loading…" : "List Remote") { loadRemote() }
                    .disabled(selectedHostId.isEmpty || loading)
                TextField("New dir", text: $newFolderName)
                    .textFieldStyle(.roundedBorder)
                    .frame(width: 120)
                Button("mkdir") { createRemoteDir() }
                    .disabled(selectedHostId.isEmpty || newFolderName.isEmpty)
                Spacer()
                Text(statusText).font(.system(size: 11)).foregroundStyle(p.muted.swiftUIColor)
            }
            .padding(10)
            .background(p.toolbar.swiftUIColor)
            .overlay(Rectangle().frame(height: 1).foregroundStyle(p.border.swiftUIColor), alignment: .bottom)

            HSplitView {
                // Local Pane
                VStack(alignment: .leading, spacing: 0) {
                    HStack {
                        Text("LOCAL · \(localPath)")
                            .font(.system(size: 11, weight: .semibold, design: .monospaced))
                            .foregroundStyle(p.muted.swiftUIColor)
                        Spacer()
                        Button("Up") {
                            localPath = URL(fileURLWithPath: localPath).deletingLastPathComponent().path
                            loadLocal()
                        }
                    }
                    .padding(8)
                    .background(p.panel.swiftUIColor)
                    List(localEntries, id: \.self) { name in
                        Text(name)
                            .font(.system(size: 12, design: .monospaced))
                            .listRowBackground(p.canvas.swiftUIColor)
                    }
                    .scrollContentBackground(.hidden)
                }
                .background(p.canvas.swiftUIColor)

                // Remote Pane
                VStack(alignment: .leading, spacing: 0) {
                    HStack {
                        Text("REMOTE SFTP · \(remotePath)")
                            .font(.system(size: 11, weight: .semibold, design: .monospaced))
                            .foregroundStyle(p.brandEmerald.swiftUIColor)
                        Spacer()
                    }
                    .padding(8)
                    .background(p.panel.swiftUIColor)
                    List(remoteEntries) { entry in
                        HStack {
                            Image(systemName: entry.isDir ? "folder.fill" : "doc")
                                .foregroundStyle(entry.isDir ? p.brandEmerald.swiftUIColor : p.muted.swiftUIColor)
                            Text(entry.name)
                                .font(.system(size: 12, design: .monospaced))
                            Spacer()
                            Text(entry.mode).font(.system(size: 10, design: .monospaced)).foregroundStyle(p.muted.swiftUIColor)
                            Text("\(entry.size) B").font(.system(size: 10, design: .monospaced)).foregroundStyle(p.muted.swiftUIColor)
                            if !entry.isDir {
                                Button("rm") { removeRemote(entry) }.font(.system(size: 10))
                            }
                        }
                        .onTapGesture(count: 2) {
                            if entry.isDir {
                                remotePath = entry.path
                                loadRemote()
                            }
                        }
                        .listRowBackground(p.canvas.swiftUIColor)
                    }
                    .scrollContentBackground(.hidden)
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
                TextField("Rule label", text: $label).textFieldStyle(.roundedBorder).frame(width: 140)
                Picker("", selection: $hostId) {
                    Text("Bastion…").tag("")
                    ForEach(sshHosts) { h in Text(h.label).tag(h.id) }
                }.frame(width: 140)
                Picker("", selection: $direction) {
                    ForEach(TunnelDirectionKind.allCases, id: \.self) { d in Text(d.rawValue).tag(d) }
                }.frame(width: 110)
                TextField("Bind", text: $bindPort).textFieldStyle(.roundedBorder).frame(width: 68)
                if direction != .dynamicSocks5 {
                    TextField("Target host", text: $targetHost).textFieldStyle(.roundedBorder).frame(width: 130)
                    TextField("Port", text: $targetPort).textFieldStyle(.roundedBorder).frame(width: 68)
                }
                Button("Add Rule") {
                    guard !label.isEmpty, !hostId.isEmpty, let bp = UInt16(bindPort) else { return }
                    let env = state.hosts.first(where: { $0.id == hostId })?.environment ?? .default
                    state.addTunnel(PortForwardRule(hostId: hostId, label: label, direction: direction, bindPort: bp, targetHost: targetHost, targetPort: UInt16(targetPort) ?? 0, environment: env))
                    label = ""
                }
                .buttonStyle(.borderedProminent)
                .tint(p.brandEmerald.swiftUIColor)
                Spacer()
            }
            .padding(10)
            .background(p.toolbar.swiftUIColor)
            .overlay(Rectangle().frame(height: 1).foregroundStyle(p.border.swiftUIColor), alignment: .bottom)

            if state.tunnels.isEmpty {
                emptyPlaceholder("No Port Forwarding rules yet. Create a Local (-L) or Dynamic SOCKS5 (-D) rule above.")
            } else {
                List(state.tunnels) { rule in
                    HStack {
                        Circle().fill(rule.active ? p.brandEmerald.swiftUIColor : p.subtle.swiftUIColor).frame(width: 8, height: 8)
                        VStack(alignment: .leading) {
                            Text(rule.label).font(.system(size: 13, weight: .semibold))
                            Text("\(rule.direction.rawValue) · \(rule.bindEndpoint) → \(rule.targetEndpoint)")
                                .font(.system(size: 11, design: .monospaced)).foregroundStyle(p.muted.swiftUIColor)
                            if let err = rule.lastError {
                                Text(err).font(.system(size: 10)).foregroundStyle(EnvironmentTier.production.accentHex.swiftUIColor)
                            }
                        }
                        Spacer()
                        Text("RX \(rule.bytesRx)B · TX \(rule.bytesTx)B · \(rule.activeConnections) conn")
                            .font(.system(size: 10, design: .monospaced)).foregroundStyle(p.muted.swiftUIColor)
                        Button(rule.active ? "Stop" : "Start") { state.toggleTunnel(id: rule.id) }
                        Button("Delete", role: .destructive) { state.deleteTunnel(id: rule.id) }
                    }
                    .listRowBackground(p.canvas.swiftUIColor)
                }
                .scrollContentBackground(.hidden)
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
                TextField("Identity label", text: $label).textFieldStyle(.roundedBorder).frame(width: 170)
                Picker("", selection: $kind) {
                    Text("Ed25519").tag("ed25519")
                    Text("RSA").tag("rsa")
                    Text("Password").tag("password")
                }.frame(width: 110)
                TextField("Default user", text: $username).textFieldStyle(.roundedBorder).frame(width: 120)
                SecureField("Secret / PEM (OS Keychain)", text: $secret).textFieldStyle(.roundedBorder)
                Button("Add Key") {
                    guard !label.isEmpty else { return }
                    state.addKeychainEntry(KeychainEntry(label: label, kind: kind, defaultUsername: username), secret: secret)
                    label = ""; username = ""; secret = ""
                }
                .buttonStyle(.borderedProminent).tint(p.brandEmerald.swiftUIColor)
            }
            .padding(10)
            .background(p.toolbar.swiftUIColor)
            .overlay(Rectangle().frame(height: 1).foregroundStyle(p.border.swiftUIColor), alignment: .bottom)

            if state.keychainItems.isEmpty {
                emptyPlaceholder("No Keychain items yet. Secrets are stored exclusively in macOS Keychain (ThisDeviceOnly).")
            } else {
                List(state.keychainItems) { item in
                    HStack {
                        Image(systemName: "key.fill").foregroundStyle(p.brandEmerald.swiftUIColor)
                        VStack(alignment: .leading) {
                            Text(item.label).font(.system(size: 13, weight: .semibold))
                            Text("\(item.kind.uppercased()) · \(item.defaultUsername.isEmpty ? "any user" : item.defaultUsername)")
                                .font(.system(size: 11, design: .monospaced)).foregroundStyle(p.muted.swiftUIColor)
                        }
                        Spacer()
                        Button("Delete", role: .destructive) { state.deleteKeychainEntry(id: item.id) }
                    }
                    .listRowBackground(p.canvas.swiftUIColor)
                }
                .scrollContentBackground(.hidden)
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
                TextField("Snippet name", text: $name).textFieldStyle(.roundedBorder).frame(width: 180)
                TextField("Command template…", text: $bodyText).textFieldStyle(.roundedBorder).font(.system(size: 12, design: .monospaced))
                Button("Save Snippet") {
                    guard !name.isEmpty, !bodyText.isEmpty else { return }
                    state.addSnippet(SnippetItem(name: name, body: bodyText))
                    name = ""; bodyText = ""
                }
                .buttonStyle(.borderedProminent).tint(p.brandEmerald.swiftUIColor)
            }
            .padding(10)
            .background(p.toolbar.swiftUIColor)
            .overlay(Rectangle().frame(height: 1).foregroundStyle(p.border.swiftUIColor), alignment: .bottom)

            if state.snippets.isEmpty {
                emptyPlaceholder("No Snippets saved yet. Add reusable shell commands above.")
            } else {
                List(state.snippets) { s in
                    HStack {
                        VStack(alignment: .leading) {
                            Text(s.name).font(.system(size: 13, weight: .semibold))
                            Text(s.body).font(.system(size: 11, design: .monospaced)).foregroundStyle(p.muted.swiftUIColor)
                        }
                        Spacer()
                        Button("Delete", role: .destructive) { state.deleteSnippet(id: s.id) }
                    }
                    .listRowBackground(p.canvas.swiftUIColor)
                }
                .scrollContentBackground(.hidden)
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
                TextField("Workspace name", text: $name).textFieldStyle(.roundedBorder).frame(width: 180)
                Picker("Primary", selection: $primaryId) {
                    ForEach(state.hosts) { h in Text(h.label).tag(h.id) }
                }.frame(width: 180)
                Picker("Split", selection: $secondaryId) {
                    Text("Single Pane").tag("")
                    ForEach(state.hosts) { h in Text(h.label).tag(h.id) }
                }.frame(width: 180)
                Button("Save Layout") {
                    guard !name.isEmpty, !primaryId.isEmpty else { return }
                    let ids = secondaryId.isEmpty ? [primaryId] : [primaryId, secondaryId]
                    state.addWorkspace(SavedWorkspace(name: name, hostIds: ids))
                    name = ""
                }
                .buttonStyle(.borderedProminent).tint(p.brandEmerald.swiftUIColor)
                Spacer()
            }
            .padding(10)
            .background(p.toolbar.swiftUIColor)
            .overlay(Rectangle().frame(height: 1).foregroundStyle(p.border.swiftUIColor), alignment: .bottom)

            if state.workspaces.isEmpty {
                emptyPlaceholder("No saved Workspaces yet. Pair two hosts into a reusable split-pane layout.")
            } else {
                List(state.workspaces) { ws in
                    HStack {
                        VStack(alignment: .leading) {
                            Text(ws.name).font(.system(size: 13, weight: .semibold))
                            Text("\(ws.hostIds.count) pane(s)").font(.system(size: 11)).foregroundStyle(p.muted.swiftUIColor)
                        }
                        Spacer()
                        Button("Launch") { state.openWorkspace(ws) }
                        Button("Delete", role: .destructive) { state.deleteWorkspace(id: ws.id) }
                    }
                    .listRowBackground(p.canvas.swiftUIColor)
                }
                .scrollContentBackground(.hidden)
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
                Text("Pinned TOFU SHA-256 Host Fingerprints").font(.system(size: 12, weight: .semibold))
                Spacer()
                Button("Refresh") { state.loadKnownHosts() }
            }
            .padding(10)
            .background(p.toolbar.swiftUIColor)
            .overlay(Rectangle().frame(height: 1).foregroundStyle(p.border.swiftUIColor), alignment: .bottom)

            if state.knownHosts.isEmpty {
                emptyPlaceholder("No SSH host keys pinned yet. Keys are recorded automatically on first SSH connect.")
            } else {
                List(state.knownHosts) { item in
                    HStack {
                        VStack(alignment: .leading) {
                            Text("\(item.host):\(item.port)").font(.system(size: 13, weight: .semibold, design: .monospaced))
                            Text(item.fingerprint).font(.system(size: 11, design: .monospaced)).foregroundStyle(p.muted.swiftUIColor)
                        }
                        Spacer()
                        Button("Forget", role: .destructive) { state.removeKnownHost(item) }
                    }
                    .listRowBackground(p.canvas.swiftUIColor)
                }
                .scrollContentBackground(.hidden)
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
                Text("Organizations, Nested Teams & Incoming Invitations")
                    .font(.system(size: 14, weight: .semibold))
                Spacer()
                Button(state.account == nil ? "Sign In…" : "Refresh") {
                    if state.account == nil { state.accountModalVisible = true }
                    else { state.refreshCloudAccount() }
                }
            }

            if state.account == nil {
                emptyPlaceholder("Sign in with Google or Email/Password to access Organization Vaults, nested Teams, and incoming invitations.")
            } else {
                if !state.incomingInvitations.isEmpty {
                    VStack(alignment: .leading, spacing: 6) {
                        Text("INCOMING INVITATIONS").font(.system(size: 10, weight: .semibold)).foregroundStyle(p.muted.swiftUIColor)
                        ForEach(state.incomingInvitations) { inv in
                            HStack {
                                VStack(alignment: .leading) {
                                    Text("\(inv.targetName) (\(inv.kind.uppercased()) · \(inv.role))").font(.system(size: 13, weight: .semibold))
                                    Text(inv.email).font(.system(size: 11, design: .monospaced)).foregroundStyle(p.muted.swiftUIColor)
                                }
                                Spacer()
                                Button("Decline") { state.declineInvitation(inv) }
                                Button("Accept") { state.acceptInvitation(inv) }
                                    .buttonStyle(.borderedProminent).tint(p.brandEmerald.swiftUIColor)
                            }
                            .padding(10)
                            .background(p.toolbar.swiftUIColor)
                            .clipShape(RoundedRectangle(cornerRadius: 6))
                        }
                    }
                }

                HStack(alignment: .top, spacing: 14) {
                    VStack(alignment: .leading, spacing: 6) {
                        Text("ORGANIZATIONS").font(.system(size: 10, weight: .semibold)).foregroundStyle(p.muted.swiftUIColor)
                        ForEach(state.orgs) { org in
                            Button {
                                state.selectOrg(org.id)
                            } label: {
                                HStack {
                                    Text(org.name).font(.system(size: 13, weight: state.selectedOrgId == org.id ? .semibold : .regular))
                                    Spacer()
                                    Text(org.role.uppercased()).font(.system(size: 10)).foregroundStyle(p.brandEmerald.swiftUIColor)
                                }
                                .padding(8)
                                .background(state.selectedOrgId == org.id ? p.activeTab.swiftUIColor : p.toolbar.swiftUIColor)
                                .clipShape(RoundedRectangle(cornerRadius: 6))
                            }
                            .buttonStyle(.plain)
                        }
                        if state.orgs.isEmpty {
                            Text("No organizations yet.").font(.system(size: 12)).foregroundStyle(p.muted.swiftUIColor)
                        }
                    }
                    .frame(width: 240)

                    VStack(alignment: .leading, spacing: 6) {
                        Text("NESTED TEAMS").font(.system(size: 10, weight: .semibold)).foregroundStyle(p.muted.swiftUIColor)
                        ForEach(flattenedTeams(state.orgTeams), id: \.team.id) { item in
                            HStack(spacing: 6) {
                                Text(item.team.name)
                                    .font(.system(size: 12))
                                    .padding(.leading, CGFloat(item.depth * 18))
                                Spacer()
                            }
                            .padding(.vertical, 6)
                            .padding(.horizontal, 10)
                            .background(p.toolbar.swiftUIColor)
                            .clipShape(RoundedRectangle(cornerRadius: 5))
                        }
                        if state.orgTeams.isEmpty {
                            Text("No teams in this organization yet.").font(.system(size: 12)).foregroundStyle(p.muted.swiftUIColor)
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
        var result: [(CloudTeamSummary, Int)] = []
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

@MainActor
private func emptyPlaceholder(_ message: String) -> some View {
    VStack {
        Spacer()
        Text(message)
            .font(.system(size: 12))
            .foregroundStyle(Color(white: 0.56))
            .multilineTextAlignment(.center)
            .padding(24)
        Spacer()
    }
    .frame(maxWidth: .infinity, maxHeight: .infinity)
}
#endif
