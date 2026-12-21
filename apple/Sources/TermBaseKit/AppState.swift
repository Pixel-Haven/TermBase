import Foundation
import Observation

public enum VaultRole: String, CaseIterable, Sendable {
    case owner = "Owner"
    case admin = "Admin"
    case member = "Member"
    case readonly = "ReadOnly"

    public var canWrite: Bool { self != .readonly }
}

public enum ConnectionProtocol: String, CaseIterable, Sendable {
    case ssh = "SSH"
    case mosh = "MOSH"
    case telnet = "TELNET"
    case serial = "SERIAL"
    case localPty = "PTY"
    case awsSsm = "SSM"
    case kubectlExec = "K8S"
}

public struct SavedHost: Identifiable, Hashable, Sendable {
    public let id: String
    public var label: String
    public var username: String
    public var address: String
    public var port: UInt16
    public var protocolKind: ConnectionProtocol
    public var environment: EnvironmentTier
    public var safeMode: SafeModeLevel
    public var groupName: String
    public var jumpSummary: String

    public init(
        id: String,
        label: String,
        username: String,
        address: String,
        port: UInt16,
        protocolKind: ConnectionProtocol,
        environment: EnvironmentTier,
        safeMode: SafeModeLevel,
        groupName: String,
        jumpSummary: String
    ) {
        self.id = id
        self.label = label
        self.username = username
        self.address = address
        self.port = port
        self.protocolKind = protocolKind
        self.environment = environment
        self.safeMode = safeMode
        self.groupName = groupName
        self.jumpSummary = jumpSummary
    }
}

public struct PortForwardRule: Identifiable, Hashable, Sendable {
    public let id: String
    public var label: String
    public var direction: String
    public var bindEndpoint: String
    public var bastionHost: String
    public var targetEndpoint: String
    public var active: Bool
    public var environment: EnvironmentTier

    public init(id: String, label: String, direction: String, bindEndpoint: String, bastionHost: String, targetEndpoint: String, active: Bool, environment: EnvironmentTier) {
        self.id = id
        self.label = label
        self.direction = direction
        self.bindEndpoint = bindEndpoint
        self.bastionHost = bastionHost
        self.targetEndpoint = targetEndpoint
        self.active = active
        self.environment = environment
    }
}

public enum WorkspaceTabKind: Hashable, Sendable {
    case vaults
    case terminal(hostID: String)
    case sftp
    case portForwarding
}

public struct OpenTab: Identifiable, Hashable, Sendable {
    public let id: String
    public var title: String
    public var kind: WorkspaceTabKind
    public var environment: EnvironmentTier

    public init(id: String, title: String, kind: WorkspaceTabKind, environment: EnvironmentTier) {
        self.id = id
        self.title = title
        self.kind = kind
        self.environment = environment
    }
}

public enum OtaUpdateState: Equatable, Sendable {
    case idle
    case checking
    case upToDate(version: String)
    case available(version: String, notes: String)
    case error(String)
}

@MainActor
@Observable
public final class TermBaseAppState {
    public var themeMode: TermBaseThemeMode = .dark
    public var serverOrigin: String = "https://api.termbase.app"
    public var isSelfHosted: Bool = false
    public var activeVaultName: String = "Org: PixelHaven"
    public var activeVaultRole: VaultRole = .admin
    public var searchQuery: String = ""
    public var selectedHostID: String = "prod-api-01"
    public var activeTabID: String = "vaults"
    public var broadcastEnabled: Bool = false
    public var aiComposerVisible: Bool = false
    public var commandPaletteVisible: Bool = false
    public var pendingSafeModeChallenge: SafeModeChallengeInfo?
    public var otaState: OtaUpdateState = .idle
    public var syncStatusText: String = "E2EE Synced (tb1)"
    public var showCloseWindowConfirm: Bool = false

    public var openTabs: [OpenTab] = [
        OpenTab(id: "term-prod-api-01", title: "prod-api-01", kind: .terminal(hostID: "prod-api-01"), environment: .production),
        OpenTab(id: "sftp-main", title: "SFTP: Local ⇄ Remote", kind: .sftp, environment: .local),
        OpenTab(id: "tunnels-main", title: "Port Forwarding", kind: .portForwarding, environment: .staging),
    ]

