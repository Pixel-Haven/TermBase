import Foundation
import Observation

#if canImport(LocalAuthentication)
import LocalAuthentication
#endif

@MainActor
@Observable
public final class TermBaseAppState {
    public nonisolated static let appVersion = "0.1.0"
    public nonisolated static let oauthClientId = "termbase-macos"
    public nonisolated static let oauthRedirectURI = "app.termbase://oauth/callback"

    public var themeMode: TermBaseThemeMode = .dark {
        didSet {
            UserDefaults.standard.set(themeMode.rawValue, forKey: "termbase.themeMode")
        }
    }
    public var serverOrigin: String = "https://api.termbase.app"
    public var isSelfHosted: Bool = false
    public var activeVaultScope: String = "personal"
    public var activeVaultName: String = "Personal Vault"
    public var activeVaultRole: VaultRole = .owner
    public var activeSection: SidebarSection = .hosts
    public var searchQuery: String = ""
    public var selectedHostID: String = ""
    public var activeTabID: String = "vaults"
    public var sidebarVisible: Bool = true {
        didSet {
            UserDefaults.standard.set(sidebarVisible, forKey: "termbase.sidebarVisible")
        }
    }
    public var showCommandBar: Bool = false
    public var broadcastEnabled: Bool = false {
        didSet {
            if broadcastEnabled { showCommandBar = true }
        }
    }
    private var localShellCounter: Int = 0
    public var aiComposerVisible: Bool = false
    public var mcpSheetVisible: Bool = false
    public var commandPaletteVisible: Bool = false
    public var accountModalVisible: Bool = false
    public var newHostSheetVisible: Bool = false
    public var newGroupSheetVisible: Bool = false
    public var importSheetVisible: Bool = false
    public var editingHost: SavedHost?
    public var inspectingHost: SavedHost?
    public var editingGroup: SavedGroup?
    public var keychainEditorVisible: Bool = false
    public var editingKeychainItem: KeychainEntry?
    public var preselectedKeychainKind: String = "password"
    public var inspectingKeychainItem: KeychainEntry?
    public var tunnelEditorVisible: Bool = false
    public var editingTunnel: PortForwardRule?
    public var inspectingTunnel: PortForwardRule?
    public var snippetEditorVisible: Bool = false
    public var editingSnippet: SnippetItem?
    public var inspectingSnippet: SnippetItem?
    public var workspaceEditorVisible: Bool = false
    public var editingWorkspace: SavedWorkspace?
    public var inspectingWorkspace: SavedWorkspace?
    public var inspectingKnownHost: KnownHostItem?
    public var activeGroupId: String? = nil
    public var hostsViewMode: HostsViewMode = .cards {
        didSet {
            UserDefaults.standard.set(hostsViewMode.rawValue, forKey: "termbase.hostsViewMode")
        }
    }
    public var pendingSafeModeChallenge: SafeModeChallengeInfo?
    public var pendingSafeModeAction: (@MainActor () -> Void)?
    public var otaState: OtaUpdateState = .idle
    public var updateStatus: TermBaseUpdateStatus = .idle
    public var isCheckingForUpdates: Bool = false
    public var updateSheetVisible: Bool = false
    public var isInstallingUpdate: Bool = false
    public var autoCheckUpdates: Bool = true {
        didSet {
            UserDefaults.standard.set(autoCheckUpdates, forKey: "termbase.autoCheckUpdates")
        }
    }
    public let hookRunner = TermBaseHookRunner()
    public var syncStatusText: String = "Local Vault"
    public var showCloseWindowConfirm: Bool = false
    public var statusToast: String?

    public var openTabs: [OpenTab] = []
    public var groups: [SavedGroup] = []
    public var hosts: [SavedHost] = []
    public var hostRevision: [String: Int] = [:]
    public var tunnels: [PortForwardRule] = []
    public var keychainItems: [KeychainEntry] = []
    public var snippets: [SnippetItem] = []
    public var workspaces: [SavedWorkspace] = []
    public var knownHosts: [KnownHostItem] = []
    public var serialPorts: [SerialPortItem] = []

    // Cloud / Account / Org / Team / Invitations
    public var authProviders: AuthProvidersInfo = AuthProvidersInfo(google: true, password: true)
    public var accessToken: String?
    public var refreshToken: String?
    public var account: CloudAccountInfo?
    public var orgs: [CloudOrgSummary] = []
    public var selectedOrgId: String?
    public var orgTeams: [CloudTeamSummary] = []
    public var allTeams: [CloudTeamSummary] = []
    public var incomingInvitations: [CloudIncomingInvitation] = []
    public var syncScopes: [CloudSyncScopeInfo] = []
    public var linkedServers: [LinkedServerInfo] = []
    public var cloudLoading: Bool = false
    public var cloudError: String?
    public var syncSessionExpired: Bool = false
    public var pendingOAuthState: String?
    public var pendingOAuthVerifier: String?
    public var pendingOAuthServerId: String?

    public var primaryServerDisplayName: String {
        if !isSelfHosted { return "TermBase Cloud" }
        return URL(string: serverOrigin)?.host ?? serverOrigin
    }

    public func displayName(forVaultScope scope: String) -> String {
        let s = scope.isEmpty ? "personal" : scope
        if s == "all" { return "All Vaults" }
        if s == "personal" { return "Personal Vault" }
        if let org = orgs.first(where: { $0.vaultScope == s }) {
            return org.serverLabel.map { "Org · \(org.name) (\($0))" } ?? "Org · \(org.name)"
        }
        let teamsPool = allTeams.isEmpty ? orgTeams : allTeams
        if let team = teamsPool.first(where: { $0.vaultScope == s }) {
            return team.serverLabel.map { "Team · \(team.name) (\($0))" } ?? "Team · \(team.name)"
        }
        if s.hasPrefix("server:"), let r = s.range(of: "::") {
            let sid = String(s[s.index(s.startIndex, offsetBy: 7) ..< r.lowerBound])
            let wire = String(s[r.upperBound...])
            let srvName = linkedServers.first(where: { $0.id == sid })?.label ?? "Self-Hosted"
            if wire == "personal" { return "Personal Vault (\(srvName))" }
            return "\(srvName) · \(wire)"
        }
        return s
    }
    private var syncRecordVersions: [String: Int64] = [:]
    private var lastRegisteredAccountId: String?
    private var isApplyingCloudSync: Bool = false
    private var syncInFlight: Bool = false
    private var pendingAutoSyncTask: Task<Void, Never>?
    private var periodicSyncTask: Task<Void, Never>?
    private var dirtySyncKeys: [String: Int64] = [:]
    private var pendingDeleteKeys: [String: (gen: Int64, scope: String)] = [:]
    private var localEditGen: Int64 = 0
    private var lastPersistedGroups: [SavedGroup] = []
    private var lastPersistedHosts: [SavedHost] = []
    private var lastPersistedKeychain: [KeychainEntry] = []
    private var lastPersistedTunnels: [PortForwardRule] = []
    private var lastPersistedSnippets: [SnippetItem] = []
    private var lastPersistedWorkspaces: [SavedWorkspace] = []

    public var isSignedIn: Bool {
        if let tok = accessToken, !tok.isEmpty { return true }
        return false
    }

    // AI Composer state
    public var aiProvider: String = "cloudflare"
    public var aiBaseUrl: String = ""
    public var aiLoading: Bool = false
    public var aiResult: AiComposeResult?
    public var aiError: String?

    // Active runtime handles (guaranteed teardown on close / quit)
    private var activeTunnelHandles: [String: NativeTunnelHandle] = [:]
    private let vaultPath: String
    private let isCustomTestVault: Bool

    public init(vaultPath: String? = nil) {
        self.isCustomTestVault = (vaultPath != nil)
        self.vaultPath = vaultPath ?? NativeStorage.defaultPath()
        if !self.isCustomTestVault {
            _ = self.migrateAllLegacyAppleKeychainItems(silent: true)
        }
        loadVault()
        loadSyncDirtyState()
        _ = promoteDirectHostSecretsIntoKeychain()
        loadKnownHosts()
        self.serialPorts = NativeSerial.listPorts()
        if let savedTheme = UserDefaults.standard.string(forKey: "termbase.themeMode"),
           let parsedTheme = TermBaseThemeMode(rawValue: savedTheme)
        {
            self.themeMode = parsedTheme
        }
        if UserDefaults.standard.object(forKey: "termbase.sidebarVisible") != nil {
            self.sidebarVisible = UserDefaults.standard.bool(forKey: "termbase.sidebarVisible")
        }
        if UserDefaults.standard.object(forKey: "termbase.autoCheckUpdates") != nil {
            self.autoCheckUpdates = UserDefaults.standard.bool(forKey: "termbase.autoCheckUpdates")
        }
        if let savedView = UserDefaults.standard.string(forKey: "termbase.hostsViewMode"),
           let parsedView = HostsViewMode(rawValue: savedView)
        {
            self.hostsViewMode = parsedView
        }
        if let savedOrigin = UserDefaults.standard.string(forKey: "termbase.serverOrigin"),
           savedOrigin.hasPrefix("https://")
        {
            self.serverOrigin = savedOrigin
            self.isSelfHosted = savedOrigin != "https://api.termbase.app"
        }
        // Pre-populate cached/default auth providers before frame 0 so Google button doesn't jump
        if let provData = UserDefaults.standard.data(forKey: "termbase.authProviders.\(self.serverOrigin)"),
           let cachedProv = try? JSONDecoder().decode(AuthProvidersInfo.self, from: provData)
        {
            self.authProviders = cachedProv
        } else {
            self.authProviders = AuthProvidersInfo(google: !self.isSelfHosted, password: true)
        }
        if let savedToken = self.loadVaultSecret(
            account: "oauth-access-token",
            namespace: "cloud",
            legacyService: "app.termbase.cloud"
        ), !savedToken.isEmpty {
            self.accessToken = savedToken
            self.refreshToken = self.loadVaultSecret(
                account: "oauth-refresh-token",
                namespace: "cloud",
                legacyService: "app.termbase.cloud"
            )
            self.syncStatusText = "Signed in (tb1)"
            self.restoreCachedCloudProfile()
        }
        if !self.isCustomTestVault {
            self.startPeriodicCloudSyncLoop()
        }
    }

