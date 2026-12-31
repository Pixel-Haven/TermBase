import SwiftUI
import TermBaseKit

/// iOS & iPadOS 2026 universal SwiftUI shell over shared `TermBaseKit` + `libtb_ffi.a`,
/// matching macOS, Linux, and Windows with a persistent Vault/Org switcher, modern Account sheet,
/// live Hosts directory, and Extra Keys terminal accessory bar.
public struct MobileRootView: View {
    @Bindable public var state: TermBaseAppState
    @State private var selectedHostId: String?
    @State private var stickyCtrl = false
    @State private var stickyAlt = false
    @State private var showAccountSheet = false
    @State private var originDraft = ""
    @State private var showSelfHost = false
    @State private var commandDraft = ""
    @Environment(\.openURL) private var openURL

    public init(state: TermBaseAppState) {
        self.state = state
    }

    private var activeHost: SavedHost? {
        state.hosts.first(where: { $0.id == selectedHostId }) ?? state.hosts.first
    }

    public var body: some View {
        let p = state.palette
        NavigationSplitView {
            VStack(spacing: 0) {
                ScrollView {
                    VStack(alignment: .leading, spacing: 14) {
                        // Breadcrumb bar when inside a group
                        if let activeGid = state.activeGroupId {
                            let crumbs = state.groupBreadcrumbs(for: activeGid)
                            ScrollView(.horizontal, showsIndicators: false) {
                                HStack(spacing: 6) {
                                    Button {
                                        state.activeGroupId = nil
                                    } label: {
                                        Label("All Hosts", systemImage: "square.grid.2x2")
                                            .font(.system(size: 12, weight: .semibold))
                                            .foregroundStyle(p.brandEmerald.swiftUIColor)
                                    }
                                    .buttonStyle(.plain)
                                    ForEach(crumbs) { g in
                                        Image(systemName: "chevron.right")
                                            .font(.system(size: 9))
                                            .foregroundStyle(p.subtle.swiftUIColor)
                                        Button(g.name) {
                                            state.activeGroupId = g.id
                                        }
                                        .buttonStyle(.plain)
                                        .font(.system(size: 12, weight: g.id == activeGid ? .bold : .medium))
                                        .foregroundStyle(g.id == activeGid ? p.text.swiftUIColor : p.muted.swiftUIColor)
                                    }
                                }
                            }
                        }

                        // Termius-style Groups Card Grid
                        let visibleGroups = state.subgroups(in: state.activeGroupId)
                        if !visibleGroups.isEmpty {
                            Text("GROUPS (\(visibleGroups.count))")
                                .font(.system(size: 11, weight: .semibold))
                                .foregroundStyle(p.muted.swiftUIColor)
                            LazyVGrid(columns: [GridItem(.adaptive(minimum: 150), spacing: 10)], spacing: 10) {
                                ForEach(visibleGroups) { group in
                                    Button {
                                        state.activeGroupId = group.id
                                    } label: {
                                        HStack(spacing: 10) {
                                            ZStack {
                                                RoundedRectangle(cornerRadius: 8, style: .continuous)
                                                    .fill((group.environment?.accentHex.swiftUIColor ?? p.brandEmerald.swiftUIColor).opacity(0.16))
                                                    .frame(width: 32, height: 32)
                                                Image(systemName: "folder.fill")
                                                    .font(.system(size: 14))
                                                    .foregroundStyle(group.environment?.accentHex.swiftUIColor ?? p.brandEmerald.swiftUIColor)
                                            }
                                            VStack(alignment: .leading, spacing: 2) {
                                                Text(group.name)
                                                    .font(.system(size: 13.5, weight: .semibold))
                                                    .foregroundStyle(p.text.swiftUIColor)
                                                    .lineLimit(1)
                                                Text("\(state.recursiveHostCount(in: group.id)) hosts")
                                                    .font(.system(size: 11))
                                                    .foregroundStyle(p.muted.swiftUIColor)
                                            }
                                            Spacer(minLength: 2)
                                        }
                                        .padding(10)
                                        .background(p.canvas.swiftUIColor)
                                        .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).stroke(p.border.swiftUIColor, lineWidth: 1))
                                        .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
                                    }
                                    .buttonStyle(.plain)
                                }
                            }
                        }

                        // Termius-style Hosts Card Grid
                        let visibleHosts = state.hostsInCurrentGroup()
                        Text("HOSTS (\(visibleHosts.count))")
                            .font(.system(size: 11, weight: .semibold))
                            .foregroundStyle(p.muted.swiftUIColor)
                        LazyVGrid(columns: [GridItem(.adaptive(minimum: 165), spacing: 10)], spacing: 10) {
                            ForEach(visibleHosts) { host in
                                mobileHostCard(host: host, p: p)
                            }
                        }
                    }
                    .padding(12)
                }
                .background(p.panel.swiftUIColor)

                // Always-displayed bottom Vault Switcher + User / Sign In Card
                VStack(spacing: 8) {
                    Divider().overlay(p.border.swiftUIColor)
                    Menu {
                        Button("All Vaults") {
                            state.selectWorkspace(scope: "all", name: "All Vaults", role: .owner)
                        }
                        Section(state.primaryServerDisplayName) {
                            Button("Personal Vault") {
                                state.selectWorkspace(scope: "personal", name: "Personal Vault", role: .owner)
                            }
                            ForEach(state.orgs.filter { $0.serverId == nil }, id: \.uniqueKey) { org in
                                Button("\(org.name) (\(org.role))") {
                                    state.selectWorkspace(scope: org.vaultScope, name: org.name, role: VaultRole(rawValue: org.role.capitalized) ?? .member)
                                }
                            }
                        }
                        ForEach(state.linkedServers) { srv in
                            Section(srv.reachable ? srv.label : "\(srv.label) (\(srv.reachabilityLabel))") {
                                if srv.includePersonalVault && srv.signedIn {
                                    Button("Personal Vault (\(srv.label))") {
                                        state.selectWorkspace(scope: srv.scopedVaultId("personal"), name: "Personal (\(srv.label))", role: .owner)
                                    }
                                }
                                ForEach(state.orgs.filter { $0.serverId == srv.id }, id: \.uniqueKey) { org in
                                    Button("\(org.name) (\(org.role))") {
                                        state.selectWorkspace(scope: org.vaultScope, name: org.name, role: VaultRole(rawValue: org.role.capitalized) ?? .member)
                                    }
                                }
                            }
                        }
                        Divider()
                        Button("Account & Cloud Sync…") { showAccountSheet = true }
                    } label: {
                        HStack(spacing: 8) {
                            Image(systemName: "lock.shield")
                                .font(.system(size: 12, weight: .semibold))
                                .foregroundStyle(p.brandEmerald.swiftUIColor)
                            Text(state.activeVaultName)
                                .font(.system(size: 12.5, weight: .semibold))
                                .foregroundStyle(p.text.swiftUIColor)
                            Spacer()
                            Image(systemName: "chevron.up.chevron.down")
                                .font(.system(size: 10))
                                .foregroundStyle(p.muted.swiftUIColor)
                        }
                        .padding(.horizontal, 12)
                        .padding(.vertical, 9)
                        .background(p.canvas.swiftUIColor)
                        .overlay(RoundedRectangle(cornerRadius: 9).stroke(p.border.swiftUIColor, lineWidth: 1))
                        .clipShape(RoundedRectangle(cornerRadius: 9))
                    }

                    Button { showAccountSheet = true } label: {
                        HStack(spacing: 10) {
                            ZStack {
                                Circle()
                                    .fill(p.brandEmerald.swiftUIColor.opacity(0.16))
                                    .frame(width: 30, height: 30)
                                Image(systemName: state.account == nil ? "person" : "person.fill")
                                    .font(.system(size: 13))
                                    .foregroundStyle(p.brandEmerald.swiftUIColor)
                            }
                            VStack(alignment: .leading, spacing: 1) {
                                Text(state.account?.email ?? "Sign in to TermBase")
                                    .font(.system(size: 12.5, weight: .semibold))
                                    .foregroundStyle(p.text.swiftUIColor)
                                    .lineLimit(1)
                                Text(state.account == nil ? "Sync encrypted vaults & teams" : "Synced · End-to-end encrypted")
                                    .font(.system(size: 11))
                                    .foregroundStyle(p.muted.swiftUIColor)
                                    .lineLimit(1)
                            }
                            Spacer()
                            Image(systemName: "chevron.right")
                                .font(.system(size: 11, weight: .semibold))
                                .foregroundStyle(p.muted.swiftUIColor)
                        }
                        .padding(10)
                        .background(p.canvas.swiftUIColor)
                        .overlay(RoundedRectangle(cornerRadius: 10).stroke(p.border.swiftUIColor, lineWidth: 1))
                        .clipShape(RoundedRectangle(cornerRadius: 10))
                    }
                    .buttonStyle(.plain)
                }
                .padding(12)
                .background(p.toolbar.swiftUIColor)
            }
            .navigationTitle("TermBase")
            .toolbar {
                ToolbarItemGroup {
                    Button {
                        showAccountSheet = true
                    } label: {
                        Image(systemName: state.account == nil ? "person.crop.circle" : "person.crop.circle.fill")
                    }
                    .accessibilityLabel("Account and Cloud Sync")

                    Button {
                        state.themeMode = state.themeMode == .dark ? .light : .dark
                    } label: {
                        Image(systemName: state.themeMode == .dark ? "sun.max" : "moon")
                    }
                    .accessibilityLabel(state.themeMode == .dark ? "Switch to Light Mode" : "Switch to Dark Mode")
                }
            }
        } detail: {
            terminalDetail(p: p)
        }
        .preferredColorScheme(state.themeMode == .dark ? .dark : .light)
        .tint(p.brandEmerald.swiftUIColor)
        .sheet(isPresented: $showAccountSheet) {
            mobileAccountSheet(p: p)
        }
    }

    @ViewBuilder
    private func mobileHostCard(host: SavedHost, p: TermBasePalette) -> some View {
        let isSel = selectedHostId == host.id
        let hex = host.protocolKind.badgeColorHex
        let protoColor = Color(
            red: Double((hex >> 16) & 0xFF) / 255.0,
            green: Double((hex >> 8) & 0xFF) / 255.0,
            blue: Double(hex & 0xFF) / 255.0
        )
        let portText = host.port > 0 ? ":\(String(host.port))" : ""
        Button {
            selectedHostId = host.id
        } label: {
            VStack(alignment: .leading, spacing: 8) {
                HStack(spacing: 8) {
                    ZStack {
                        RoundedRectangle(cornerRadius: 7, style: .continuous)
                            .fill(protoColor.opacity(0.18))
                            .frame(width: 28, height: 28)
                        Image(systemName: host.protocolKind.systemImage)
                            .font(.system(size: 12.5, weight: .semibold))
                            .foregroundStyle(protoColor)
                    }
                    Spacer()
                    Circle()
                        .fill(host.environment.accentHex.swiftUIColor)
                        .frame(width: 7, height: 7)
                }
                VStack(alignment: .leading, spacing: 2) {
                    Text(host.label)
                        .font(.system(size: 13.5, weight: .semibold))
                        .foregroundStyle(p.text.swiftUIColor)
                        .fixedSize(horizontal: false, vertical: true)
                    Text("\(host.protocolKind.badgeCode) · \(host.address)\(portText)")
                        .font(.system(size: 11, design: .monospaced))
                        .foregroundStyle(p.muted.swiftUIColor)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            .padding(11)
            .frame(maxWidth: .infinity, minHeight: 74, alignment: .leading)
            .background(isSel ? p.activeTab.swiftUIColor : p.canvas.swiftUIColor)
            .overlay(
                RoundedRectangle(cornerRadius: 10, style: .continuous)
                    .stroke(isSel ? p.brandEmerald.swiftUIColor : p.border.swiftUIColor, lineWidth: isSel ? 1.5 : 1)
            )
            .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
        }
        .buttonStyle(.plain)
    }

    @ViewBuilder
    private func terminalDetail(p: TermBasePalette) -> some View {
        let host = activeHost
        let env = host?.environment ?? .local
        VStack(spacing: 0) {
            HStack(spacing: 8) {
                Circle()
                    .fill(env.accentHex.swiftUIColor)
                    .frame(width: 7, height: 7)
                Text("\(host?.label ?? "Local Shell") · \(host?.address ?? "localhost")")
                    .font(.system(size: 12, weight: .semibold, design: .monospaced))
                    .foregroundStyle(env == .local ? p.text.swiftUIColor : .white)
                Spacer()
                Text(env == .production ? "Safe Mode Guard" : env.badgeTitle)
                    .font(.system(size: 10.5, weight: .semibold, design: .monospaced))
                    .foregroundStyle(env == .local ? p.muted.swiftUIColor : .white.opacity(0.9))
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 9)
            .background(env == .local ? p.toolbar.swiftUIColor : env.bannerHex.swiftUIColor)
            .overlay(Rectangle().frame(height: 1).foregroundStyle(p.border.swiftUIColor), alignment: .bottom)

            ScrollView {
                VStack(alignment: .leading, spacing: 8) {
                    Text("\(host?.username.isEmpty == false ? host!.username : "user")@\(host?.address ?? "localhost")")
                        .font(.system(size: 12.5, weight: .semibold, design: .monospaced))
                        .foregroundStyle(p.brandEmerald.swiftUIColor)
                    Text("Ready for native SSH, SFTP, and RDP sessions.")
                        .font(.system(size: 12.5, design: .monospaced))
                        .foregroundStyle(p.muted.swiftUIColor)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(14)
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
                .padding(.horizontal, 10)
                .padding(.vertical, 7)
            }
            .background(p.panel.swiftUIColor)
            .overlay(Rectangle().frame(height: 1).foregroundStyle(p.border.swiftUIColor), alignment: .top)
        }
    }

    @ViewBuilder
    private func mobileAccountSheet(p: TermBasePalette) -> some View {
        VStack(spacing: 18) {
            HStack {
                Spacer()
                Button { showAccountSheet = false } label: {
                    Image(systemName: "xmark")
                        .font(.system(size: 12, weight: .semibold))
                        .foregroundStyle(p.muted.swiftUIColor)
                        .frame(width: 28, height: 28)
                        .background(p.toolbar.swiftUIColor)
                        .clipShape(Circle())
                }
                .buttonStyle(.plain)
            }

            VStack(spacing: 8) {
                Image(systemName: "terminal.fill")
                    .font(.system(size: 28))
                    .foregroundStyle(p.brandEmerald.swiftUIColor)
                    .frame(width: 52, height: 52)
                    .background(p.canvas.swiftUIColor)
                    .overlay(RoundedRectangle(cornerRadius: 14).stroke(p.brandEmerald.swiftUIColor.opacity(0.4), lineWidth: 1))
                    .clipShape(RoundedRectangle(cornerRadius: 14))
                Text(state.account == nil ? "Sign in to TermBase" : (state.account?.displayName ?? "Account"))
                    .font(.system(size: 20, weight: .bold))
                    .foregroundStyle(p.text.swiftUIColor)
                Text(state.account?.email ?? "Sync encrypted hosts, keys, and team vaults across your devices.")
                    .font(.system(size: 13))
                    .foregroundStyle(p.muted.swiftUIColor)
                    .multilineTextAlignment(.center)
            }

            if state.account == nil {
                VStack(spacing: 10) {
                    Button {
                        if let u = state.beginOAuthSignIn(provider: "google") { openURL(u) }
                    } label: {
                        Text("Continue with Google")
                            .font(.system(size: 14, weight: .semibold))
                            .foregroundStyle(Color(white: 0.08))
                            .frame(maxWidth: .infinity)
                            .frame(height: 44)
                            .background(Color(white: 0.95))
                            .clipShape(RoundedRectangle(cornerRadius: 10))
                    }
                    .buttonStyle(.plain)

                    Button {
                        if let u = state.beginOAuthSignIn(provider: nil) { openURL(u) }
                    } label: {
                        Label("Continue with Email or Passkey", systemImage: "envelope.fill")
                            .font(.system(size: 14, weight: .semibold))
                            .foregroundStyle(p.text.swiftUIColor)
                            .frame(maxWidth: .infinity)
                            .frame(height: 44)
                            .background(p.canvas.swiftUIColor)
                            .overlay(RoundedRectangle(cornerRadius: 10).stroke(p.border.swiftUIColor, lineWidth: 1))
                            .clipShape(RoundedRectangle(cornerRadius: 10))
                    }
                    .buttonStyle(.plain)
                }
            } else {
                Button("Sign Out", role: .destructive) {
                    state.signOut()
                    showAccountSheet = false
                }
                .frame(maxWidth: .infinity)
                .frame(height: 42)
                .background(p.canvas.swiftUIColor)
                .overlay(RoundedRectangle(cornerRadius: 10).stroke(p.border.swiftUIColor, lineWidth: 1))
                .clipShape(RoundedRectangle(cornerRadius: 10))
            }

            DisclosureGroup("Self-hosted server", isExpanded: $showSelfHost) {
                HStack(spacing: 8) {
                    TextField("https://termbase.company.internal", text: $originDraft)
                        .textFieldStyle(.plain)
                        .font(.system(size: 13, design: .monospaced))
                        .padding(.horizontal, 10)
                        .frame(height: 36)
                        .background(p.canvas.swiftUIColor)
                        .overlay(RoundedRectangle(cornerRadius: 8).stroke(p.border.swiftUIColor, lineWidth: 1))
                        .clipShape(RoundedRectangle(cornerRadius: 8))
                    Button("Connect") { _ = state.switchServerOrigin(originDraft) }
                        .padding(.horizontal, 12)
                        .frame(height: 36)
                        .background(p.brandEmerald.swiftUIColor)
                        .foregroundStyle(Color(white: 0.06))
                        .font(.system(size: 13, weight: .semibold))
                        .clipShape(RoundedRectangle(cornerRadius: 8))
                }
                .padding(.top, 8)
            }
            .font(.system(size: 12.5, weight: .medium))
            .foregroundStyle(p.muted.swiftUIColor)

            Spacer()
        }
        .padding(20)
        .background(p.panel.swiftUIColor)
        .onAppear { originDraft = state.serverOrigin }
    }

    @ViewBuilder
    private func extraKey(_ label: String, active: Bool = false, action: @escaping () -> Void = {}) -> some View {
        let p = state.palette
        Button(action: action) {
            Text(label)
                .font(.system(size: 12, weight: .medium, design: .monospaced))
                .foregroundStyle(active ? p.brandEmerald.swiftUIColor : p.text.swiftUIColor)
                .padding(.horizontal, 11)
                .padding(.vertical, 6)
                .background(p.toolbar.swiftUIColor)
                .overlay(RoundedRectangle(cornerRadius: 7).stroke(active ? p.brandEmerald.swiftUIColor : p.border.swiftUIColor, lineWidth: 1))
                .clipShape(RoundedRectangle(cornerRadius: 7))
        }
        .buttonStyle(.plain)
    }
}