    public var hosts: [SavedHost] = [
        SavedHost(id: "prod-api-01", label: "prod-api-01", username: "deploy", address: "10.0.4.12", port: 22, protocolKind: .ssh, environment: .production, safeMode: .guarded, groupName: "Production Bastions", jumpSummary: "via bastion-sg"),
        SavedHost(id: "db-primary-pg18", label: "db-primary-pg18", username: "postgres", address: "10.0.4.20", port: 22, protocolKind: .ssh, environment: .production, safeMode: .guarded, groupName: "Production Bastions", jumpSummary: "via bastion-sg"),
        SavedHost(id: "staging-k8s-02", label: "staging-k8s-02", username: "sre", address: "pod/worker-7c9d4", port: 0, protocolKind: .kubectlExec, environment: .staging, safeMode: .alert, groupName: "Staging K8s", jumpSummary: "ns/platform"),
        SavedHost(id: "aws-eks-prod", label: "aws-eks-prod", username: "ssm-user", address: "i-0a9f24bc81e04", port: 0, protocolKind: .awsSsm, environment: .production, safeMode: .guarded, groupName: "Production Bastions", jumpSummary: "AWS SSM"),
        SavedHost(id: "local-shell", label: "Local Shell (zsh)", username: NSUserName(), address: "localhost", port: 0, protocolKind: .localPty, environment: .local, safeMode: .off, groupName: "Local", jumpSummary: "Unix openpty"),
    ]

    public var tunnels: [PortForwardRule] = [
        PortForwardRule(id: "t1", label: "Prod PostgreSQL 18", direction: "Local -L", bindEndpoint: "127.0.0.1:5432", bastionHost: "bastion-sg", targetEndpoint: "db-primary.internal:5432", active: true, environment: .production),
        PortForwardRule(id: "t2", label: "VPC SOCKS5 Proxy", direction: "Dynamic -D", bindEndpoint: "127.0.0.1:1080", bastionHost: "bastion-sg", targetEndpoint: "Dynamic SOCKS5", active: true, environment: .production),
    ]

    public init() {}

    public var palette: TermBasePalette {
        TermBasePalette.forMode(themeMode)
    }

    public var filteredHosts: [SavedHost] {
        let q = searchQuery.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if q.isEmpty { return hosts }
        return hosts.filter {
            $0.label.lowercased().contains(q)
                || $0.address.lowercased().contains(q)
                || $0.groupName.lowercased().contains(q)
                || $0.protocolKind.rawValue.lowercased().contains(q)
        }
    }

    /// Opens a tab and automatically selects it per `AGENTS.md` §4 ergonomics contract.
    public func openHostTab(_ host: SavedHost) {
        let tabID = "term-\(host.id)"
        if !openTabs.contains(where: { $0.id == tabID }) {
            openTabs.append(OpenTab(id: tabID, title: host.label, kind: .terminal(hostID: host.id), environment: host.environment))
        }
        activeTabID = tabID
    }

    public func closeActiveTab() {
        guard activeTabID != "vaults" else {
            if openTabs.contains(where: { $0.environment == .production || $0.environment == .staging }) {
                showCloseWindowConfirm = true
            }
            return
        }
        openTabs.removeAll { $0.id == activeTabID }
        activeTabID = openTabs.last?.id ?? "vaults"
    }

    /// Evaluates a candidate command via Rust `tb-safemode` before transmission to PTY.
    public func evaluateCommandBeforeSend(_ command: String, host: SavedHost) -> Bool {
        if let challenge = NativeSafeMode.evaluate(command: command, environment: host.environment, level: host.safeMode, biometricPolicy: true) {
            pendingSafeModeChallenge = challenge
            return false
        }
        return true
    }

    /// Runtime origin switch between managed TermBase Cloud and any air-gapped self-hosted server.
    public func switchServerOrigin(_ origin: String) -> Bool {
        let trimmed = origin.trimmingCharacters(in: .whitespacesAndNewlines).trimmingCharacters(in: CharacterSet(charactersIn: "/"))
        guard trimmed.hasPrefix("https://") else { return false }
        serverOrigin = trimmed
        isSelfHosted = trimmed != "https://api.termbase.app"
        return true
    }

    /// Visible, non-blocking OTA check state machine (never silent).
    public func performOtaCheck() {
        otaState = .checking
        Task {
            try? await Task.sleep(for: .milliseconds(250))
            otaState = .upToDate(version: "1.0.0")
        }
    }
}