    private func startPeriodicCloudSyncLoop() {
        periodicSyncTask?.cancel()
        periodicSyncTask = Task { @MainActor [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(45))
                guard !Task.isCancelled, let self else { break }
                guard self.isSignedIn, !self.syncSessionExpired, !self.cloudLoading else { continue }
                self.refreshCloudAccount(interactive: false)
            }
        }
    }

    // MARK: - Self-Contained AES-256-GCM Secret Vault (Zero OS Keychain Dependency)

    @discardableResult
    private func saveVaultSecret(_ value: String, account: String, namespace: String = "host-secrets") -> Bool {
        NativeSecretVault.set(value, account: account, namespace: namespace, vaultPath: vaultPath)
    }

    private func loadVaultSecret(
        account: String,
        namespace: String = "host-secrets",
        legacyService: String = "app.termbase.host-secrets"
    ) -> String? {
        if let value = NativeSecretVault.get(account: account, namespace: namespace, vaultPath: vaultPath), !value.isEmpty {
            return value
        }
        // One-time silent migration from legacy Apple Keychain entries into TermBase's
        // self-contained AES-256-GCM vault so existing passwords/tokens keep working without re-entry.
        if let legacy = KeychainHygiene.loadSecret(account: account, service: legacyService), !legacy.isEmpty {
            if NativeSecretVault.set(legacy, account: account, namespace: namespace, vaultPath: vaultPath) {
                KeychainHygiene.deleteSecret(account: account, service: legacyService)
            }
            return legacy
        }
        return nil
    }

    private func deleteVaultSecret(
        account: String,
        namespace: String = "host-secrets",
        legacyService: String = "app.termbase.host-secrets"
    ) {
        NativeSecretVault.delete(account: account, namespace: namespace, vaultPath: vaultPath)
        if !isCustomTestVault {
            KeychainHygiene.deleteSecret(account: account, service: legacyService)
        }
    }

    /// Immediately sweeps EVERY legacy TermBase entry out of macOS Apple Keychain into
    /// TermBase's own AES-256-GCM vault (`secrets.tbvault`), verifies each write, and purges
    /// the Apple Keychain copy so zero third-party Keychain dependencies remain.
    @discardableResult
    public func migrateAllLegacyAppleKeychainItems(silent: Bool = false) -> Int {
        let vPath = vaultPath
        let count = KeychainHygiene.migrateAndPurgeLegacyItems { service, account, value in
            let namespace: String
            switch service {
            case "app.termbase.cloud":
                namespace = "cloud"
            case "app.termbase.ai":
                namespace = "ai"
            case "app.termbase.device-keys":
                namespace = "device-keys"
            default:
                namespace = "host-secrets"
            }
            guard NativeSecretVault.set(value, account: account, namespace: namespace, vaultPath: vPath),
                  NativeSecretVault.get(account: account, namespace: namespace, vaultPath: vPath) == value
            else {
                return false
            }
            return true
        }
        let promoted = promoteDirectHostSecretsIntoKeychain()
        if !silent {
            if count > 0 || promoted > 0 {
                var parts: [String] = []
                if count > 0 { parts.append("\(count) Apple Keychain item(s) moved to TermBase Vault") }
                if promoted > 0 { parts.append("\(promoted) host credential(s) added to TermBase Keychain") }
                showToast(parts.joined(separator: " · "))
            } else {
                showToast("All secrets are already inside TermBase's encrypted vault (0 in Apple Keychain)")
            }
        }
        return count + promoted
    }

    /// Promotes any standalone direct host password/key (`host:<id>:password` / `host:<id>:key`)
    /// into a visible reusable `KeychainEntry` inside TermBase's own Keychain page, deduplicating
    /// identical `(kind, username, secret)` entries across hosts cleanly.
    @discardableResult
    public func promoteDirectHostSecretsIntoKeychain() -> Int {
        var createdCount = 0
        var linkedAny = false

        func findOrCreateIdentity(kind: String, username: String, fallbackLabel: String, secret: String, vaultScope: String) -> String? {
            let normScope = vaultScope.isEmpty ? "personal" : vaultScope
            let normSecret = kind == "password" ? secret : secret.trimmingCharacters(in: .whitespacesAndNewlines)
            if let existing = keychainItems.first(where: { entry in
                let entryScope = entry.vaultId.isEmpty ? "personal" : entry.vaultId
                guard entryScope == normScope else { return false }
                guard let stored = NativeSecretVault.get(account: "key:\(entry.id)", namespace: "host-secrets", vaultPath: vaultPath) else { return false }
                if kind == "password" {
                    return entry.kind == "password"
                        && stored == normSecret
                        && (entry.defaultUsername.isEmpty || username.isEmpty || entry.defaultUsername.caseInsensitiveCompare(username) == .orderedSame)
                } else {
                    return entry.kind != "password"
                        && stored.trimmingCharacters(in: .whitespacesAndNewlines) == normSecret
                }
            }) {
                return existing.id
            }
            let baseName: String
            if !username.isEmpty {
                baseName = "\(username) (\(kind == "password" ? "Password" : kind.uppercased()))"
            } else {
                baseName = "\(fallbackLabel) (\(kind == "password" ? "Password" : kind.uppercased()))"
            }
            var candidate = baseName
            var suffix = 2
            while keychainItems.contains(where: { $0.label.caseInsensitiveCompare(candidate) == .orderedSame }) {
                candidate = "\(baseName) \(suffix)"
                suffix += 1
            }
            let entry = KeychainEntry(
                vaultId: vaultScope.isEmpty ? "personal" : vaultScope,
                label: candidate,
                kind: kind,
                defaultUsername: username
            )
            guard saveVaultSecret(secret, account: "key:\(entry.id)") else { return nil }
            keychainItems.append(entry)
            createdCount += 1
            return entry.id
        }

        for idx in hosts.indices {
            let host = hosts[idx]
            let existingKcId = host.keychainItemId
            let hasValidKc = existingKcId.map { id in keychainItems.contains(where: { $0.id == id }) } ?? false
            if hasValidKc { continue }

            let pwAccount = "host:\(host.id):password"
            if let pw = loadVaultSecret(account: pwAccount), !pw.isEmpty,
               let kcId = findOrCreateIdentity(
                   kind: "password",
                   username: host.username,
                   fallbackLabel: host.label,
                   secret: pw,
                   vaultScope: host.vaultId
               )
            {
                hosts[idx].keychainItemId = kcId
                deleteVaultSecret(account: pwAccount)
                linkedAny = true
                continue
            }

            let keyAccount = "host:\(host.id):key"
            if let pem = loadVaultSecret(account: keyAccount), !pem.isEmpty {
                let detectedKind = pem.contains("RSA PRIVATE KEY") ? "rsa" : (pem.contains("EC PRIVATE KEY") ? "ecdsa" : "ed25519")
                if let kcId = findOrCreateIdentity(
                    kind: detectedKind,
                    username: host.username,
                    fallbackLabel: host.label,
                    secret: pem,
                    vaultScope: host.vaultId
                ) {
                    hosts[idx].keychainItemId = kcId
                    deleteVaultSecret(account: keyAccount)
                    linkedAny = true
                }
            }
        }

        if linkedAny || createdCount > 0 {
            saveVault()
        }
        return createdCount
    }

    public func saveAISecret(_ apiKey: String, provider: String) {
        guard !apiKey.isEmpty else { return }
        saveVaultSecret(apiKey, account: "ai:\(provider)", namespace: "ai")
    }

    private struct CachedCloudProfile: Codable {
        let origin: String
        let account: CloudAccountInfo
        let orgs: [CloudOrgSummary]
        let syncScopes: [CloudSyncScopeInfo]
        let allTeams: [CloudTeamSummary]?
        let linkedServers: [LinkedServerInfo]?
    }

    private func restoreCachedCloudProfile() {
        if let verData = UserDefaults.standard.data(forKey: "termbase.syncRecordVersions"),
           let verMap = try? JSONDecoder().decode([String: Int64].self, from: verData)
        {
            self.syncRecordVersions = verMap
        }
        guard let data = UserDefaults.standard.data(forKey: "termbase.cachedCloudProfile"),
              let cached = try? JSONDecoder().decode(CachedCloudProfile.self, from: data),
              cached.origin == serverOrigin
        else { return }
        self.account = cached.account
        self.orgs = cached.orgs
        self.allTeams = cached.allTeams ?? []
        self.linkedServers = cached.linkedServers ?? []
        if let firstOrg = cached.orgs.first, self.selectedOrgId == nil {
            self.selectedOrgId = firstOrg.id
            self.orgTeams = self.allTeams.filter { $0.organizationId == firstOrg.id }
        }
        self.syncScopes = cached.syncScopes
        self.syncStatusText = "E2EE Synced (tb1)"
    }

    private func saveCachedCloudProfile() {
        guard let acct = account else { return }
        let payload = CachedCloudProfile(
            origin: serverOrigin,
            account: acct,
            orgs: orgs,
            syncScopes: syncScopes,
            allTeams: allTeams,
            linkedServers: linkedServers
        )
        if let data = try? JSONEncoder().encode(payload) {
            UserDefaults.standard.set(data, forKey: "termbase.cachedCloudProfile")
        }
        if let verData = try? JSONEncoder().encode(syncRecordVersions) {
            UserDefaults.standard.set(verData, forKey: "termbase.syncRecordVersions")
        }
        persistVaultNamesDirectory()
    }

    /// Writes non-secret vault scope display names (`vault_names.json`) next to `vault.json`
    /// so `termbase mcp serve` and CLI tools resolve human-readable Org & Team vault names.
    private func persistVaultNamesDirectory() {
        var map: [String: [String: String]] = [
            "personal": ["name": "Personal Vault", "kind": "personal"]
        ]
        for srv in linkedServers where srv.includePersonalVault {
            let srvTitle = srv.label.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? srv.origin : srv.label
            map[srv.scopedVaultId("personal")] = [
                "name": "Personal Vault (\(srvTitle))",
                "kind": "personal",
                "server_label": srvTitle,
            ]
        }
        for org in orgs {
            var entry: [String: String] = ["name": org.name, "kind": "org", "role": org.role]
            if let sl = org.serverLabel, !sl.isEmpty { entry["server_label"] = sl }
            map[org.vaultScope] = entry
        }
        for team in allTeams {
            var entry: [String: String] = ["name": team.name, "kind": "team", "role": team.role]
            if let sl = team.serverLabel, !sl.isEmpty { entry["server_label"] = sl }
            map[team.vaultScope] = entry
        }
        let dir = URL(fileURLWithPath: vaultPath).deletingLastPathComponent()
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let url = dir.appendingPathComponent("vault_names.json")
        if let data = try? JSONSerialization.data(withJSONObject: map, options: [.prettyPrinted, .sortedKeys]) {
            try? data.write(to: url, options: .atomic)
        }
    }

    private func clearCachedCloudProfile() {
        UserDefaults.standard.removeObject(forKey: "termbase.cachedCloudProfile")
        UserDefaults.standard.removeObject(forKey: "termbase.syncRecordVersions")
        syncRecordVersions = [:]
    }

    public var effectiveWriteVaultScope: String {
        activeVaultScope == "all" ? "personal" : activeVaultScope
    }

    private func matchesActiveVault(_ itemVaultId: String) -> Bool {
        if activeVaultScope == "all" { return true }
        let norm = itemVaultId.isEmpty ? "personal" : itemVaultId
        return norm == activeVaultScope
    }

    public var scopedHosts: [SavedHost] {
        hosts.filter { matchesActiveVault($0.vaultId) }
    }

    public var scopedGroups: [SavedGroup] {
        groups.filter { matchesActiveVault($0.vaultId) }
    }

    public var scopedKeychainItems: [KeychainEntry] {
        keychainItems.filter { matchesActiveVault($0.vaultId) }
    }

    public var scopedTunnels: [PortForwardRule] {
        tunnels.filter { matchesActiveVault($0.vaultId) }
    }

    public var scopedSnippets: [SnippetItem] {
        snippets.filter { matchesActiveVault($0.vaultId) }
    }

    public var scopedWorkspaces: [SavedWorkspace] {
        workspaces.filter { matchesActiveVault($0.vaultId) }
    }

    public func keychainItems(forVaultScope scope: String) -> [KeychainEntry] {
        if scope == "all" { return keychainItems }
        let normTarget = scope.isEmpty ? "personal" : scope
        return keychainItems.filter { ($0.vaultId.isEmpty ? "personal" : $0.vaultId) == normTarget }
    }

    public var palette: TermBasePalette {
        TermBasePalette.forMode(themeMode)
    }

    public var filteredHosts: [SavedHost] {
        let base = scopedHosts
        let q = searchQuery.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if q.isEmpty { return base }
        return base.filter {
            $0.label.lowercased().contains(q)
                || $0.address.lowercased().contains(q)
                || groupDisplayName(for: $0).lowercased().contains(q)
                || $0.protocolKind.rawValue.lowercased().contains(q)
                || $0.tags.contains(where: { $0.lowercased().contains(q) })
        }
    }

    public func groupDisplayName(for host: SavedHost) -> String {
        if let gid = host.groupId, let grp = groups.first(where: { $0.id == gid }) {
            return grp.name
        }
        return host.groupName
    }

    public func resolvedGroupId(for host: SavedHost) -> String? {
        let pool = scopedGroups
        if let gid = host.groupId, !gid.isEmpty {
            if pool.contains(where: { $0.id == gid }) { return gid }
            if let byName = pool.first(where: { $0.name.caseInsensitiveCompare(gid) == .orderedSame }) {
                return byName.id
            }
        }
        let gn = host.groupName.trimmingCharacters(in: .whitespacesAndNewlines)
        if !gn.isEmpty, gn != "General", gn != "Local",
           let byName = pool.first(where: { $0.name.caseInsensitiveCompare(gn) == .orderedSame })
        {
            return byName.id
        }
        return nil
    }

    public func subgroups(in parentId: String?) -> [SavedGroup] {
        let pool = scopedGroups
        let q = searchQuery.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if !q.isEmpty {
            return pool
                .filter { $0.name.lowercased().contains(q) || $0.tags.contains(where: { $0.lowercased().contains(q) }) }
                .sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending }
        }
        return pool
            .filter { $0.parentGroupId == parentId }
            .sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending }
    }

    public func hostsInCurrentGroup() -> [SavedHost] {
        let q = searchQuery.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if !q.isEmpty {
            return filteredHosts
        }
        return scopedHosts.filter { resolvedGroupId(for: $0) == activeGroupId }
    }

    public func recursiveHostCount(in groupId: String) -> Int {
        let poolGroups = scopedGroups
        var visited: Set<String> = [groupId]
        var queue: [String] = [groupId]
        while let current = queue.first {
            queue.removeFirst()
            for child in poolGroups where child.parentGroupId == current && visited.insert(child.id).inserted {
                queue.append(child.id)
            }
        }
        return scopedHosts.filter { host in
            guard let gid = resolvedGroupId(for: host) else { return false }
            return visited.contains(gid)
        }.count
    }

    public func childSubgroupCount(in groupId: String) -> Int {
        scopedGroups.filter { $0.parentGroupId == groupId }.count
    }

    public func groupBreadcrumbs(for groupId: String?) -> [SavedGroup] {
        var trail: [SavedGroup] = []
        var visited: Set<String> = []
        var cur = groupId
        while let cid = cur, visited.insert(cid).inserted,
              let grp = groups.first(where: { $0.id == cid })
        {
            trail.insert(grp, at: 0)
            cur = grp.parentGroupId
        }
        return trail
    }

    public func upsertGroup(_ group: SavedGroup) {
        if let idx = groups.firstIndex(where: { $0.id == group.id }) {
            groups[idx] = group
        } else {
            groups.append(group)
        }
        saveVault()
    }

    public func deleteGroup(id: String) {
        let parentOfDeleted = groups.first(where: { $0.id == id })?.parentGroupId
        groups.removeAll { $0.id == id }
        for idx in groups.indices where groups[idx].parentGroupId == id {
            groups[idx].parentGroupId = parentOfDeleted
        }
        for idx in hosts.indices where resolvedGroupId(for: hosts[idx]) == id {
            hosts[idx].groupId = parentOfDeleted
            hosts[idx].groupName = parentOfDeleted.flatMap { pid in groups.first(where: { $0.id == pid })?.name } ?? "General"
        }
        if activeGroupId == id {
            activeGroupId = parentOfDeleted
        }
        saveVault()
    }

    public func moveHost(_ hostId: String, toGroupId targetGroupId: String?) {
        guard let idx = hosts.firstIndex(where: { $0.id == hostId }) else { return }
        let previousGroupId = resolvedGroupId(for: hosts[idx])
        if previousGroupId == targetGroupId { return }
        let label = hosts[idx].label
        hosts[idx].groupId = targetGroupId
        if let targetGroupId, let grp = groups.first(where: { $0.id == targetGroupId }) {
            hosts[idx].groupName = grp.name
            saveVault()
            showToast("Moved \"\(label)\" into \(grp.name)")
        } else {
            hosts[idx].groupName = hosts[idx].protocolKind == .localPty ? "Local" : "General"
            saveVault()
            showToast("Moved \"\(label)\" to All Hosts")
        }
    }

    @discardableResult
    public func duplicateHost(
        _ hostId: String,
        intoGroupId targetGroupId: String? = nil,
        useSourceGroup: Bool = true
    ) -> SavedHost? {
        guard var source = hosts.first(where: { $0.id == hostId }) else { return nil }

        // If the source only has legacy direct secrets (not yet linked to a reusable Keychain item),
        // promote the source into Keychain once so original and duplicate share ONE Keychain entry.
        let hasValidSourceKc = source.keychainItemId.map { kid in
            keychainItems.contains(where: { $0.id == kid })
        } ?? false
        if !hasValidSourceKc {
            let hasDirectPw = !(loadVaultSecret(account: "host:\(source.id):password") ?? "").isEmpty
            let hasDirectKey = !(loadVaultSecret(account: "host:\(source.id):key") ?? "").isEmpty
            if hasDirectPw || hasDirectKey {
                _ = promoteDirectHostSecretsIntoKeychain()
                if let refreshed = hosts.first(where: { $0.id == hostId }) {
                    source = refreshed
                }
            }
        }

        let effectiveGroupId = useSourceGroup ? resolvedGroupId(for: source) : targetGroupId
        let effectiveGroupName: String
        if let gid = effectiveGroupId, let grp = groups.first(where: { $0.id == gid }) {
            effectiveGroupName = grp.name
        } else {
            effectiveGroupName = source.protocolKind == .localPty ? "Local" : "General"
        }

        let baseLabel = source.label.trimmingCharacters(in: .whitespacesAndNewlines)
        let candidateBase = baseLabel.isEmpty ? "Host" : baseLabel
        var newLabel = "\(candidateBase) Copy"
        var suffix = 2
        while hosts.contains(where: {
            resolvedGroupId(for: $0) == effectiveGroupId
                && $0.label.caseInsensitiveCompare(newLabel) == .orderedSame
        }) {
            newLabel = "\(candidateBase) Copy \(suffix)"
            suffix += 1
        }

        let newId = "host-\(UUID().uuidString.prefix(8).lowercased())"
        let copy = SavedHost(
            id: newId,
            vaultId: source.vaultId,
            groupId: effectiveGroupId,
            label: newLabel,
            username: source.username,
            address: source.address,
            port: source.port,
            protocolKind: source.protocolKind,
            environment: source.environment,
            safeMode: source.safeMode,
            groupName: effectiveGroupName,
            jumpSummary: source.jumpSummary,
            keychainItemId: source.keychainItemId,
            tags: source.tags,
            favorite: source.favorite,
            notes: source.notes,
            agentForwarding: source.agentForwarding,
            keepaliveSeconds: source.keepaliveSeconds,
            preConnectHook: source.preConnectHook,
            postDisconnectHook: source.postDisconnectHook,
            rdpConfig: source.rdpConfig
        )
        hosts.append(copy)

        // Reuse the linked Keychain entry without duplicating it; only fall back to direct
        // secret copy if the source could not be linked to a Keychain entry.
        if (copy.keychainItemId ?? "").isEmpty {
            if let pw = loadVaultSecret(account: "host:\(source.id):password"), !pw.isEmpty {
                saveVaultSecret(pw, account: "host:\(newId):password")
            }
            if let pem = loadVaultSecret(account: "host:\(source.id):key"), !pem.isEmpty {
                saveVaultSecret(pem, account: "host:\(newId):key")
            }
        }

        selectedHostID = newId
        saveVault()
        if let gid = effectiveGroupId, let grp = groups.first(where: { $0.id == gid }), !useSourceGroup {
            showToast("Duplicated \"\(source.label)\" into \(grp.name)")
        } else {
            showToast("Duplicated \"\(source.label)\" as \"\(newLabel)\"")
        }
        return copy
    }

    private func ensureNamedGroupExists(named rawName: String, env: EnvironmentTier? = nil) -> SavedGroup? {
        let trimmed = rawName.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty, trimmed != "General", trimmed != "Local" else { return nil }
        if let existing = groups.first(where: { $0.id == trimmed || $0.name.caseInsensitiveCompare(trimmed) == .orderedSame }) {
            return existing
        }
        let created = SavedGroup(
            id: "grp-\(UUID().uuidString.prefix(8).lowercased())",
            vaultId: effectiveWriteVaultScope,
            parentGroupId: nil,
            name: trimmed,
            environment: env
        )
        groups.append(created)
        return created
    }

    public var hasActiveRemoteSessions: Bool {
        openTabs.contains { tab in
            if case let .terminal(hostID) = tab.kind {
                return hosts.first(where: { $0.id == hostID })?.protocolKind != .localPty
            }
            return false
        } || !activeTunnelHandles.isEmpty
    }

    // MARK: - Local Atomic `0600` Persistence (`tb-storage`)

    public func loadVault() {
        let doc = NativeStorage.loadJSON(path: vaultPath) ?? [:]
        groups = ((doc["groups"] as? [[String: Any]]) ?? []).compactMap(SavedGroup.fromRustDict)
        let loadedHosts = ((doc["hosts"] as? [[String: Any]]) ?? []).compactMap(SavedHost.fromRustDict)
        if loadedHosts.isEmpty {
            let local = SavedHost(
                id: "local-shell",
                label: "Local Shell",
                username: NSUserName(),
                address: "localhost",
                port: 0,
                protocolKind: .localPty,
                environment: .local,
                safeMode: .off,
                groupName: "Local",
                jumpSummary: "Unix openpty"
            )
            hosts = [local]
            selectedHostID = local.id
        } else {
            hosts = loadedHosts.map { host in
                var h = host
                if let gid = h.groupId, !gid.isEmpty {
                    if let grp = groups.first(where: { $0.id == gid }) {
                        h.groupName = grp.name
                    } else if let created = ensureNamedGroupExists(named: gid, env: h.environment) {
                        h.groupId = created.id
                        h.groupName = created.name
                    } else {
                        h.groupId = nil
                    }
                }
                return h
            }
            selectedHostID = hosts.first?.id ?? ""
        }
        tunnels = ((doc["tunnels"] as? [[String: Any]]) ?? []).compactMap { PortForwardRule.fromRustDict($0, hosts: hosts) }
        keychainItems = ((doc["keychain_items"] as? [[String: Any]]) ?? []).compactMap(KeychainEntry.fromRustDict)
        snippets = ((doc["snippets"] as? [[String: Any]]) ?? []).compactMap(SnippetItem.fromRustDict)
        workspaces = ((doc["workspaces"] as? [[String: Any]]) ?? []).compactMap(SavedWorkspace.fromRustDict)
        snapshotLastPersistedVault()
    }

    private func snapshotLastPersistedVault() {
        lastPersistedGroups = groups
        lastPersistedHosts = hosts
        lastPersistedKeychain = keychainItems
        lastPersistedTunnels = tunnels
        lastPersistedSnippets = snippets
        lastPersistedWorkspaces = workspaces
    }

    private var syncDirtyFileURL: URL {
        URL(fileURLWithPath: vaultPath).deletingLastPathComponent().appendingPathComponent("sync_dirty.json")
    }

    private func loadSyncDirtyState() {
        guard let data = try? Data(contentsOf: syncDirtyFileURL),
              let root = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any]
        else { return }
        if let g = (root["gen"] as? NSNumber)?.int64Value {
            localEditGen = max(localEditGen, g)
        }
        if let d = root["dirty"] as? [String: NSNumber] {
            for (k, v) in d { dirtySyncKeys[k] = v.int64Value }
        }
        if let del = root["deletes"] as? [String: [String: Any]] {
            for (k, obj) in del {
                let dg = (obj["gen"] as? NSNumber)?.int64Value ?? (localEditGen + 1)
                let sc = (obj["scope"] as? String).flatMap { $0.isEmpty ? nil : $0 } ?? "personal"
                pendingDeleteKeys[k] = (gen: dg, scope: sc)
            }
        }
    }

    private func saveSyncDirtyState() {
        var delDict: [String: [String: Any]] = [:]
        for (k, v) in pendingDeleteKeys {
            delDict[k] = ["gen": v.gen, "scope": v.scope]
        }
        let payload: [String: Any] = [
            "gen": localEditGen,
            "dirty": dirtySyncKeys,
            "deletes": delDict,
        ]
        guard let data = try? JSONSerialization.data(withJSONObject: payload) else { return }
        try? FileManager.default.createDirectory(at: syncDirtyFileURL.deletingLastPathComponent(), withIntermediateDirectories: true)
        try? data.write(to: syncDirtyFileURL, options: .atomic)
    }

    private func recordLocalVaultDiff() {
        var anyMarked = false
        func diff<T: Equatable>(
            kind: String,
            previous: [T],
            current: [T],
            id: (T) -> String,
            scope: (T) -> String,
            skip: (T) -> Bool = { _ in false }
        ) {
            var prevById: [String: T] = [:]
            for item in previous where !skip(item) { prevById[id(item)] = item }
            var seen = Set<String>()
            for item in current where !skip(item) {
                let rid = id(item)
                seen.insert(rid)
                let key = "\(kind)|\(rid)"
                if let prev = prevById[rid] {
                    if prev != item {
                        localEditGen += 1
                        dirtySyncKeys[key] = localEditGen
                        pendingDeleteKeys.removeValue(forKey: key)
                        anyMarked = true
                    }
                } else {
                    localEditGen += 1
                    dirtySyncKeys[key] = localEditGen
                    pendingDeleteKeys.removeValue(forKey: key)
                    anyMarked = true
                }
            }
            for (rid, prev) in prevById where !seen.contains(rid) {
                let key = "\(kind)|\(rid)"
                let sc = scope(prev).isEmpty ? "personal" : scope(prev)
                localEditGen += 1
                pendingDeleteKeys[key] = (gen: localEditGen, scope: sc)
                dirtySyncKeys.removeValue(forKey: key)
                anyMarked = true
            }
        }

        diff(kind: "group", previous: lastPersistedGroups, current: groups, id: { $0.id }, scope: { $0.vaultId })
        diff(kind: "host", previous: lastPersistedHosts, current: hosts, id: { $0.id }, scope: { $0.vaultId }, skip: { $0.protocolKind == .localPty })
        diff(kind: "keychain_item", previous: lastPersistedKeychain, current: keychainItems, id: { $0.id }, scope: { $0.vaultId })
        diff(kind: "tunnel_rule", previous: lastPersistedTunnels, current: tunnels, id: { $0.id }, scope: { $0.vaultId })
        diff(kind: "snippet", previous: lastPersistedSnippets, current: snippets, id: { $0.id }, scope: { $0.vaultId })
        diff(kind: "workspace", previous: lastPersistedWorkspaces, current: workspaces, id: { $0.id }, scope: { $0.vaultId })

        if anyMarked {
            saveSyncDirtyState()
        }
    }

    public func isRecordLocallyDirty(kind: String, id: String) -> Bool {
        dirtySyncKeys["\(kind)|\(id)"] != nil
    }

    public func isRecordPendingDelete(kind: String, id: String) -> Bool {
        pendingDeleteKeys["\(kind)|\(id)"] != nil
    }

    public func saveVault() {
        if !isApplyingCloudSync {
            recordLocalVaultDiff()
        }
        snapshotLastPersistedVault()
        let doc: [String: Any] = [
            "schema_version": 1,
            "core_version": Self.appVersion,
            "vaults": [
                [
                    "id": "personal",
                    "name": "Personal Vault",
                    "scope": ["type": "personal"],
                    "role": "owner",
                    "policy": ["key_sync": true, "hook_sync": false, "session_log_sync": false],
                ]
            ],
            "groups": groups.map { $0.toRustDict() },
            "hosts": hosts.map { $0.toRustDict() },
            "keychain_items": keychainItems.map { $0.toRustDict() },
            "tunnels": tunnels.map { $0.toRustDict() },
            "snippets": snippets.map { $0.toRustDict() },
            "workspaces": workspaces.map { $0.toRustDict() },
        ]
        if NativeStorage.saveJSON(doc, path: vaultPath) {
            if accessToken == nil {
                syncStatusText = "Local Vault"
            } else if !isApplyingCloudSync && !syncSessionExpired && !isCustomTestVault {
                pendingAutoSyncTask?.cancel()
                pendingAutoSyncTask = Task { @MainActor [weak self] in
                    try? await Task.sleep(for: .milliseconds(600))
                    guard !Task.isCancelled, let self, self.isSignedIn, !self.syncSessionExpired else { return }
                    if self.syncScopes.isEmpty {
                        self.refreshCloudAccount()
                    } else {
                        self.syncAllVaults()
                    }
                }
            }
        } else {
            showToast("Failed to persist vault.json")
        }
    }

    public func upsertHost(_ host: SavedHost, password: String? = nil, keyPem: String? = nil) {
        var resolved = host
        if let gid = resolved.groupId, !gid.isEmpty {
            if let existingGrp = groups.first(where: { $0.id == gid }) {
                resolved.groupName = existingGrp.name
            } else if let created = ensureNamedGroupExists(named: gid, env: resolved.environment) {
                resolved.groupId = created.id
                resolved.groupName = created.name
            } else {
                resolved.groupId = nil
            }
        } else if let created = ensureNamedGroupExists(named: resolved.groupName, env: resolved.environment) {
            resolved.groupId = created.id
            resolved.groupName = created.name
        }
        if let idx = hosts.firstIndex(where: { $0.id == resolved.id }) {
            hosts[idx] = resolved
        } else {
            hosts.append(resolved)
        }
        if let password, !password.isEmpty {
            let hostScope = resolved.vaultId.isEmpty ? "personal" : resolved.vaultId
            if let existingKcId = resolved.keychainItemId,
               let kcIdx = keychainItems.firstIndex(where: { $0.id == existingKcId }),
               keychainItems[kcIdx].kind == "password",
               NativeSecretVault.get(account: "key:\(existingKcId)", namespace: "host-secrets", vaultPath: vaultPath) == password
            {
                // Identical to currently linked Keychain password — reuse without duplicating.
                deleteVaultSecret(account: "host:\(resolved.id):password")
            } else if let existingMatch = keychainItems.first(where: { entry in
                let entryScope = entry.vaultId.isEmpty ? "personal" : entry.vaultId
                return entryScope == hostScope
                    && entry.kind == "password"
                    && (entry.defaultUsername.isEmpty || resolved.username.isEmpty || entry.defaultUsername.caseInsensitiveCompare(resolved.username) == .orderedSame)
                    && NativeSecretVault.get(account: "key:\(entry.id)", namespace: "host-secrets", vaultPath: vaultPath) == password
            }) {
                resolved.keychainItemId = existingMatch.id
                if let hIdx = hosts.firstIndex(where: { $0.id == resolved.id }) {
                    hosts[hIdx].keychainItemId = existingMatch.id
                }
                deleteVaultSecret(account: "host:\(resolved.id):password")
            } else if let existingKcId = resolved.keychainItemId,
                      let kcIdx = keychainItems.firstIndex(where: { $0.id == existingKcId }),
                      keychainItems[kcIdx].kind == "password",
                      hosts.filter({ $0.keychainItemId == existingKcId && $0.id != resolved.id }).isEmpty
            {
                _ = saveVaultSecret(password, account: "key:\(existingKcId)")
                deleteVaultSecret(account: "host:\(resolved.id):password")
            } else {
                let kcLabel = resolved.username.isEmpty ? "\(resolved.label) (Password)" : "\(resolved.username) (Password)"
                let entry = KeychainEntry(
                    vaultId: resolved.vaultId,
                    label: kcLabel,
                    kind: "password",
                    defaultUsername: resolved.username
                )
                if saveVaultSecret(password, account: "key:\(entry.id)") {
                    keychainItems.append(entry)
                    resolved.keychainItemId = entry.id
                    if let hIdx = hosts.firstIndex(where: { $0.id == resolved.id }) {
                        hosts[hIdx].keychainItemId = entry.id
                    }
                    deleteVaultSecret(account: "host:\(resolved.id):password")
                } else if !saveVaultSecret(password, account: "host:\(resolved.id):password") {
                    showToast("Warning: TermBase encrypted vault could not save host password")
                }
            }
        }
        if let keyPem, !keyPem.isEmpty {
            let trimmedPem = keyPem.trimmingCharacters(in: .whitespacesAndNewlines)
            let hostScope = resolved.vaultId.isEmpty ? "personal" : resolved.vaultId
            let detectedKind = trimmedPem.contains("RSA PRIVATE KEY") ? "rsa" : (trimmedPem.contains("EC PRIVATE KEY") ? "ecdsa" : "ed25519")
            if let existingKcId = resolved.keychainItemId,
               let kcIdx = keychainItems.firstIndex(where: { $0.id == existingKcId }),
               keychainItems[kcIdx].kind != "password",
               NativeSecretVault.get(account: "key:\(existingKcId)", namespace: "host-secrets", vaultPath: vaultPath)?.trimmingCharacters(in: .whitespacesAndNewlines) == trimmedPem
            {
                // Identical to currently linked Keychain private key — reuse without duplicating.
                deleteVaultSecret(account: "host:\(resolved.id):key")
            } else if let existingMatch = keychainItems.first(where: { entry in
                let entryScope = entry.vaultId.isEmpty ? "personal" : entry.vaultId
                return entryScope == hostScope
                    && entry.kind != "password"
                    && NativeSecretVault.get(account: "key:\(entry.id)", namespace: "host-secrets", vaultPath: vaultPath)?.trimmingCharacters(in: .whitespacesAndNewlines) == trimmedPem
            }) {
                resolved.keychainItemId = existingMatch.id
                if let hIdx = hosts.firstIndex(where: { $0.id == resolved.id }) {
                    hosts[hIdx].keychainItemId = existingMatch.id
                }
                deleteVaultSecret(account: "host:\(resolved.id):key")
            } else if let existingKcId = resolved.keychainItemId,
                      let kcIdx = keychainItems.firstIndex(where: { $0.id == existingKcId }),
                      keychainItems[kcIdx].kind != "password",
                      hosts.filter({ $0.keychainItemId == existingKcId && $0.id != resolved.id }).isEmpty
            {
                _ = saveVaultSecret(trimmedPem, account: "key:\(existingKcId)")
                deleteVaultSecret(account: "host:\(resolved.id):key")
            } else {
                let entry = KeychainEntry(
                    vaultId: resolved.vaultId,
                    label: "\(resolved.label) (\(detectedKind.uppercased()))",
                    kind: detectedKind,
                    defaultUsername: resolved.username
                )
                if saveVaultSecret(trimmedPem, account: "key:\(entry.id)") {
                    keychainItems.append(entry)
                    resolved.keychainItemId = entry.id
                    if let hIdx = hosts.firstIndex(where: { $0.id == resolved.id }) {
                        hosts[hIdx].keychainItemId = entry.id
                    }
                    deleteVaultSecret(account: "host:\(resolved.id):key")
                } else if !saveVaultSecret(trimmedPem, account: "host:\(resolved.id):key") {
                    showToast("Warning: TermBase encrypted vault could not save private key")
                }
            }
        }
        hostRevision[resolved.id] = (hostRevision[resolved.id] ?? 0) + 1
        selectedHostID = resolved.id
        saveVault()
    }

    public func deleteHost(id: String) {
        hosts.removeAll { $0.id == id }
        openTabs.removeAll {
            if case let .terminal(hid) = $0.kind { return hid == id }
            return false
        }
        deleteVaultSecret(account: "host:\(id):password")
        deleteVaultSecret(account: "host:\(id):key")
        saveVault()
    }

    public func hostPassword(for hostID: String) -> String? {
        if let direct = loadVaultSecret(account: "host:\(hostID):password"), !direct.isEmpty {
            return direct
        }
        if let host = hosts.first(where: { $0.id == hostID }),
           let kcId = host.keychainItemId, !kcId.isEmpty,
           let entry = keychainItems.first(where: { $0.id == kcId }),
           entry.kind == "password"
        {
            return loadVaultSecret(account: "key:\(kcId)")
        }
        return nil
    }

    public func hostKeyPem(for hostID: String) -> String? {
        if let direct = loadVaultSecret(account: "host:\(hostID):key"), !direct.isEmpty {
            return direct
        }
        if let host = hosts.first(where: { $0.id == hostID }),
           let kcId = host.keychainItemId, !kcId.isEmpty,
           let entry = keychainItems.first(where: { $0.id == kcId }),
           entry.kind != "password"
        {
            return loadVaultSecret(account: "key:\(kcId)")
        }
        return nil
    }

    @discardableResult
    public func commitImport(_ preview: ImportPreviewResult) -> (hostsAdded: Int, tunnelsAdded: Int) {
        var hostsAdded = 0
        var tunnelsAdded = 0
        var idRemap: [String: String] = [:]

        for incoming in preview.hosts {
            if let existing = hosts.first(where: {
                $0.id == incoming.id
                    || ($0.protocolKind == incoming.protocolKind
                        && $0.address.caseInsensitiveCompare(incoming.address) == .orderedSame
                        && $0.port == incoming.port
                        && $0.username == incoming.username)
            }) {
                idRemap[incoming.id] = existing.id
                continue
            }
            var host = incoming
            host.vaultId = effectiveWriteVaultScope
            hosts.append(host)
            hostsAdded += 1
        }

        for incomingTunnel in preview.tunnels {
            var rule = incomingTunnel
            rule.vaultId = effectiveWriteVaultScope
            if let mappedHostId = idRemap[rule.hostId] {
                rule.hostId = mappedHostId
            }
            let duplicate = tunnels.contains {
                $0.id == rule.id
                    || ($0.hostId == rule.hostId
                        && $0.direction == rule.direction
                        && $0.bindAddress == rule.bindAddress
                        && $0.bindPort == rule.bindPort)
            }
            if !duplicate {
                tunnels.append(rule)
                tunnelsAdded += 1
            }
        }

        if hostsAdded > 0 || tunnelsAdded > 0 {
            if let first = preview.hosts.first {
                selectedHostID = idRemap[first.id] ?? first.id
            }
            saveVault()
            showToast("Imported \(hostsAdded) host(s) & \(tunnelsAdded) tunnel(s) from \(preview.detectedFormatName)")
        } else {
            showToast("All parsed connections already exist in your vault")
        }
        return (hostsAdded, tunnelsAdded)
    }

    public func addTunnel(_ rule: PortForwardRule) {
        upsertTunnel(rule)
    }

    public func upsertTunnel(_ rule: PortForwardRule) {
        if let idx = tunnels.firstIndex(where: { $0.id == rule.id }) {
            let wasActive = tunnels[idx].active
            if wasActive { stopTunnel(id: rule.id) }
            tunnels[idx] = rule
            showToast("Updated tunnel \"\(rule.label)\"")
        } else {
            tunnels.append(rule)
            showToast("Added tunnel \"\(rule.label)\"")
        }
        saveVault()
    }

    public func deleteTunnel(id: String) {
        stopTunnel(id: id)
        tunnels.removeAll { $0.id == id }
        saveVault()
    }

    public func toggleTunnel(id: String) {
        guard let idx = tunnels.firstIndex(where: { $0.id == id }) else { return }
        if tunnels[idx].active {
            stopTunnel(id: id)
            return
        }
        let rule = tunnels[idx]
        guard let host = hosts.first(where: { $0.id == rule.hostId }) else {
            tunnels[idx].lastError = "Parent host not found"
            return
        }
        let pw = hostPassword(for: host.id)
        let pem = hostKeyPem(for: host.id)
        let targetHost = rule.direction == .dynamicSocks5 ? nil : rule.targetHost
        guard let handle = NativeTunnelHandle(
            host: host.address,
            port: host.port == 0 ? 22 : host.port,
            username: host.username.isEmpty ? NSUserName() : host.username,
            password: pw,
            keyPem: pem,
            bindAddr: rule.bindEndpoint,
            targetHost: targetHost,
            targetPort: rule.targetPort
        ) else {
            tunnels[idx].lastError = "Could not start tunnel runtime"
            return
        }
        activeTunnelHandles[id] = handle
        tunnels[idx].active = true
        tunnels[idx].lastError = nil
    }

    public func stopTunnel(id: String) {
        activeTunnelHandles.removeValue(forKey: id)
        if let idx = tunnels.firstIndex(where: { $0.id == id }) {
            tunnels[idx].active = false
            tunnels[idx].activeConnections = 0
        }
    }

    public func refreshTunnelStats() {
        for idx in tunnels.indices where tunnels[idx].active {
            guard let handle = activeTunnelHandles[tunnels[idx].id] else { continue }
            let st = handle.stats()
            tunnels[idx].bytesRx = st.bytesRx
            tunnels[idx].bytesTx = st.bytesTx
            tunnels[idx].activeConnections = st.activeConnections
            tunnels[idx].lastError = st.error
        }
    }

    public func teardownAllRuntimeResources() {
        hookRunner.teardownAll(wait: true)
        activeTunnelHandles.removeAll()
        for idx in tunnels.indices {
            tunnels[idx].active = false
            tunnels[idx].activeConnections = 0
        }
    }

    public func addSnippet(_ snippet: SnippetItem) {
        upsertSnippet(snippet)
    }

    public func upsertSnippet(_ snippet: SnippetItem) {
        if let idx = snippets.firstIndex(where: { $0.id == snippet.id }) {
            snippets[idx] = snippet
            showToast("Updated snippet \"\(snippet.name)\"")
        } else {
            snippets.append(snippet)
            showToast("Saved snippet \"\(snippet.name)\"")
        }
        saveVault()
    }

    public func duplicateSnippet(id: String) {
        guard let src = snippets.first(where: { $0.id == id }) else { return }
        let copy = SnippetItem(
            vaultId: src.vaultId,
            name: "\(src.name) Copy",
            folder: src.folder,
            body: src.body,
            executeImmediately: src.executeImmediately,
            tags: src.tags
        )
        snippets.append(copy)
        saveVault()
        showToast("Duplicated snippet \"\(src.name)\"")
    }

    public func deleteSnippet(id: String) {
        snippets.removeAll { $0.id == id }
        saveVault()
    }

    public func keychainSecret(for id: String) -> String? {
        loadVaultSecret(account: "key:\(id)")
    }

    public func hostsUsingKeychain(id: String) -> [SavedHost] {
        hosts.filter { $0.keychainItemId == id }
    }

    public func addKeychainEntry(_ entry: KeychainEntry, secret: String?) {
        upsertKeychainEntry(entry, secret: secret)
    }

    public func upsertKeychainEntry(_ entry: KeychainEntry, secret: String?) {
        if let idx = keychainItems.firstIndex(where: { $0.id == entry.id }) {
            keychainItems[idx] = entry
            showToast("Updated identity \"\(entry.label)\"")
        } else {
            keychainItems.append(entry)
            showToast("Saved identity \"\(entry.label)\" in TermBase Vault")
        }
        if let secret, !secret.isEmpty {
            if !saveVaultSecret(secret, account: "key:\(entry.id)") {
                showToast("Warning: Could not encrypt secret into secrets.tbvault")
            }
        }
        saveVault()
    }

    public func duplicateKeychainEntry(id: String) {
        guard let src = keychainItems.first(where: { $0.id == id }) else { return }
        let copy = KeychainEntry(
            vaultId: src.vaultId,
            label: "\(src.label) Copy",
            kind: src.kind,
            defaultUsername: src.defaultUsername,
            publicKeyFingerprint: src.publicKeyFingerprint,
            publicKeyOpenSSH: src.publicKeyOpenSSH,
            hardwareBacked: src.hardwareBacked
        )
        keychainItems.append(copy)
        if let sec = loadVaultSecret(account: "key:\(src.id)"), !sec.isEmpty {
            saveVaultSecret(sec, account: "key:\(copy.id)")
        }
        saveVault()
        showToast("Duplicated identity \"\(src.label)\"")
    }

    public func deleteKeychainEntry(id: String) {
        keychainItems.removeAll { $0.id == id }
        for idx in hosts.indices where hosts[idx].keychainItemId == id {
            hosts[idx].keychainItemId = nil
        }
        deleteVaultSecret(account: "key:\(id)")
        saveVault()
    }

    public func addWorkspace(_ ws: SavedWorkspace) {
        upsertWorkspace(ws)
    }

    public func upsertWorkspace(_ ws: SavedWorkspace) {
        if let idx = workspaces.firstIndex(where: { $0.id == ws.id }) {
            workspaces[idx] = ws
            showToast("Updated workspace \"\(ws.name)\"")
        } else {
            workspaces.append(ws)
            showToast("Saved workspace \"\(ws.name)\"")
        }
        saveVault()
    }

    public func deleteWorkspace(id: String) {
        workspaces.removeAll { $0.id == id }
        saveVault()
    }

    public func openWorkspace(_ ws: SavedWorkspace) {
        guard let firstId = ws.hostIds.first, let first = hosts.first(where: { $0.id == firstId }) else {
            showToast("Workspace hosts no longer exist")
            return
        }
        let secondId = ws.hostIds.count > 1 ? ws.hostIds[1] : nil
        let tabID = "ws-\(ws.id)"
        if !openTabs.contains(where: { $0.id == tabID }) {
            openTabs.append(OpenTab(id: tabID, title: ws.name, kind: .terminal(hostID: first.id), environment: first.environment, splitHostID: secondId))
        }
        activeTabID = tabID
    }

    public func loadKnownHosts() {
        let dir = URL(fileURLWithPath: vaultPath).deletingLastPathComponent()
        var merged: [KnownHostItem] = []

        func parsePinsFile(_ filename: String, proto: String) {
            let url = dir.appendingPathComponent(filename)
            guard let data = try? Data(contentsOf: url),
                  let raw = try? JSONSerialization.jsonObject(with: data)
            else { return }
            let dict: [String: String]
            if let flat = raw as? [String: String] {
                dict = flat
            } else if let wrapped = raw as? [String: Any], let pins = wrapped["pins"] as? [String: String] {
                dict = pins
            } else {
                return
            }
            for (key, fp) in dict {
                let parts = key.split(separator: ":")
                guard parts.count >= 2, let port = UInt16(parts.last ?? "") else { continue }
                let host = parts.dropLast().joined(separator: ":")
                merged.append(KnownHostItem(host: host, port: port, fingerprint: fp, protocolKind: proto))
            }
        }

        parsePinsFile("known_hosts.json", proto: "SSH")
        parsePinsFile("rdp_known_hosts.json", proto: "RDP")
        knownHosts = merged.sorted { $0.id < $1.id }
    }

    public func removeKnownHost(_ item: KnownHostItem) {
        let filename = item.protocolKind == "RDP" ? "rdp_known_hosts.json" : "known_hosts.json"
        let khURL = URL(fileURLWithPath: vaultPath).deletingLastPathComponent().appendingPathComponent(filename)
        guard let data = try? Data(contentsOf: khURL),
              let raw = try? JSONSerialization.jsonObject(with: data)
        else { return }
        let targetKey = "\(item.host):\(item.port)"
        if var flat = raw as? [String: String] {
            flat.removeValue(forKey: targetKey)
            if let out = try? JSONSerialization.data(withJSONObject: flat, options: [.prettyPrinted]) {
                try? out.write(to: khURL, options: .atomic)
            }
        } else if var wrapped = raw as? [String: Any], var pins = wrapped["pins"] as? [String: String] {
            pins.removeValue(forKey: targetKey)
            wrapped["pins"] = pins
            if let out = try? JSONSerialization.data(withJSONObject: wrapped, options: [.prettyPrinted]) {
                try? out.write(to: khURL, options: .atomic)
            }
        }
        loadKnownHosts()
        showToast("Removed pinned \(item.protocolKind) key for \(item.host):\(item.port)")
    }

    // MARK: - Tab & Split Ergonomics

    public func openHostTab(_ host: SavedHost) {
        if host.protocolKind == .localPty {
            openLocalShellTab(from: host)
            return
        }
        let tabID = "term-\(host.id)"
        let isNew = !openTabs.contains(where: { $0.id == tabID })
        if isNew {
            openTabs.append(OpenTab(id: tabID, title: host.label, kind: .terminal(hostID: host.id), environment: host.environment))
            let hasPre = !host.preConnectHook.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            let hasPost = !host.postDisconnectHook.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            if hasPre || hasPost {
                let runner = hookRunner
                Task.detached(priority: .userInitiated) {
                    runner.runPreConnectAndArmTeardown(tabId: tabID, host: host)
                }
            }
        }
        activeTabID = tabID
    }

    public func openLocalShellTab(from existingHost: SavedHost? = nil) {
        let localHost = existingHost
            ?? hosts.first(where: { $0.protocolKind == .localPty })
            ?? SavedHost(
                id: "local-pty-default",
                label: "Local Shell",
                username: NSUserName(),
                address: "localhost",
                port: 0,
                protocolKind: .localPty,
                environment: .local,
                safeMode: .off,
                groupName: "Local",
                jumpSummary: "Unix openpty"
            )
        if !hosts.contains(where: { $0.id == localHost.id }) {
            hosts.insert(localHost, at: 0)
        }
        localShellCounter += 1
        let tabID = "term-local-\(localShellCounter)-\(UUID().uuidString.prefix(6).lowercased())"
        let openLocalCount = openTabs.filter { tab in
            if case let .terminal(hid) = tab.kind { return hid == localHost.id }
            return false
        }.count
        let title = openLocalCount == 0 ? localHost.label : "\(localHost.label) \(openLocalCount + 1)"
        openTabs.append(OpenTab(id: tabID, title: title, kind: .terminal(hostID: localHost.id), environment: localHost.environment))
        activeTabID = tabID
    }

    public func closeSplitPane(tabID: String) {
        guard let idx = openTabs.firstIndex(where: { $0.id == tabID }) else { return }
        openTabs[idx].splitHostID = nil
    }

    public func openSftpTab(host: SavedHost? = nil) {
        let id = host.map { "sftp-\($0.id)" } ?? "sftp-main"
        let title = host.map { "SFTP: \($0.label)" } ?? "SFTP"
        if !openTabs.contains(where: { $0.id == id }) {
            openTabs.append(OpenTab(id: id, title: title, kind: .sftp(hostID: host?.id), environment: host?.environment ?? .local))
        }
        activeTabID = id
    }

    public func openPortForwardingTab() {
        let id = "tunnels-main"
        if !openTabs.contains(where: { $0.id == id }) {
            openTabs.append(OpenTab(id: id, title: "Port Forwarding", kind: .portForwarding, environment: .staging))
        }
        activeTabID = id
    }

    public func closeTab(id: String) {
        guard id != "vaults" else { return }
        let runner = hookRunner
        Task.detached(priority: .utility) {
            runner.runTeardown(forTabId: id, wait: false)
        }
        openTabs.removeAll { $0.id == id }
        if activeTabID == id {
            activeTabID = openTabs.last?.id ?? "vaults"
        }
    }

    public func closeActiveTab() {
        guard activeTabID != "vaults" else {
            if hasActiveRemoteSessions {
                showCloseWindowConfirm = true
            }
            return
        }
        closeTab(id: activeTabID)
    }

    public func toggleSplitOnActiveTab() {
        guard let idx = openTabs.firstIndex(where: { $0.id == activeTabID }),
              case .terminal = openTabs[idx].kind
        else { return }
        if openTabs[idx].splitHostID != nil {
            openTabs[idx].splitHostID = nil
        } else {
            openTabs[idx].splitHostID = hosts.first(where: { $0.protocolKind == .localPty })?.id ?? hosts.first?.id
        }
    }

    // MARK: - Production Safe Mode + Touch ID Biometrics

    public func evaluateCommandBeforeSend(_ command: String, host: SavedHost, onApproved: (@MainActor () -> Void)? = nil) -> Bool {
        if let challenge = NativeSafeMode.evaluate(command: command, environment: host.environment, level: host.safeMode, biometricPolicy: true) {
            pendingSafeModeChallenge = challenge
            pendingSafeModeAction = onApproved
            return false
        }
        return true
    }

    public func approveSafeModeChallenge(_ challenge: SafeModeChallengeInfo) {
        let action = pendingSafeModeAction
        #if canImport(LocalAuthentication)
        if challenge.requiresBiometric {
            let ctx = LAContext()
            var err: NSError?
            if ctx.canEvaluatePolicy(.deviceOwnerAuthentication, error: &err) {
                ctx.evaluatePolicy(.deviceOwnerAuthentication, localizedReason: "Authorize guarded command on Production host: \(challenge.ruleName)") { [weak self] success, _ in
                    Task { @MainActor in
                        if success {
                            self?.pendingSafeModeChallenge = nil
                            self?.pendingSafeModeAction = nil
                            action?()
                        } else {
                            self?.showToast("Biometric verification cancelled")
                        }
                    }
                }
                return
            }
        }
        #endif
        pendingSafeModeChallenge = nil
        pendingSafeModeAction = nil
        action?()
    }

    // MARK: - Cloud Auth (Google Sign-In / Email OAuth2 PKCE) + Orgs/Teams/Invitations

    public func switchServerOrigin(_ origin: String) -> Bool {
        let trimmed = origin.trimmingCharacters(in: .whitespacesAndNewlines).trimmingCharacters(in: CharacterSet(charactersIn: "/"))
        guard trimmed.hasPrefix("https://") else { return false }
        serverOrigin = trimmed
        isSelfHosted = trimmed != "https://api.termbase.app"
        UserDefaults.standard.set(trimmed, forKey: "termbase.serverOrigin")
        refreshAuthProviders()
        return true
    }

    public func refreshAuthProviders() {
        let origin = serverOrigin
        Task {
            let providers = await Task.detached(priority: .utility) {
                NativeCloud.authProviders(origin: origin)
            }.value
            if let providers {
                self.authProviders = providers
                if let data = try? JSONEncoder().encode(providers) {
                    UserDefaults.standard.set(data, forKey: "termbase.authProviders.\(origin)")
                }
            }
        }
    }

    public func beginOAuthSignIn(provider: String? = nil, serverId: String? = nil) -> URL? {
        let targetOrigin: String
        if let sid = serverId, let srv = linkedServers.first(where: { $0.id == sid }) {
            targetOrigin = srv.origin
        } else {
            targetOrigin = serverOrigin
        }
        guard let pkce = NativeCloud.generatePKCE(
            origin: targetOrigin,
            clientId: Self.oauthClientId,
            redirectUri: Self.oauthRedirectURI,
            provider: provider
        ) else {
            cloudError = "Could not generate PKCE authorization URL"
            return nil
        }
        pendingOAuthState = pkce.state
        pendingOAuthVerifier = pkce.verifier
        pendingOAuthServerId = serverId
        cloudError = nil
        return URL(string: pkce.authorizeURL)
    }

    public func completeOAuthCallback(url: URL) {
        guard url.scheme == "app.termbase",
              let comps = URLComponents(url: url, resolvingAgainstBaseURL: false)
        else { return }
        let items = Dictionary(uniqueKeysWithValues: (comps.queryItems ?? []).compactMap { item in
            item.value.map { (item.name, $0) }
        })
        if let err = items["error"] {
            cloudError = items["error_description"] ?? err
            pendingOAuthServerId = nil
            return
        }
        guard let code = items["code"],
              let state = items["state"],
              state == pendingOAuthState,
              let verifier = pendingOAuthVerifier
        else {
            cloudError = "OAuth state mismatch or missing authorization code"
            return
        }
        let targetServerId = pendingOAuthServerId
        let targetOrigin = targetServerId.flatMap { sid in linkedServers.first(where: { $0.id == sid })?.origin } ?? serverOrigin
        cloudLoading = true
        Task {
            let res = await Task.detached(priority: .userInitiated) {
                NativeCloud.exchangePKCE(
                    origin: targetOrigin,
                    clientId: Self.oauthClientId,
                    code: code,
                    redirectUri: Self.oauthRedirectURI,
                    verifier: verifier
                )
            }.value
            self.cloudLoading = false
            self.pendingOAuthState = nil
            self.pendingOAuthVerifier = nil
            self.pendingOAuthServerId = nil
            switch res {
            case let .success(bundle):
                if let sid = targetServerId {
                    self.saveVaultSecret(bundle.accessToken, account: "linked:\(sid):access-token", namespace: "cloud")
                    if let rt = bundle.refreshToken, !rt.isEmpty {
                        self.saveVaultSecret(rt, account: "linked:\(sid):refresh-token", namespace: "cloud")
                    }
                    let label = self.linkedServers.first(where: { $0.id == sid })?.label ?? targetOrigin
                    self.showToast("Signed in to \(label)")
                } else {
                    self.accessToken = bundle.accessToken
                    self.saveVaultSecret(bundle.accessToken, account: "oauth-access-token", namespace: "cloud")
                    if let rt = bundle.refreshToken, !rt.isEmpty {
                        self.refreshToken = rt
                        self.saveVaultSecret(rt, account: "oauth-refresh-token", namespace: "cloud")
                    }
                    self.syncSessionExpired = false
                    self.syncStatusText = "Signed in (tb1)"
                }
                self.cloudError = nil
                self.refreshCloudAccount()
            case let .failure(err):
                self.cloudError = err.localizedDescription
            }
        }
    }

    public func signInLinkedServerWithToken(serverId: String, rawToken: String) {
        let trimmed = rawToken.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else {
            cloudError = "Paste a valid access token from that self-hosted server's portal."
            return
        }
        saveVaultSecret(trimmed, account: "linked:\(serverId):access-token", namespace: "cloud")
        deleteVaultSecret(account: "linked:\(serverId):refresh-token", namespace: "cloud")
        cloudError = nil
        let label = linkedServers.first(where: { $0.id == serverId })?.label ?? "self-hosted server"
        showToast("Token saved for \(label) — syncing…")
        refreshCloudAccount(interactive: true)
    }

    public func signOutLinkedServer(serverId: String) {
        deleteVaultSecret(account: "linked:\(serverId):access-token", namespace: "cloud")
        deleteVaultSecret(account: "linked:\(serverId):refresh-token", namespace: "cloud")
        if let idx = linkedServers.firstIndex(where: { $0.id == serverId }) {
            linkedServers[idx].signedIn = false
            linkedServers[idx].accountEmail = nil
            linkedServers[idx].authExpired = false
            linkedServers[idx].reachabilityLabel = linkedServers[idx].reachable ? "Sign in required" : linkedServers[idx].reachabilityLabel
        }
        orgs.removeAll { $0.serverId == serverId }
        allTeams.removeAll { $0.serverId == serverId }
        incomingInvitations.removeAll { $0.serverId == serverId }
        syncScopes.removeAll { $0.serverId == serverId }
        if activeVaultScope.hasPrefix("server:\(serverId)::") {
            selectWorkspace(scope: "personal", name: "Personal Vault", role: .owner)
        }
        saveCachedCloudProfile()
        showToast("Signed out of self-hosted server")
    }

    public func addLinkedServer(origin rawOrigin: String, label rawLabel: String, includePersonalVault: Bool = false) {
        guard let initialToken = accessToken, !initialToken.isEmpty else {
            cloudError = "Sign in to your primary TermBase account first."
            return
        }
        let primaryOrigin = serverOrigin
        let initialRefresh = refreshToken
        let clientId = Self.oauthClientId
        let cleanOrigin = rawOrigin.trimmingCharacters(in: .whitespacesAndNewlines)
        let cleanLabel = rawLabel.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !cleanOrigin.isEmpty else {
            cloudError = "Server URL is required."
            return
        }
        cloudError = nil
        Task {
            let outcome = await Task.detached(priority: .userInitiated) {
                var activeToken = initialToken
                var rotAccess: String? = nil
                var rotRefresh: String? = nil
                var res = NativeCloud.addLinkedServer(
                    origin: primaryOrigin,
                    token: activeToken,
                    serverOrigin: cleanOrigin,
                    label: cleanLabel,
                    includePersonalVault: includePersonalVault
                )
                if case let .failure(err) = res,
                   Self.isAuthExpiredMessage(err.localizedDescription),
                   let rt = initialRefresh, !rt.isEmpty,
                   case let .success(bundle) = NativeCloud.refreshOAuthToken(origin: primaryOrigin, clientId: clientId, refreshToken: rt)
                {
                    activeToken = bundle.accessToken
                    rotAccess = bundle.accessToken
                    rotRefresh = bundle.refreshToken
                    res = NativeCloud.addLinkedServer(
                        origin: primaryOrigin,
                        token: activeToken,
                        serverOrigin: cleanOrigin,
                        label: cleanLabel,
                        includePersonalVault: includePersonalVault
                    )
                }
                var probe: ServerReachabilityInfo? = nil
                if case let .success(srv) = res {
                    probe = NativeCloud.probeServer(origin: srv.origin)
                }
                return (res: res, probe: probe, rotAccess: rotAccess, rotRefresh: rotRefresh)
            }.value

            if let nextAccess = outcome.rotAccess, !nextAccess.isEmpty {
                self.accessToken = nextAccess
                self.saveVaultSecret(nextAccess, account: "oauth-access-token", namespace: "cloud")
            }
            if let nextRefresh = outcome.rotRefresh, !nextRefresh.isEmpty {
                self.refreshToken = nextRefresh
                self.saveVaultSecret(nextRefresh, account: "oauth-refresh-token", namespace: "cloud")
            }
            switch outcome.res {
            case var .success(srv):
                if let p = outcome.probe {
                    srv.reachable = p.reachable
                    srv.isPrivateOrUnreachable = p.isPrivateOrUnreachable
                    srv.reachabilityLabel = p.reachable ? "Sign in required" : p.statusLabel
                    srv.reachabilityDetail = p.detail
                }
                self.linkedServers.removeAll { $0.id == srv.id || $0.origin.caseInsensitiveCompare(srv.origin) == .orderedSame }
                self.linkedServers.append(srv)
                self.saveCachedCloudProfile()
                if srv.reachable {
                    self.showToast("Saved \(srv.label) to account — click Sign In to authenticate")
                } else {
                    self.showToast("Saved \(srv.label) to account (\(srv.reachabilityLabel))")
                }
                self.refreshCloudAccount()
            case let .failure(err):
                self.cloudError = err.localizedDescription
                self.showToast("Could not add server: \(err.localizedDescription)")
            }
        }
    }

    public func toggleLinkedServerPersonalVault(serverId: String) {
        guard let initialToken = accessToken, !initialToken.isEmpty,
              let current = linkedServers.first(where: { $0.id == serverId })
        else { return }
        let nextVal = !current.includePersonalVault
        let primaryOrigin = serverOrigin
        Task {
            let res = await Task.detached(priority: .userInitiated) {
                NativeCloud.updateLinkedServer(origin: primaryOrigin, token: initialToken, serverId: serverId, includePersonalVault: nextVal)
            }.value
            if case let .success(updated) = res {
                if let idx = self.linkedServers.firstIndex(where: { $0.id == serverId }) {
                    self.linkedServers[idx].includePersonalVault = updated.includePersonalVault
                }
                self.saveCachedCloudProfile()
                self.showToast(nextVal ? "Personal Vault enabled for \(current.label)" : "\(current.label) scoped to Orgs & Teams")
                self.refreshCloudAccount()
            }
        }
    }

    public func removeLinkedServer(serverId: String) {
        guard let token = accessToken, !token.isEmpty else { return }
        let primaryOrigin = serverOrigin
        Task {
            let ok = await Task.detached(priority: .userInitiated) {
                NativeCloud.deleteLinkedServer(origin: primaryOrigin, token: token, serverId: serverId)
            }.value
            if ok {
                self.signOutLinkedServer(serverId: serverId)
                self.linkedServers.removeAll { $0.id == serverId }
                self.saveCachedCloudProfile()
                self.showToast("Removed linked server from account")
            } else {
                self.showToast("Failed to remove linked server")
            }
        }
    }

    private nonisolated static func ensureDeviceIdentityAndRegister(
        origin: String,
        token: String,
        vaultPath: String,
        appVersion: String
    ) -> [String: String]? {
        let accountKey = "device-identity:\(origin)"
        let existingRaw = NativeSecretVault.get(account: accountKey, namespace: "cloud", vaultPath: vaultPath)
        guard let ensured = NativeCloud.ensureDeviceIdentity(existingJSON: existingRaw) else {
            return nil
        }
        let idMap = ensured.identity
        if ensured.upgraded || existingRaw == nil {
            if let data = try? JSONSerialization.data(withJSONObject: idMap),
               let encoded = String(data: data, encoding: .utf8)
            {
                NativeSecretVault.set(encoded, account: accountKey, namespace: "cloud", vaultPath: vaultPath)
            }
        }
        guard let installId = idMap["install_id"],
              let keyDeviceId = idMap["key_device_id"],
              let machineHash = idMap["machine_id_hash"],
              let dskPub = idMap["dsk_public_key_b64"],
              let dekPub = idMap["dek_public_key_b64"],
              idMap["dsk_seed_b64"] != nil,
              idMap["dek_seed_b64"] != nil
        else { return nil }

        let body: [String: Any] = [
            "machine_id_hash": machineHash,
            "install_id": installId,
            "platform": "macos",
            "name": Host.current().localizedName ?? "TermBase Mac",
            "app_version": appVersion,
            "os_version": ProcessInfo.processInfo.operatingSystemVersionString,
            "key_device_id": keyDeviceId,
            "dsk_public_key_b64": dskPub,
            "dek_public_key_b64": dekPub,
        ]
        if let data = try? JSONSerialization.data(withJSONObject: body),
           let payloadJSON = String(data: data, encoding: .utf8)
        {
            _ = NativeCloud.registerDevice(origin: origin, token: token, payloadJSON: payloadJSON)
        }
        return idMap
    }

    public func signInWithDesktopToken(_ rawToken: String) {
        let trimmed = rawToken.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else {
            cloudError = "Paste a valid access token from the TermBase Account Portal."
            return
        }
        accessToken = trimmed
        refreshToken = nil
        deleteVaultSecret(account: "oauth-refresh-token", namespace: "cloud", legacyService: "app.termbase.cloud")
        saveVaultSecret(trimmed, account: "oauth-access-token", namespace: "cloud")
        syncSessionExpired = false
        syncStatusText = "Signed in (tb1)"
        cloudError = nil
        refreshCloudAccount()
    }

    public func refreshCloudAccount(interactive: Bool = false) {
        guard let initialToken = accessToken, !initialToken.isEmpty else { return }
        if cloudLoading { return }
        let origin = serverOrigin
        let vPath = vaultPath
        let appVer = TermBaseUpdater.currentAppVersion
        let initialRefresh = refreshToken
        let clientId = Self.oauthClientId
        cloudLoading = true
        cloudError = nil
        Task {
            let payload = await Task.detached(priority: .userInitiated) {
                var activeToken = initialToken
                var rotatedAccess: String? = nil
                var rotatedRefresh: String? = nil

                var meRes = NativeCloud.getMeDetailed(origin: origin, token: activeToken)
                if meRes.account == nil, meRes.authExpired, let rt = initialRefresh, !rt.isEmpty {
                    if case let .success(bundle) = NativeCloud.refreshOAuthToken(origin: origin, clientId: clientId, refreshToken: rt) {
                        activeToken = bundle.accessToken
                        rotatedAccess = bundle.accessToken
                        rotatedRefresh = bundle.refreshToken
                        meRes = NativeCloud.getMeDetailed(origin: origin, token: activeToken)
                    }
                }

                guard let me = meRes.account else {
                    return (
                        me: CloudAccountInfo?.none,
                        authExpired: meRes.authExpired,
                        err: meRes.error,
                        rotatedAccess: rotatedAccess,
                        rotatedRefresh: rotatedRefresh,
                        orgs: [CloudOrgSummary](),
                        invs: [CloudIncomingInvitation](),
                        scopes: [CloudSyncScopeInfo](),
                        teamsAll: [CloudTeamSummary](),
                        linkedServers: [LinkedServerInfo](),
                        deviceIdentitiesByServer: [String: [String: String]]()
                    )
                }

                var allOrgs = NativeCloud.listOrgs(origin: origin, token: activeToken)
                var allInvs = NativeCloud.listInvitations(origin: origin, token: activeToken)
                var allScopes = NativeCloud.listSyncScopes(origin: origin, token: activeToken)
                var teamsAll: [CloudTeamSummary] = []
                for org in allOrgs {
                    let tList = NativeCloud.listTeams(origin: origin, token: activeToken, orgId: org.id)
                    teamsAll.append(contentsOf: tList)
                }
                var deviceIdentitiesByServer: [String: [String: String]] = [:]
                if let primaryIdentity = Self.ensureDeviceIdentityAndRegister(
                    origin: origin,
                    token: activeToken,
                    vaultPath: vPath,
                    appVersion: appVer
                ) {
                    deviceIdentitiesByServer[""] = primaryIdentity
                }

                // Fetch account-synced self-hosted servers, probe reachability, and reconcile their orgs, teams & invitations!
                var resolvedLinked = NativeCloud.listLinkedServers(origin: origin, token: activeToken)
                for idx in resolvedLinked.indices {
                    let ls = resolvedLinked[idx]
                    let probe = NativeCloud.probeServer(origin: ls.origin)
                    resolvedLinked[idx].reachable = probe.reachable
                    resolvedLinked[idx].isPrivateOrUnreachable = probe.isPrivateOrUnreachable
                    resolvedLinked[idx].reachabilityDetail = probe.detail

                    let lsAccessKey = "linked:\(ls.id):access-token"
                    let lsRefreshKey = "linked:\(ls.id):refresh-token"
                    var lsToken = NativeSecretVault.get(account: lsAccessKey, namespace: "cloud", vaultPath: vPath) ?? ""
                    let lsRefresh = NativeSecretVault.get(account: lsRefreshKey, namespace: "cloud", vaultPath: vPath)

                    if !probe.reachable {
                        resolvedLinked[idx].reachabilityLabel = probe.statusLabel
                        resolvedLinked[idx].signedIn = !lsToken.isEmpty
                        continue
                    }

                    if lsToken.isEmpty {
                        resolvedLinked[idx].signedIn = false
                        resolvedLinked[idx].authExpired = false
                        resolvedLinked[idx].reachabilityLabel = "Sign in required"
                        continue
                    }

                    var lsMe = NativeCloud.getMeDetailed(origin: ls.origin, token: lsToken)
                    if lsMe.account == nil, lsMe.authExpired, let rt = lsRefresh, !rt.isEmpty {
                        if case let .success(bundle) = NativeCloud.refreshOAuthToken(origin: ls.origin, clientId: clientId, refreshToken: rt) {
                            lsToken = bundle.accessToken
                            NativeSecretVault.set(bundle.accessToken, account: lsAccessKey, namespace: "cloud", vaultPath: vPath)
                            if let nextRt = bundle.refreshToken, !nextRt.isEmpty {
                                NativeSecretVault.set(nextRt, account: lsRefreshKey, namespace: "cloud", vaultPath: vPath)
                            }
                            lsMe = NativeCloud.getMeDetailed(origin: ls.origin, token: lsToken)
                        }
                    }

                    guard let lsAcct = lsMe.account else {
                        resolvedLinked[idx].signedIn = false
                        resolvedLinked[idx].authExpired = lsMe.authExpired
                        resolvedLinked[idx].reachabilityLabel = lsMe.authExpired ? "Session expired" : "Auth error"
                        continue
                    }

                    resolvedLinked[idx].signedIn = true
                    resolvedLinked[idx].authExpired = false
                    resolvedLinked[idx].accountEmail = lsAcct.email
                    resolvedLinked[idx].reachabilityLabel = "Online"

                    let lsOrgs = NativeCloud.listOrgs(origin: ls.origin, token: lsToken, serverId: ls.id, serverLabel: ls.label)
                    allOrgs.append(contentsOf: lsOrgs)
                    for o in lsOrgs {
                        let lt = NativeCloud.listTeams(origin: ls.origin, token: lsToken, orgId: o.id, serverId: ls.id, serverLabel: ls.label)
                        teamsAll.append(contentsOf: lt)
                    }
                    let lsInvs = NativeCloud.listInvitations(origin: ls.origin, token: lsToken, serverId: ls.id, serverLabel: ls.label)
                    allInvs.append(contentsOf: lsInvs)
                    let lsScopes = NativeCloud.listSyncScopes(origin: ls.origin, token: lsToken, serverId: ls.id).filter { sc in
                        ls.includePersonalVault || sc.effectiveWireScope != "personal"
                    }
                    allScopes.append(contentsOf: lsScopes)

                    if let lsIdentity = Self.ensureDeviceIdentityAndRegister(
                        origin: ls.origin,
                        token: lsToken,
                        vaultPath: vPath,
                        appVersion: appVer
                    ) {
                        deviceIdentitiesByServer[ls.id] = lsIdentity
                    }
                }

                return (
                    me: Optional(me),
                    authExpired: false,
                    err: String?.none,
                    rotatedAccess: rotatedAccess,
                    rotatedRefresh: rotatedRefresh,
                    orgs: allOrgs,
                    invs: allInvs,
                    scopes: allScopes,
                    teamsAll: teamsAll,
                    linkedServers: resolvedLinked,
                    deviceIdentitiesByServer: deviceIdentitiesByServer
                )
            }.value
            self.cloudLoading = false
            if let nextAccess = payload.rotatedAccess, !nextAccess.isEmpty {
                self.accessToken = nextAccess
                self.saveVaultSecret(nextAccess, account: "oauth-access-token", namespace: "cloud")
            }
            if let nextRefresh = payload.rotatedRefresh, !nextRefresh.isEmpty {
                self.refreshToken = nextRefresh
                self.saveVaultSecret(nextRefresh, account: "oauth-refresh-token", namespace: "cloud")
            }
            if let acct = payload.me {
                self.syncSessionExpired = false
                self.cloudError = nil
                self.account = acct
                // Preserve cached orgs/teams for temporarily unreachable private servers so offline hosts stay selectable!
                let unreachableIds = Set(payload.linkedServers.filter { !$0.reachable }.map { $0.id })
                let retainedOrgs = self.orgs.filter { $0.serverId.map { unreachableIds.contains($0) } ?? false }
                let retainedTeams = self.allTeams.filter { $0.serverId.map { unreachableIds.contains($0) } ?? false }
                self.orgs = payload.orgs + retainedOrgs
                self.incomingInvitations = payload.invs
                self.allTeams = payload.teamsAll + retainedTeams
                self.linkedServers = payload.linkedServers
                let enrichedScopes = payload.scopes.map { sc -> CloudSyncScopeInfo in
                    let wire = sc.effectiveWireScope
                    if wire == "personal" {
                        let srvName = sc.serverId.flatMap { sid in payload.linkedServers.first(where: { $0.id == sid })?.label }
                        let lbl = srvName.map { "Personal Vault (\($0))" } ?? "Personal Vault"
                        return CloudSyncScopeInfo(scope: sc.scope, name: lbl, role: sc.role, epoch: sc.epoch, horizon: sc.horizon, stopped: sc.stopped, wireScope: wire, serverId: sc.serverId, serverOrigin: sc.serverOrigin)
                    }
                    if wire.hasPrefix("org:") {
                        let oid = String(wire.dropFirst(4))
                        let label = self.orgs.first(where: { $0.id == oid && $0.serverId == sc.serverId })?.name ?? sc.name
                        return CloudSyncScopeInfo(scope: sc.scope, name: label, role: sc.role, epoch: sc.epoch, horizon: sc.horizon, stopped: sc.stopped, wireScope: wire, serverId: sc.serverId, serverOrigin: sc.serverOrigin)
                    }
                    if wire.hasPrefix("team:") {
                        let tid = String(wire.dropFirst(5))
                        let label = self.allTeams.first(where: { $0.id == tid && $0.serverId == sc.serverId })?.name ?? sc.name
                        return CloudSyncScopeInfo(scope: sc.scope, name: label, role: sc.role, epoch: sc.epoch, horizon: sc.horizon, stopped: sc.stopped, wireScope: wire, serverId: sc.serverId, serverOrigin: sc.serverOrigin)
                    }
                    return sc
                }
                self.syncScopes = enrichedScopes
                let chosenOrgId = self.selectedOrgId.flatMap { id in self.orgs.contains(where: { $0.id == id }) ? id : nil } ?? self.orgs.first?.id
                self.selectedOrgId = chosenOrgId
                if let oid = chosenOrgId {
                    self.orgTeams = self.allTeams.filter { $0.organizationId == oid }
                } else {
                    self.orgTeams = []
                }
                self.lastRegisteredAccountId = acct.id
                self.saveCachedCloudProfile()
                let linkedCount = self.linkedServers.count
                self.syncStatusText = linkedCount > 0
                    ? "E2EE Synced · \(self.orgs.count) org(s) · \(linkedCount + 1) servers"
                    : "E2EE Synced · \(self.orgs.count) org(s)"
                self.syncAllVaults(preloadedIdentities: payload.deviceIdentitiesByServer, interactive: interactive)
            } else if payload.authExpired {
                self.syncSessionExpired = true
                self.syncStatusText = "Session expired · Sign in"
                self.cloudError = "Your sign-in session expired. Sign in again to resume encrypted sync."
                if interactive {
                    self.showToast("Session expired — sign in again to resume sync")
                    self.accountModalVisible = true
                }
            } else if self.account != nil {
                self.syncStatusText = "Offline · cached (tb1)"
                if interactive {
                    self.showToast(payload.err ?? "Unable to reach \(origin)")
                }
            } else {
                self.cloudError = payload.err ?? "Unable to reach \(origin) or session token expired."
            }
        }
    }

    public func syncAllVaults(preloadedIdentities: [String: [String: String]] = [:], interactive: Bool = false) {
        guard let primaryToken = accessToken, !primaryToken.isEmpty else { return }
        guard !syncInFlight else { return }
        let primaryOrigin = serverOrigin
        let vPath = vaultPath
        let appVer = TermBaseUpdater.currentAppVersion
        let scopesSnapshot = syncScopes.filter { !$0.stopped }
        guard !scopesSnapshot.isEmpty else { return }
        syncInFlight = true
        let hostsSnapshot = hosts
        let groupsSnapshot = groups
        let keychainSnapshot = keychainItems
        let tunnelsSnapshot = tunnels
        let snippetsSnapshot = snippets
        let workspacesSnapshot = workspaces
        let versionsSnapshot = syncRecordVersions
        let dirtySnapshot = dirtySyncKeys
        let pendingDeletesSnapshot = pendingDeleteKeys
        let editGenSnapshot = localEditGen

        Task {
            defer { self.syncInFlight = false }
            let outcome = await Task.detached(priority: .utility) { () -> (
                pulledGroups: [SavedGroup],
                pulledHosts: [SavedHost],
                pulledKeychain: [KeychainEntry],
                pulledTunnels: [PortForwardRule],
                pulledSnippets: [SnippetItem],
                pulledWorkspaces: [SavedWorkspace],
                deletedGroupIds: Set<String>,
                deletedHostIds: Set<String>,
                deletedKeychainIds: Set<String>,
                deletedTunnelIds: Set<String>,
                deletedSnippetIds: Set<String>,
                deletedWorkspaceIds: Set<String>,
                appliedPushKeys: Set<String>,
                appliedDeleteKeys: Set<String>,
                versions: [String: Int64],
                pushedCount: Int,
                pulledCount: Int
            ) in
                var identityCache = preloadedIdentities
                var versions = versionsSnapshot
                var pulledGroups: [SavedGroup] = []
                var pulledHosts: [SavedHost] = []
                var pulledKeychain: [KeychainEntry] = []
                var pulledTunnels: [PortForwardRule] = []
                var pulledSnippets: [SnippetItem] = []
                var pulledWorkspaces: [SavedWorkspace] = []
                var deletedGroupIds: Set<String> = []
                var deletedHostIds: Set<String> = []
                var deletedKeychainIds: Set<String> = []
                var deletedTunnelIds: Set<String> = []
                var deletedSnippetIds: Set<String> = []
                var deletedWorkspaceIds: Set<String> = []
                var appliedPushKeys: Set<String> = []
                var appliedDeleteKeys: Set<String> = []
                var pulledCount = 0
                var pushedCount = 0

                for sc in scopesSnapshot {
                    let sid = sc.serverId ?? ""
                    let scOrigin = sc.serverOrigin ?? primaryOrigin
                    let scToken: String
                    if sid.isEmpty {
                        scToken = primaryToken
                    } else if let lt = NativeSecretVault.get(account: "linked:\(sid):access-token", namespace: "cloud", vaultPath: vPath), !lt.isEmpty {
                        scToken = lt
                    } else {
                        continue
                    }
                    let wireScope = sc.effectiveWireScope
                    let devIdentity = identityCache[sid] ?? Self.ensureDeviceIdentityAndRegister(
                        origin: scOrigin,
                        token: scToken,
                        vaultPath: vPath,
                        appVersion: appVer
                    )
                    if let devIdentity { identityCache[sid] = devIdentity }
                    let myKeyDeviceId = devIdentity?["key_device_id"] ?? ""
                    let myDskSeed = devIdentity?["dsk_seed_b64"] ?? ""
                    let myDskPub = devIdentity?["dsk_public_key_b64"] ?? ""
                    let myDekSeed = devIdentity?["dek_seed_b64"] ?? ""
                    let myDekPub = devIdentity?["dek_public_key_b64"] ?? ""

                    // 1. Pull records for this scope (paginating all pages via cursor / next_cursor)
                    var scopeServerVersions: [String: Int64] = [:]
                    var serverKeychainHasEnvelope: Set<String> = []
                    var scopeWraps: [(recId: String, rev: Int64, ver: Int64, fields: [String: Any])] = []
                    var scopeKeychainEnvelopes: [(id: String, kind: String, envelope: [String: Any])] = []
                    var cursor: String? = nil
                    for _ in 0 ..< 20 {
                        guard let page = NativeCloud.syncPull(origin: scOrigin, token: scToken, scope: wireScope, cursor: cursor) else { break }
                        if let records = page["records"] as? [[String: Any]] {
                            for rec in records {
                                guard let kind = rec["kind"] as? String,
                                      let recId = rec["record_id"] as? String
                                else { continue }
                                let ver = (rec["version"] as? NSNumber)?.int64Value ?? 0
                                let rev = (rec["revision"] as? NSNumber)?.int64Value ?? 0
                                let deleted = (rec["deleted"] as? Bool) ?? false
                                let syncKey = "\(kind)|\(recId)"
                                versions["\(sc.scope)|\(kind)|\(recId)"] = ver
                                scopeServerVersions[syncKey] = ver
                                let isLocallyPending = dirtySnapshot[syncKey] != nil || pendingDeletesSnapshot[syncKey] != nil
                                if deleted {
                                    if isLocallyPending { continue }
                                    if kind == "group" { deletedGroupIds.insert(recId) }
                                    else if kind == "host" { deletedHostIds.insert(recId) }
                                    else if kind == "keychain_item" { deletedKeychainIds.insert(recId) }
                                    else if kind == "tunnel_rule" { deletedTunnelIds.insert(recId) }
                                    else if kind == "snippet" { deletedSnippetIds.insert(recId) }
                                    else if kind == "workspace" { deletedWorkspaceIds.insert(recId) }
                                    continue
                                }
                                guard var fields = rec["fields"] as? [String: Any] else { continue }
                                if kind == "vault_key_wrap" {
                                    scopeWraps.append((recId: recId, rev: rev, ver: ver, fields: fields))
                                    continue
                                }
                                if kind == "keychain_item", let env = fields["secret_envelope"] as? [String: Any] {
                                    serverKeychainHasEnvelope.insert(recId)
                                    if !isLocallyPending {
                                        let kcKind = (fields["kind"] as? String) ?? "password"
                                        scopeKeychainEnvelopes.append((id: recId, kind: kcKind, envelope: env))
                                    }
                                }
                                if isLocallyPending { continue }
                                fields["id"] = recId
                                fields["vault_id"] = sc.scope
                                if kind == "group", let grp = SavedGroup.fromRustDict(fields) {
                                    pulledGroups.append(grp)
                                    pulledCount += 1
                                } else if kind == "host", let host = SavedHost.fromRustDict(fields) {
                                    pulledHosts.append(host)
                                    pulledCount += 1
                                } else if kind == "keychain_item", let kc = KeychainEntry.fromRustDict(fields) {
                                    pulledKeychain.append(kc)
                                    pulledCount += 1
                                } else if kind == "tunnel_rule", let tun = PortForwardRule.fromRustDict(fields, hosts: hostsSnapshot + pulledHosts) {
                                    pulledTunnels.append(tun)
                                    pulledCount += 1
                                } else if kind == "snippet", let snip = SnippetItem.fromRustDict(fields) {
                                    pulledSnippets.append(snip)
                                    pulledCount += 1
                                } else if kind == "workspace", let ws = SavedWorkspace.fromRustDict(fields) {
                                    pulledWorkspaces.append(ws)
                                    pulledCount += 1
                                }
                            }
                        }
                        let hasMore = (page["has_more"] as? Bool) ?? false
                        let nextCur = (page["cursor"] as? String) ?? (page["next_cursor"] as? String)
                        if !hasMore || nextCur == nil || nextCur == "" || nextCur == cursor { break }
                        cursor = nextCur
                    }

                    // 1b. Resolve Suite tb1 Vault Key (VK) for this scope & decrypt pulled Keychain secret_envelopes
                    let recipients = NativeCloud.listScopeRecipients(origin: scOrigin, token: scToken, scope: wireScope)
                    var authorizedDskPubs = Set(recipients.compactMap { $0["dsk_public_key_b64"] as? String })
                    if !myDskPub.isEmpty { authorizedDskPubs.insert(myDskPub) }

                    let vkAccount = "vault-key:\(scOrigin):\(wireScope)"
                    var activeVkB64: String? = nil
                    var activeKv: UInt32 = 1
                    if let rawVk = NativeSecretVault.get(account: vkAccount, namespace: "cloud", vaultPath: vPath),
                       let data = rawVk.data(using: .utf8),
                       let obj = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any],
                       let vkStr = obj["vk_b64"] as? String, !vkStr.isEmpty
                    {
                        activeVkB64 = vkStr
                        activeKv = (obj["kv"] as? NSNumber)?.uint32Value ?? 1
                    }

                    // Earliest revision wrap for this device wins canonically so all devices converge on one VK
                    let sortedWraps = scopeWraps.sorted { $0.rev < $1.rev }
                    if !myDekSeed.isEmpty && !myKeyDeviceId.isEmpty {
                        for w in sortedWraps {
                            let rDev = (w.fields["recipient_key_device_id"] as? String) ?? ""
                            let rDek = (w.fields["recipient_dek_public_key_b64"] as? String) ?? ""
                            let sDsk = (w.fields["sender_dsk_public_key_b64"] as? String) ?? ""
                            guard rDev == myKeyDeviceId,
                                  rDek == myDekPub,
                                  authorizedDskPubs.contains(sDsk),
                                  let wrapDict = w.fields["wrap"] as? [String: Any],
                                  let wData = try? JSONSerialization.data(withJSONObject: wrapDict),
                                  let wJSON = String(data: wData, encoding: .utf8),
                                  let unwrapped = NativeCloud.unwrapVaultKey(
                                      wrapJSON: wJSON,
                                      recipientDekSeedB64: myDekSeed,
                                      senderDskPubB64: sDsk,
                                      scope: wireScope,
                                      origin: scOrigin
                                  )
                            else { continue }
                            if activeVkB64 != unwrapped.vkB64 || activeKv != unwrapped.kv {
                                activeVkB64 = unwrapped.vkB64
                                activeKv = unwrapped.kv
                                if let vkData = try? JSONSerialization.data(withJSONObject: ["vk_b64": unwrapped.vkB64, "kv": unwrapped.kv]),
                                   let vkEncoded = String(data: vkData, encoding: .utf8)
                                {
                                    NativeSecretVault.set(vkEncoded, account: vkAccount, namespace: "cloud", vaultPath: vPath)
                                }
                            }
                            break
                        }
                    }

                    let canWrite = sc.role.lowercased() != "readonly"
                    if activeVkB64 == nil && scopeWraps.isEmpty && canWrite,
                       let gen = NativeCloud.generateVaultKey()
                    {
                        activeVkB64 = gen.vkB64
                        activeKv = gen.kv
                        if let vkData = try? JSONSerialization.data(withJSONObject: ["vk_b64": gen.vkB64, "kv": gen.kv]),
                           let vkEncoded = String(data: vkData, encoding: .utf8)
                        {
                            NativeSecretVault.set(vkEncoded, account: vkAccount, namespace: "cloud", vaultPath: vPath)
                        }
                    }

                    if let vkB64 = activeVkB64 {
                        for itemEnv in scopeKeychainEnvelopes {
                            guard let eData = try? JSONSerialization.data(withJSONObject: itemEnv.envelope),
                                  let eJSON = String(data: eData, encoding: .utf8),
                                  let secret = NativeCloud.openKeychainSecret(
                                      vkB64: vkB64,
                                      origin: scOrigin,
                                      scope: wireScope,
                                      recordId: itemEnv.id,
                                      kind: itemEnv.kind,
                                      envelopeJSON: eJSON
                                  ),
                                  !secret.isEmpty
                            else { continue }
                            NativeSecretVault.set(secret, account: "key:\(itemEnv.id)", namespace: "host-secrets", vaultPath: vPath)
                        }
                    }

                    // 2. Push local records + E2EE Vault Key wraps + sealed Keychain secret_envelopes
                    guard canWrite, !myDskSeed.isEmpty else { continue }

                    var changes: [[String: Any]] = []

                    // Wrap VK for this device and every authorized active recipient missing an up-to-date wrap
                    if let vkB64 = activeVkB64, !myDskPub.isEmpty {
                        var wrapTargets: [(keyDeviceId: String, dekPub: String)] = []
                        var seenTargetDevs = Set<String>()
                        if !myKeyDeviceId.isEmpty && !myDekPub.isEmpty {
                            wrapTargets.append((myKeyDeviceId, myDekPub))
                            seenTargetDevs.insert(myKeyDeviceId)
                        }
                        for r in recipients {
                            if let kdid = r["key_device_id"] as? String, !kdid.isEmpty,
                               let dpub = r["dek_public_key_b64"] as? String, !dpub.isEmpty,
                               !seenTargetDevs.contains(kdid)
                            {
                                wrapTargets.append((kdid, dpub))
                                seenTargetDevs.insert(kdid)
                            }
                        }
                        var wrapsById: [String: (ver: Int64, dekPub: String)] = [:]
                        for w in scopeWraps {
                            wrapsById[w.recId] = (w.ver, (w.fields["recipient_dek_public_key_b64"] as? String) ?? "")
                        }
                        for tgt in wrapTargets {
                            let wrapRecId = "vkw:\(tgt.keyDeviceId):kv\(activeKv)"
                            if let existingWrap = wrapsById[wrapRecId], existingWrap.dekPub == tgt.dekPub {
                                continue
                            }
                            guard let wrapDict = NativeCloud.wrapVaultKey(
                                vkB64: vkB64,
                                kv: activeKv,
                                recipientDekPubB64: tgt.dekPub,
                                senderDskSeedB64: myDskSeed,
                                scope: wireScope,
                                origin: scOrigin
                            ) else { continue }
                            let baseVer = wrapsById[wrapRecId]?.ver ?? versions["\(sc.scope)|vault_key_wrap|\(wrapRecId)"] ?? 0
                            changes.append([
                                "kind": "vault_key_wrap",
                                "record_id": wrapRecId,
                                "base_version": baseVer,
                                "op": "merge_patch",
                                "patch": [
                                    "recipient_key_device_id": tgt.keyDeviceId,
                                    "recipient_dek_public_key_b64": tgt.dekPub,
                                    "sender_dsk_public_key_b64": myDskPub,
                                    "wrap": wrapDict,
                                ],
                            ])
                        }
                    }

                    // Push local deletions for this scope
                    for (delKey, delMeta) in pendingDeletesSnapshot where delMeta.scope == sc.scope {
                        let parts = delKey.split(separator: "|", maxSplits: 1)
                        guard parts.count == 2 else { continue }
                        let delKind = String(parts[0])
                        let delRid = String(parts[1])
                        guard let delBaseVer = scopeServerVersions[delKey], delBaseVer > 0 else {
                            appliedDeleteKeys.insert(delKey)
                            continue
                        }
                        changes.append([
                            "kind": delKind,
                            "record_id": delRid,
                            "base_version": delBaseVer,
                            "op": "delete",
                        ])
                    }

                    for grp in groupsSnapshot where (grp.vaultId.isEmpty ? "personal" : grp.vaultId) == sc.scope {
                        let syncKey = "group|\(grp.id)"
                        if dirtySnapshot[syncKey] == nil && scopeServerVersions[syncKey] != nil { continue }
                        let baseVer = scopeServerVersions[syncKey] ?? versions["\(sc.scope)|\(syncKey)"] ?? 0
                        var patch = grp.toRustDict()
                        patch.removeValue(forKey: "id")
                        patch["vault_id"] = wireScope
                        changes.append([
                            "kind": "group",
                            "record_id": grp.id,
                            "base_version": baseVer,
                            "op": "merge_patch",
                            "patch": patch,
                        ])
                    }
                    for host in hostsSnapshot where host.protocolKind != .localPty && (host.vaultId.isEmpty ? "personal" : host.vaultId) == sc.scope {
                        let syncKey = "host|\(host.id)"
                        if dirtySnapshot[syncKey] == nil && scopeServerVersions[syncKey] != nil { continue }
                        let baseVer = scopeServerVersions[syncKey] ?? versions["\(sc.scope)|\(syncKey)"] ?? 0
                        var patch = host.toRustDict()
                        patch.removeValue(forKey: "id")
                        patch["vault_id"] = wireScope
                        // Never transmit hook strings if scope disables hook_sync; keep metadata strictly non-secret.
                        patch.removeValue(forKey: "pre_connect_hook")
                        patch.removeValue(forKey: "post_disconnect_hook")
                        changes.append([
                            "kind": "host",
                            "record_id": host.id,
                            "base_version": baseVer,
                            "op": "merge_patch",
                            "patch": patch,
                        ])
                    }
                    for kc in keychainSnapshot where (kc.vaultId.isEmpty ? "personal" : kc.vaultId) == sc.scope {
                        let syncKey = "keychain_item|\(kc.id)"
                        let localSec = activeVkB64 != nil
                            ? NativeSecretVault.get(account: "key:\(kc.id)", namespace: "host-secrets", vaultPath: vPath)
                            : nil
                        let needsSecretBackfill = !serverKeychainHasEnvelope.contains(kc.id) && !(localSec ?? "").isEmpty
                        if dirtySnapshot[syncKey] == nil && scopeServerVersions[syncKey] != nil && !needsSecretBackfill { continue }
                        let baseVer = scopeServerVersions[syncKey] ?? versions["\(sc.scope)|\(syncKey)"] ?? 0
                        var patch = kc.toRustDict()
                        patch.removeValue(forKey: "id")
                        patch.removeValue(forKey: "local_secret_handle")
                        patch["vault_id"] = wireScope
                        if let vkB64 = activeVkB64,
                           let sec = localSec, !sec.isEmpty,
                           let envDict = NativeCloud.sealKeychainSecret(
                               vkB64: vkB64,
                               kv: activeKv,
                               origin: scOrigin,
                               scope: wireScope,
                               recordId: kc.id,
                               kind: kc.kind,
                               secret: sec
                           )
                        {
                            patch["secret_envelope"] = envDict
                        }
                        changes.append([
                            "kind": "keychain_item",
                            "record_id": kc.id,
                            "base_version": baseVer,
                            "op": "merge_patch",
                            "patch": patch,
                        ])
                    }
                    for tun in tunnelsSnapshot where (tun.vaultId.isEmpty ? "personal" : tun.vaultId) == sc.scope {
                        let syncKey = "tunnel_rule|\(tun.id)"
                        if dirtySnapshot[syncKey] == nil && scopeServerVersions[syncKey] != nil { continue }
                        let baseVer = scopeServerVersions[syncKey] ?? versions["\(sc.scope)|\(syncKey)"] ?? 0
                        var patch = tun.toRustDict()
                        patch.removeValue(forKey: "id")
                        patch["vault_id"] = wireScope
                        changes.append([
                            "kind": "tunnel_rule",
                            "record_id": tun.id,
                            "base_version": baseVer,
                            "op": "merge_patch",
                            "patch": patch,
                        ])
                    }
                    for snip in snippetsSnapshot where (snip.vaultId.isEmpty ? "personal" : snip.vaultId) == sc.scope {
                        let syncKey = "snippet|\(snip.id)"
                        if dirtySnapshot[syncKey] == nil && scopeServerVersions[syncKey] != nil { continue }
                        let baseVer = scopeServerVersions[syncKey] ?? versions["\(sc.scope)|\(syncKey)"] ?? 0
                        var patch = snip.toRustDict()
                        patch.removeValue(forKey: "id")
                        patch["vault_id"] = wireScope
                        changes.append([
                            "kind": "snippet",
                            "record_id": snip.id,
                            "base_version": baseVer,
                            "op": "merge_patch",
                            "patch": patch,
                        ])
                    }
                    for ws in workspacesSnapshot where (ws.vaultId.isEmpty ? "personal" : ws.vaultId) == sc.scope {
                        let syncKey = "workspace|\(ws.id)"
                        if dirtySnapshot[syncKey] == nil && scopeServerVersions[syncKey] != nil { continue }
                        let baseVer = scopeServerVersions[syncKey] ?? versions["\(sc.scope)|\(syncKey)"] ?? 0
                        var patch = ws.toRustDict()
                        patch.removeValue(forKey: "id")
                        patch["vault_id"] = wireScope
                        changes.append([
                            "kind": "workspace",
                            "record_id": ws.id,
                            "base_version": baseVer,
                            "op": "merge_patch",
                            "patch": patch,
                        ])
                    }
                    guard !changes.isEmpty else { continue }
                    var batchToPush = changes
                    for attempt in 0 ..< 2 where !batchToPush.isEmpty {
                        let pushPayload: [String: Any] = [
                            "epoch": sc.epoch,
                            "changes": batchToPush,
                        ]
                        var retryBatch: [[String: Any]] = []
                        var byKey: [String: [String: Any]] = [:]
                        for ch in batchToPush {
                            if let ck = ch["kind"] as? String, let cr = ch["record_id"] as? String {
                                byKey["\(ck)|\(cr)"] = ch
                            }
                        }
                        if let data = try? JSONSerialization.data(withJSONObject: pushPayload),
                           let bodyJSON = String(data: data, encoding: .utf8),
                           let res = NativeCloud.syncPush(origin: scOrigin, token: scToken, dskSeedB64: myDskSeed, scope: wireScope, payloadJSON: bodyJSON),
                           let results = res["results"] as? [[String: Any]]
                        {
                            for r in results {
                                let status = (r["status"] as? String) ?? ""
                                let kind = (r["kind"] as? String) ?? ""
                                let rid = (r["record_id"] as? String) ?? ""
                                let rKey = "\(kind)|\(rid)"
                                if status == "applied", let newVer = (r["version"] as? NSNumber)?.int64Value {
                                    versions["\(sc.scope)|\(kind)|\(rid)"] = newVer
                                    pushedCount += 1
                                    if (byKey[rKey]?["op"] as? String) == "delete" {
                                        appliedDeleteKeys.insert(rKey)
                                    } else {
                                        appliedPushKeys.insert(rKey)
                                    }
                                } else if status == "conflict",
                                          let cur = r["current"] as? [String: Any],
                                          let curVer = (cur["version"] as? NSNumber)?.int64Value
                                {
                                    versions["\(sc.scope)|\(kind)|\(rid)"] = curVer
                                    if attempt == 0, var retryCh = byKey[rKey] {
                                        retryCh["base_version"] = curVer
                                        retryBatch.append(retryCh)
                                    }
                                }
                            }
                        }
                        batchToPush = retryBatch
                    }
                }
                return (
                    pulledGroups, pulledHosts, pulledKeychain, pulledTunnels, pulledSnippets, pulledWorkspaces,
                    deletedGroupIds, deletedHostIds, deletedKeychainIds, deletedTunnelIds, deletedSnippetIds, deletedWorkspaceIds,
                    appliedPushKeys, appliedDeleteKeys,
                    versions, pushedCount, pulledCount
                )
            }.value

            // Clear dirty/delete markers ONLY for records not edited again while sync was in flight!
            var dirtyStateChanged = false
            for ak in outcome.appliedPushKeys {
                if let curG = self.dirtySyncKeys[ak], let snapG = dirtySnapshot[ak], curG == snapG {
                    self.dirtySyncKeys.removeValue(forKey: ak)
                    dirtyStateChanged = true
                }
            }
            for dk in outcome.appliedDeleteKeys {
                if let curD = self.pendingDeleteKeys[dk], let snapD = pendingDeletesSnapshot[dk], curD.gen == snapD.gen {
                    self.pendingDeleteKeys.removeValue(forKey: dk)
                    dirtyStateChanged = true
                }
            }
            if dirtyStateChanged {
                self.saveSyncDirtyState()
            }

            let dirtyAfter = self.dirtySyncKeys
            let pendingDelAfter = self.pendingDeleteKeys
            let isProtected: (String, String) -> Bool = { kind, id in
                let sk = "\(kind)|\(id)"
                return dirtyAfter[sk] != nil
                    || pendingDelAfter[sk] != nil
                    || outcome.appliedPushKeys.contains(sk)
            }

            var changed = false
            for gid in outcome.deletedGroupIds where !isProtected("group", gid) {
                let before = self.groups.count
                self.groups.removeAll { $0.id == gid }
                if self.groups.count != before { changed = true }
            }
            for hid in outcome.deletedHostIds where !isProtected("host", hid) {
                let before = self.hosts.count
                self.hosts.removeAll { $0.id == hid && $0.protocolKind != .localPty }
                if self.hosts.count != before { changed = true }
            }
            for kid in outcome.deletedKeychainIds where !isProtected("keychain_item", kid) {
                let before = self.keychainItems.count
                self.keychainItems.removeAll { $0.id == kid }
                if self.keychainItems.count != before { changed = true }
            }
            for tid in outcome.deletedTunnelIds where !isProtected("tunnel_rule", tid) {
                let before = self.tunnels.count
                self.tunnels.removeAll { $0.id == tid }
                if self.tunnels.count != before { changed = true }
            }
            for sid in outcome.deletedSnippetIds where !isProtected("snippet", sid) {
                let before = self.snippets.count
                self.snippets.removeAll { $0.id == sid }
                if self.snippets.count != before { changed = true }
            }
            for wid in outcome.deletedWorkspaceIds where !isProtected("workspace", wid) {
                let before = self.workspaces.count
                self.workspaces.removeAll { $0.id == wid }
                if self.workspaces.count != before { changed = true }
            }
            for grp in outcome.pulledGroups where !isProtected("group", grp.id) {
                if let idx = self.groups.firstIndex(where: { $0.id == grp.id }) {
                    if self.groups[idx] != grp {
                        self.groups[idx] = grp
                        changed = true
                    }
                } else {
                    self.groups.append(grp)
                    changed = true
                }
            }
            for host in outcome.pulledHosts where !isProtected("host", host.id) {
                if let idx = self.hosts.firstIndex(where: { $0.id == host.id }) {
                    if self.hosts[idx] != host {
                        self.hosts[idx] = host
                        changed = true
                    }
                } else {
                    self.hosts.append(host)
                    changed = true
                }
            }
            for kc in outcome.pulledKeychain where !isProtected("keychain_item", kc.id) {
                if let idx = self.keychainItems.firstIndex(where: { $0.id == kc.id }) {
                    if self.keychainItems[idx] != kc {
                        self.keychainItems[idx] = kc
                        changed = true
                    }
                } else {
                    self.keychainItems.append(kc)
                    changed = true
                }
            }
            for tun in outcome.pulledTunnels where !isProtected("tunnel_rule", tun.id) {
                if let idx = self.tunnels.firstIndex(where: { $0.id == tun.id }) {
                    if self.tunnels[idx] != tun {
                        self.tunnels[idx] = tun
                        changed = true
                    }
                } else {
                    self.tunnels.append(tun)
                    changed = true
                }
            }
            for snip in outcome.pulledSnippets where !isProtected("snippet", snip.id) {
                if let idx = self.snippets.firstIndex(where: { $0.id == snip.id }) {
                    if self.snippets[idx] != snip {
                        self.snippets[idx] = snip
                        changed = true
                    }
                } else {
                    self.snippets.append(snip)
                    changed = true
                }
            }
            for ws in outcome.pulledWorkspaces where !isProtected("workspace", ws.id) {
                if let idx = self.workspaces.firstIndex(where: { $0.id == ws.id }) {
                    if self.workspaces[idx] != ws {
                        self.workspaces[idx] = ws
                        changed = true
                    }
                } else {
                    self.workspaces.append(ws)
                    changed = true
                }
            }
            self.syncRecordVersions = outcome.versions
            if changed {
                self.isApplyingCloudSync = true
                self.saveVault()
                self.isApplyingCloudSync = false
            }
            self.saveCachedCloudProfile()
            self.syncStatusText = "Synced \(scopesSnapshot.count) vault(s) · ↑\(outcome.pushedCount) ↓\(outcome.pulledCount)"
            if interactive {
                self.showToast(self.syncStatusText)
            }
            if self.localEditGen > editGenSnapshot && !self.syncSessionExpired {
                let stateRef = self
                Task { @MainActor in
                    stateRef.syncAllVaults(interactive: false)
                }
            }
        }
    }

    public func createOrganization(name: String, slug: String, serverId: String? = nil) {
        let targetOrigin: String
        let initialToken: String
        let initialRefresh: String?
        let targetLabel: String?
        if let sid = serverId, !sid.isEmpty, let srv = linkedServers.first(where: { $0.id == sid }) {
            guard let lt = loadVaultSecret(account: "linked:\(sid):access-token", namespace: "cloud"), !lt.isEmpty else {
                cloudError = "Sign in to \(srv.label) first."
                return
            }
            targetOrigin = srv.origin
            initialToken = lt
            initialRefresh = loadVaultSecret(account: "linked:\(sid):refresh-token", namespace: "cloud")
            targetLabel = srv.label
        } else {
            guard let tok = accessToken, !tok.isEmpty else {
                cloudError = "Sign in to TermBase Cloud first."
                return
            }
            targetOrigin = serverOrigin
            initialToken = tok
            initialRefresh = refreshToken
            targetLabel = nil
        }
        let clientId = Self.oauthClientId
        let cleanName = name.trimmingCharacters(in: .whitespacesAndNewlines)
        let cleanSlug = slug.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard !cleanName.isEmpty, cleanSlug.count >= 2 else {
            cloudError = "Organization name and valid slug (2+ characters) are required."
            return
        }
        cloudLoading = true
        cloudError = nil
        Task {
            let outcome = await Task.detached(priority: .userInitiated) {
                var activeToken = initialToken
                var rotatedAccess: String? = nil
                var rotatedRefresh: String? = nil
                var res = NativeCloud.createOrg(origin: targetOrigin, token: activeToken, name: cleanName, slug: cleanSlug)
                if case let .failure(err) = res,
                   Self.isAuthExpiredMessage(err.localizedDescription),
                   let rt = initialRefresh, !rt.isEmpty,
                   case let .success(bundle) = NativeCloud.refreshOAuthToken(origin: targetOrigin, clientId: clientId, refreshToken: rt)
                {
                    activeToken = bundle.accessToken
                    rotatedAccess = bundle.accessToken
                    rotatedRefresh = bundle.refreshToken
                    res = NativeCloud.createOrg(origin: targetOrigin, token: activeToken, name: cleanName, slug: cleanSlug)
                }
                return (res: res, rotatedAccess: rotatedAccess, rotatedRefresh: rotatedRefresh)
            }.value
            self.cloudLoading = false
            if let nextAccess = outcome.rotatedAccess, !nextAccess.isEmpty {
                if let sid = serverId, !sid.isEmpty {
                    self.saveVaultSecret(nextAccess, account: "linked:\(sid):access-token", namespace: "cloud")
                } else {
                    self.accessToken = nextAccess
                    self.saveVaultSecret(nextAccess, account: "oauth-access-token", namespace: "cloud")
                }
            }
            if let nextRefresh = outcome.rotatedRefresh, !nextRefresh.isEmpty {
                if let sid = serverId, !sid.isEmpty {
                    self.saveVaultSecret(nextRefresh, account: "linked:\(sid):refresh-token", namespace: "cloud")
                } else {
                    self.refreshToken = nextRefresh
                    self.saveVaultSecret(nextRefresh, account: "oauth-refresh-token", namespace: "cloud")
                }
            }
            switch outcome.res {
            case let .success(rawOrg):
                let org = CloudOrgSummary(
                    id: rawOrg.id,
                    name: rawOrg.name,
                    slug: rawOrg.slug,
                    role: rawOrg.role,
                    serverId: serverId,
                    serverLabel: targetLabel,
                    serverOrigin: serverId == nil ? nil : targetOrigin
                )
                self.orgs.removeAll { $0.id == org.id && $0.serverId == org.serverId }
                self.orgs.append(org)
                self.selectedOrgId = org.id
                self.saveCachedCloudProfile()
                self.showToast("Created organization \"\(org.name)\"")
                self.refreshCloudAccount()
            case let .failure(err):
                self.cloudError = err.localizedDescription
                self.showToast("Could not create organization: \(err.localizedDescription)")
            }
        }
    }

    public func createTeam(orgId: String, name: String, slug: String, parentTeamId: String? = nil) {
        let owningOrg = orgs.first(where: { $0.id == orgId })
        let serverId = owningOrg?.serverId
        let targetOrigin: String
        let initialToken: String
        let initialRefresh: String?
        if let sid = serverId, !sid.isEmpty, let srv = linkedServers.first(where: { $0.id == sid }) {
            guard let lt = loadVaultSecret(account: "linked:\(sid):access-token", namespace: "cloud"), !lt.isEmpty else {
                cloudError = "Sign in to \(srv.label) first."
                return
            }
            targetOrigin = srv.origin
            initialToken = lt
            initialRefresh = loadVaultSecret(account: "linked:\(sid):refresh-token", namespace: "cloud")
        } else {
            guard let tok = accessToken, !tok.isEmpty else {
                cloudError = "Sign in to TermBase Cloud first."
                return
            }
            targetOrigin = serverOrigin
            initialToken = tok
            initialRefresh = refreshToken
        }
        let clientId = Self.oauthClientId
        let cleanName = name.trimmingCharacters(in: .whitespacesAndNewlines)
        let cleanSlug = slug.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard !cleanName.isEmpty, cleanSlug.count >= 2 else {
            cloudError = "Team name and valid slug (2+ characters) are required."
            return
        }
        cloudLoading = true
        cloudError = nil
        Task {
            let outcome = await Task.detached(priority: .userInitiated) {
                var activeToken = initialToken
                var rotatedAccess: String? = nil
                var rotatedRefresh: String? = nil
                var res = NativeCloud.createTeam(origin: targetOrigin, token: activeToken, orgId: orgId, name: cleanName, slug: cleanSlug, parentTeamId: parentTeamId)
                if case let .failure(err) = res,
                   Self.isAuthExpiredMessage(err.localizedDescription),
                   let rt = initialRefresh, !rt.isEmpty,
                   case let .success(bundle) = NativeCloud.refreshOAuthToken(origin: targetOrigin, clientId: clientId, refreshToken: rt)
                {
                    activeToken = bundle.accessToken
                    rotatedAccess = bundle.accessToken
                    rotatedRefresh = bundle.refreshToken
                    res = NativeCloud.createTeam(origin: targetOrigin, token: activeToken, orgId: orgId, name: cleanName, slug: cleanSlug, parentTeamId: parentTeamId)
                }
                return (res: res, rotatedAccess: rotatedAccess, rotatedRefresh: rotatedRefresh)
            }.value
            self.cloudLoading = false
            if let nextAccess = outcome.rotatedAccess, !nextAccess.isEmpty {
                if let sid = serverId, !sid.isEmpty {
                    self.saveVaultSecret(nextAccess, account: "linked:\(sid):access-token", namespace: "cloud")
                } else {
                    self.accessToken = nextAccess
                    self.saveVaultSecret(nextAccess, account: "oauth-access-token", namespace: "cloud")
                }
            }
            if let nextRefresh = outcome.rotatedRefresh, !nextRefresh.isEmpty {
                if let sid = serverId, !sid.isEmpty {
                    self.saveVaultSecret(nextRefresh, account: "linked:\(sid):refresh-token", namespace: "cloud")
                } else {
                    self.refreshToken = nextRefresh
                    self.saveVaultSecret(nextRefresh, account: "oauth-refresh-token", namespace: "cloud")
                }
            }
            switch outcome.res {
            case let .success(rawTeam):
                let team = CloudTeamSummary(
                    id: rawTeam.id,
                    name: rawTeam.name,
                    parentTeamId: rawTeam.parentTeamId,
                    organizationId: rawTeam.organizationId,
                    role: rawTeam.role,
                    serverId: serverId,
                    serverLabel: owningOrg?.serverLabel,
                    serverOrigin: owningOrg?.serverOrigin
                )
                self.allTeams.removeAll { $0.id == team.id && $0.serverId == team.serverId }
                self.allTeams.append(team)
                if self.selectedOrgId == orgId {
                    self.orgTeams.removeAll { $0.id == team.id }
                    self.orgTeams.append(team)
                }
                self.saveCachedCloudProfile()
                self.showToast("Created team \"\(team.name)\"")
                self.refreshCloudAccount()
            case let .failure(err):
                self.cloudError = err.localizedDescription
                self.showToast("Could not create team: \(err.localizedDescription)")
            }
        }
    }

    private nonisolated static func isAuthExpiredMessage(_ message: String) -> Bool {
        let low = message.lowercased()
        return low.contains("401") || low.contains("unauthorized") || low.contains("expired") || low.contains("invalid token")
    }

    public func selectWorkspace(scope: String, name: String, role: VaultRole) {
        activeVaultScope = scope
        activeVaultName = name
        activeVaultRole = role
        activeGroupId = nil
        let wire: String
        if scope.hasPrefix("server:"), let r = scope.range(of: "::") {
            wire = String(scope[r.upperBound...])
        } else {
            wire = scope
        }
        if wire.hasPrefix("org:") {
            let orgId = String(wire.dropFirst(4))
            selectOrg(orgId)
        }
    }

    public func selectOrg(_ orgId: String) {
        selectedOrgId = orgId
        let owningOrg = orgs.first(where: { $0.id == orgId })
        let cached = allTeams.filter { $0.organizationId == orgId && $0.serverId == owningOrg?.serverId }
        if !cached.isEmpty {
            orgTeams = cached
        }
        let targetOrigin = owningOrg?.serverOrigin ?? serverOrigin
        let token: String?
        if let sid = owningOrg?.serverId, !sid.isEmpty {
            token = loadVaultSecret(account: "linked:\(sid):access-token", namespace: "cloud")
        } else {
            token = accessToken
        }
        guard let token, !token.isEmpty else { return }
        let sid = owningOrg?.serverId
        let sLbl = owningOrg?.serverLabel
        Task {
            let teams = await Task.detached(priority: .userInitiated) {
                NativeCloud.listTeams(origin: targetOrigin, token: token, orgId: orgId, serverId: sid, serverLabel: sLbl)
            }.value
            if self.selectedOrgId == orgId {
                self.orgTeams = teams
            }
            self.allTeams.removeAll { $0.organizationId == orgId && $0.serverId == sid }
            self.allTeams.append(contentsOf: teams)
            self.saveCachedCloudProfile()
        }
    }

    public func acceptInvitation(_ inv: CloudIncomingInvitation) {
        let targetOrigin = inv.serverOrigin ?? serverOrigin
        let token: String?
        if let sid = inv.serverId, !sid.isEmpty {
            token = loadVaultSecret(account: "linked:\(sid):access-token", namespace: "cloud")
        } else {
            token = accessToken
        }
        guard let token, !token.isEmpty else { return }
        Task {
            let ok = await Task.detached(priority: .userInitiated) {
                NativeCloud.acceptInvitation(origin: targetOrigin, token: token, kind: inv.kind, id: inv.id)
            }.value
            if ok {
                self.showToast("Joined \(inv.targetName)")
                self.refreshCloudAccount()
            } else {
                self.cloudError = "Failed to accept invitation"
                self.showToast("Failed to accept invitation")
            }
        }
    }

    public func declineInvitation(_ inv: CloudIncomingInvitation) {
        let targetOrigin = inv.serverOrigin ?? serverOrigin
        let token: String?
        if let sid = inv.serverId, !sid.isEmpty {
            token = loadVaultSecret(account: "linked:\(sid):access-token", namespace: "cloud")
        } else {
            token = accessToken
        }
        guard let token, !token.isEmpty else { return }
        Task {
            let ok = await Task.detached(priority: .userInitiated) {
                NativeCloud.declineInvitation(origin: targetOrigin, token: token, kind: inv.kind, id: inv.id)
            }.value
            if ok {
                self.incomingInvitations.removeAll { $0.id == inv.id && $0.serverId == inv.serverId }
                self.showToast("Declined invitation to \(inv.targetName)")
            }
        }
    }

    public func signOut() {
        pendingAutoSyncTask?.cancel()
        for ls in linkedServers {
            deleteVaultSecret(account: "linked:\(ls.id):access-token", namespace: "cloud")
            deleteVaultSecret(account: "linked:\(ls.id):refresh-token", namespace: "cloud")
        }
        accessToken = nil
        refreshToken = nil
        syncSessionExpired = false
        account = nil
        orgs = []
        orgTeams = []
        allTeams = []
        incomingInvitations = []
        syncScopes = []
        linkedServers = []
        selectedOrgId = nil
        lastRegisteredAccountId = nil
        activeVaultScope = "personal"
        activeVaultName = "Personal Vault"
        activeVaultRole = .owner
        syncStatusText = "Local Vault"
        clearCachedCloudProfile()
        deleteVaultSecret(account: "oauth-access-token", namespace: "cloud", legacyService: "app.termbase.cloud")
        deleteVaultSecret(account: "oauth-refresh-token", namespace: "cloud", legacyService: "app.termbase.cloud")
    }

    // MARK: - Inline AI Shell Composer (`tb-ai` + `tb-safemode`)

    public func composeAICommand(prompt: String, apiKey: String?, host: SavedHost?) {
        let env = host?.environment ?? .default
        let prov = aiProvider
        let base = aiBaseUrl.isEmpty ? nil : aiBaseUrl
        let key = (apiKey?.isEmpty == false)
            ? apiKey
            : (prov == "cloudflare" ? accessToken : loadVaultSecret(account: "ai:\(prov)", namespace: "ai", legacyService: "app.termbase.ai"))
        aiLoading = true
        aiError = nil
        aiResult = nil
        Task {
            let res = await Task.detached(priority: .userInitiated) {
                NativeAI.compose(provider: prov, apiKey: key, baseUrl: base, prompt: prompt, environment: env)
            }.value
            self.aiLoading = false
            switch res {
            case let .success(r):
                self.aiResult = r
            case let .failure(err):
                self.aiError = err.localizedDescription
            }
        }
    }

    // MARK: - Real End-to-End Signed Ed25519 OTA Updater

    public func performOtaCheck() {
        Task { await checkForUpdatesAsync(silent: false) }
    }

    public func checkForUpdatesAsync(silent: Bool = false) async {
        guard !isCheckingForUpdates else { return }
        if case .downloading = updateStatus { return }
        if case .verifying = updateStatus { return }
        if case .readyToInstall = updateStatus { return }

        isCheckingForUpdates = true
        if !silent {
            updateStatus = .checking
            otaState = .checking
        }
        defer { isCheckingForUpdates = false }

        do {
            let (resp, verified) = try await TermBaseUpdater.checkForUpdates(serverOrigin: serverOrigin)
            if resp.updates_disabled == true {
                let msg = resp.message ?? "Updates are managed by your administrator on this server."
                updateStatus = .disabled(msg)
                otaState = .upToDate(version: TermBaseUpdater.currentAppVersion)
            } else if resp.update_available, let art = resp.artifact {
                updateStatus = .available(resp, signatureVerified: verified)
                otaState = .available(version: resp.latest_version, notes: resp.release_notes, url: art.download_url)
            } else {
                updateStatus = .upToDate(version: TermBaseUpdater.currentAppVersion, build: TermBaseUpdater.currentAppBuild)
                otaState = .upToDate(version: TermBaseUpdater.currentAppVersion)
            }
        } catch {
            if !silent {
                updateStatus = .failed(error.localizedDescription)
                otaState = .error(error.localizedDescription)
            }
        }
    }

    public func downloadAndStageUpdateAsync() async {
        guard case let .available(resp, _) = updateStatus else { return }
        updateStatus = .downloading(progress: 0, bytesReceived: 0, totalBytes: resp.artifact?.size_bytes ?? 0)
        do {
            let stagedURL = try await TermBaseUpdater.downloadAndStageUpdate(
                response: resp,
                onProgress: { [weak self] frac, recv, total in
                    Task { @MainActor in
                        self?.updateStatus = .downloading(progress: frac, bytesReceived: recv, totalBytes: total)
                    }
                },
                onStage: { [weak self] stage in
                    Task { @MainActor in
                        self?.updateStatus = .verifying(stage)
                    }
                }
            )
            updateStatus = .readyToInstall(stagedAppURL: stagedURL, version: resp.latest_version, build: resp.build_number)
        } catch {
            updateStatus = .failed(error.localizedDescription)
        }
    }

    public func dismissAllModals() {
        aiComposerVisible = false
        commandPaletteVisible = false
        accountModalVisible = false
        newHostSheetVisible = false
        newGroupSheetVisible = false
        importSheetVisible = false
        updateSheetVisible = false
        inspectingHost = nil
        keychainEditorVisible = false
        editingKeychainItem = nil
        inspectingKeychainItem = nil
        tunnelEditorVisible = false
        editingTunnel = nil
        inspectingTunnel = nil
        snippetEditorVisible = false
        editingSnippet = nil
        inspectingSnippet = nil
        workspaceEditorVisible = false
        editingWorkspace = nil
        inspectingWorkspace = nil
        inspectingKnownHost = nil
    }

    public func installStagedUpdateAndQuit(quit: @escaping () -> Void) {
        guard case let .readyToInstall(stagedAppURL, _, _) = updateStatus else { return }
        do {
            isInstallingUpdate = true
            teardownAllRuntimeResources()
            try TermBaseUpdater.launchAtomicSwapAndRelaunch(stagedAppURL: stagedAppURL)
            quit()
        } catch {
            isInstallingUpdate = false
            updateStatus = .failed(error.localizedDescription)
        }
    }

    public func showToast(_ message: String) {
        statusToast = message
        Task {
            try? await Task.sleep(for: .seconds(3))
            if self.statusToast == message {
                self.statusToast = nil
            }
        }
    }
}
