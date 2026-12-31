import Foundation

public enum VaultRole: String, CaseIterable, Codable, Sendable {
    case owner = "Owner"
    case admin = "Admin"
    case member = "Member"
    case readonly = "ReadOnly"

    public var canWrite: Bool { self != .readonly }
}

public enum ConnectionProtocol: String, CaseIterable, Codable, Sendable {
    case ssh = "SSH"
    case rdp = "RDP"
    case mosh = "MOSH"
    case telnet = "TELNET"
    case serial = "SERIAL"
    case localPty = "PTY"
    case awsSsm = "SSM"
    case kubectlExec = "K8S"

    public var rustWire: String {
        switch self {
        case .ssh: return "ssh"
        case .rdp: return "rdp"
        case .mosh: return "mosh"
        case .telnet: return "telnet"
        case .serial: return "serial"
        case .localPty: return "local_pty"
        case .awsSsm: return "aws_ssm"
        case .kubectlExec: return "kubectl_exec"
        }
    }

    public static func fromRustWire(_ raw: String) -> ConnectionProtocol {
        switch raw {
        case "rdp": return .rdp
        case "mosh": return .mosh
        case "telnet": return .telnet
        case "serial": return .serial
        case "local_pty": return .localPty
        case "aws_ssm": return .awsSsm
        case "kubectl_exec": return .kubectlExec
        default: return .ssh
        }
    }

    public var defaultPort: UInt16 {
        switch self {
        case .ssh, .mosh: return 22
        case .rdp: return 3389
        case .telnet: return 23
        default: return 0
        }
    }

    public var displayName: String {
        switch self {
        case .ssh: return "SSHv2 Terminal"
        case .rdp: return "Remote Desktop (RDP)"
        case .mosh: return "Mosh (Mobile Shell)"
        case .telnet: return "Telnet"
        case .serial: return "Serial Console"
        case .localPty: return "Local Shell (PTY)"
        case .awsSsm: return "AWS SSM Session"
        case .kubectlExec: return "Kubernetes Exec"
        }
    }

    public var badgeCode: String {
        switch self {
        case .ssh: return "SH"
        case .rdp: return "RD"
        case .mosh: return "MO"
        case .telnet: return "TL"
        case .serial: return "SR"
        case .localPty: return ">_"
        case .awsSsm: return "SM"
        case .kubectlExec: return "K8"
        }
    }

    public var badgeColorHex: UInt32 {
        switch self {
        case .ssh: return 0x16A34A
        case .rdp: return 0x0284C7
        case .mosh: return 0x7C3AED
        case .telnet: return 0xD97706
        case .serial: return 0xB45309
        case .localPty: return 0x3F3F46
        case .awsSsm: return 0xEA580C
        case .kubectlExec: return 0x2563EB
        }
    }

    public var systemImage: String {
        switch self {
        case .ssh: return "terminal"
        case .rdp: return "display"
        case .mosh: return "bolt.horizontal"
        case .telnet: return "network"
        case .serial: return "cable.connector"
        case .localPty: return "apple.terminal"
        case .awsSsm: return "cloud"
        case .kubectlExec: return "shippingbox"
        }
    }
}

public struct RdpHostConfig: Hashable, Codable, Sendable {
    public var domain: String
    public var width: UInt16
    public var height: UInt16
    public var enableTls: Bool
    public var enableNla: Bool
    public var clipboardEnabled: Bool
    public var dynamicResize: Bool

    public init(
        domain: String = "",
        width: UInt16 = 1280,
        height: UInt16 = 800,
        enableTls: Bool = true,
        enableNla: Bool = true,
        clipboardEnabled: Bool = true,
        dynamicResize: Bool = true
    ) {
        self.domain = domain
        self.width = width
        self.height = height
        self.enableTls = enableTls
        self.enableNla = enableNla
        self.clipboardEnabled = clipboardEnabled
        self.dynamicResize = dynamicResize
    }

    public func toRustDict() -> [String: Any] {
        var d: [String: Any] = [
            "width": Int(width),
            "height": Int(height),
            "enable_tls": enableTls,
            "enable_nla": enableNla,
            "allow_standard_security": !enableTls && !enableNla,
            "clipboard_enabled": clipboardEnabled,
            "dynamic_resize": dynamicResize,
        ]
        if !domain.isEmpty { d["domain"] = domain }
        return d
    }

    public static func fromRustDict(_ d: [String: Any]) -> RdpHostConfig {
        RdpHostConfig(
            domain: d["domain"] as? String ?? "",
            width: UInt16(clamping: d["width"] as? Int ?? 1280),
            height: UInt16(clamping: d["height"] as? Int ?? 800),
            enableTls: d["enable_tls"] as? Bool ?? true,
            enableNla: d["enable_nla"] as? Bool ?? true,
            clipboardEnabled: d["clipboard_enabled"] as? Bool ?? true,
            dynamicResize: d["dynamic_resize"] as? Bool ?? true
        )
    }
}

public enum SidebarSection: String, CaseIterable, Identifiable, Sendable {
    case hosts = "Hosts"
    case sftp = "SFTP"
    case portForwarding = "Port Forwarding"
    case keychain = "Keychain"
    case snippets = "Snippets"
    case workspaces = "Workspaces"
    case knownHosts = "Known Hosts"
    case orgsAndTeams = "Org & Team Vaults"

    public var id: String { rawValue }

    public var systemImage: String {
        switch self {
        case .hosts: return "server.rack"
        case .sftp: return "folder.badge.gearshape"
        case .portForwarding: return "point.3.connected.trianglepath.dotted"
        case .keychain: return "key.fill"
        case .snippets: return "text.insert"
        case .workspaces: return "rectangle.split.2x2"
        case .knownHosts: return "checkmark.shield"
        case .orgsAndTeams: return "person.3.fill"
        }
    }
}

public enum HostsViewMode: String, CaseIterable, Codable, Sendable {
    case cards
    case list
}

/// First-class hierarchical host Group matching `tb_core::Group` 1:1.
public struct SavedGroup: Identifiable, Hashable, Codable, Sendable {
    public let id: String
    public var vaultId: String
    public var parentGroupId: String?
    public var name: String
    public var defaultUsername: String
    public var environment: EnvironmentTier?
    public var safeMode: SafeModeLevel?
    public var tags: [String]

    public init(
        id: String = UUID().uuidString.lowercased(),
        vaultId: String = "personal",
        parentGroupId: String? = nil,
        name: String,
        defaultUsername: String = "",
        environment: EnvironmentTier? = nil,
        safeMode: SafeModeLevel? = nil,
        tags: [String] = []
    ) {
        self.id = id
        self.vaultId = vaultId
        self.parentGroupId = parentGroupId
        self.name = name
        self.defaultUsername = defaultUsername
        self.environment = environment
        self.safeMode = safeMode
        self.tags = tags
    }

    public func toRustDict() -> [String: Any] {
        var d: [String: Any] = [
            "id": id,
            "vault_id": vaultId,
            "name": name,
            "jump_chain": [] as [[String: Any]],
            "tags": tags,
        ]
        if let parentGroupId, !parentGroupId.isEmpty { d["parent_group_id"] = parentGroupId }
        if !defaultUsername.isEmpty { d["default_username"] = defaultUsername }
        if let environment { d["environment"] = environment.rawValue }
        if let safeMode {
            d["safe_mode"] = switch safeMode {
            case .off: "off"
            case .alert: "alert"
            case .guarded: "guarded"
            }
        }
        return d
    }

    public static func fromRustDict(_ d: [String: Any]) -> SavedGroup? {
        guard let id = d["id"] as? String,
              let name = d["name"] as? String,
              !name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        else { return nil }
        let env = (d["environment"] as? String).flatMap(EnvironmentTier.init(rawValue:))
        let sm: SafeModeLevel? = switch d["safe_mode"] as? String {
        case "off": .off
        case "alert": .alert
        case "guarded": .guarded
        default: nil
        }
        return SavedGroup(
            id: id,
            vaultId: d["vault_id"] as? String ?? "personal",
            parentGroupId: d["parent_group_id"] as? String,
            name: name,
            defaultUsername: d["default_username"] as? String ?? "",
            environment: env,
            safeMode: sm,
            tags: (d["tags"] as? [String]) ?? []
        )
    }
}

public struct SavedHost: Identifiable, Hashable, Sendable {
    public let id: String
    public var vaultId: String
    public var groupId: String?
    public var label: String
    public var username: String
    public var address: String
    public var port: UInt16
    public var protocolKind: ConnectionProtocol
    public var environment: EnvironmentTier
    public var safeMode: SafeModeLevel
    public var groupName: String
    public var jumpSummary: String
    public var keychainItemId: String?
    public var tags: [String]
    public var favorite: Bool
    public var notes: String
    public var agentForwarding: Bool
    public var keepaliveSeconds: UInt16
    public var preConnectHook: String
    public var postDisconnectHook: String
    public var rdpConfig: RdpHostConfig?

    public init(
        id: String = UUID().uuidString.lowercased(),
        vaultId: String = "personal",
        groupId: String? = nil,
        label: String,
        username: String,
        address: String,
        port: UInt16 = 22,
        protocolKind: ConnectionProtocol = .ssh,
        environment: EnvironmentTier = .default,
        safeMode: SafeModeLevel = .guarded,
        groupName: String = "General",
        jumpSummary: String = "Direct",
        keychainItemId: String? = nil,
        tags: [String] = [],
        favorite: Bool = false,
        notes: String = "",
        agentForwarding: Bool = false,
        keepaliveSeconds: UInt16 = 30,
        preConnectHook: String = "",
        postDisconnectHook: String = "",
        rdpConfig: RdpHostConfig? = nil
    ) {
        self.id = id
        self.vaultId = vaultId
        self.groupId = groupId
        self.label = label
        self.username = username
        self.address = address
        self.port = port
        self.protocolKind = protocolKind
        self.environment = environment
        self.safeMode = safeMode
        self.groupName = groupName
        self.jumpSummary = jumpSummary
        self.keychainItemId = keychainItemId
        self.tags = tags
        self.favorite = favorite
        self.notes = notes
        self.agentForwarding = agentForwarding
        self.keepaliveSeconds = keepaliveSeconds
        self.preConnectHook = preConnectHook
        self.postDisconnectHook = postDisconnectHook
        self.rdpConfig = rdpConfig
    }

    public func toRustDict() -> [String: Any] {
        let sm: String = {
            switch safeMode {
            case .off: return "off"
            case .alert: return "alert"
            case .guarded: return "guarded"
            }
        }()
        var d: [String: Any] = [
            "id": id,
            "vault_id": vaultId,
            "label": label,
            "protocol": protocolKind.rustWire,
            "address": address,
            "environment": environment.rawValue,
            "safe_mode": sm,
            "jump_chain": [] as [[String: Any]],
            "agent_forwarding": agentForwarding,
            "keepalive_seconds": Int(keepaliveSeconds),
            "tags": tags,
            "favorite": favorite,
        ]
        if let groupId { d["group_id"] = groupId }
        if port > 0 { d["port"] = Int(port) }
        if !username.isEmpty { d["username"] = username }
        if let keychainItemId, !keychainItemId.isEmpty { d["keychain_item_id"] = keychainItemId }
        if !notes.isEmpty { d["notes"] = notes }
        if !preConnectHook.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            d["pre_connect_hook"] = ["command": preConnectHook, "timeout_seconds": 30]
        }
        if !postDisconnectHook.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            d["post_disconnect_hook"] = ["command": postDisconnectHook, "timeout_seconds": 30]
        }
        if let rdpConfig { d["rdp"] = rdpConfig.toRustDict() }
        return d
    }

    public static func fromRustDict(_ d: [String: Any]) -> SavedHost? {
        guard let id = d["id"] as? String,
              let label = d["label"] as? String,
              let address = d["address"] as? String
        else { return nil }
        let proto = ConnectionProtocol.fromRustWire(d["protocol"] as? String ?? "ssh")
        let envRaw = d["environment"] as? String ?? "default"
        let env = EnvironmentTier(rawValue: envRaw) ?? .default
        let sm: SafeModeLevel = {
            switch d["safe_mode"] as? String {
            case "off": return .off
            case "alert": return .alert
            case "guarded": return .guarded
            default:
                return env == .production ? .guarded : (env == .staging ? .alert : .off)
            }
        }()
        let port = UInt16(clamping: (d["port"] as? Int) ?? Int(proto.defaultPort))
        let jumps = (d["jump_chain"] as? [[String: Any]]) ?? []
        let jumpSummary = jumps.first.flatMap { $0["hostname"] as? String }.map { "via \($0)" }
            ?? (proto == .localPty ? "Unix openpty" : "Direct")
        let preHook = (d["pre_connect_hook"] as? [String: Any])?["command"] as? String
            ?? (d["pre_connect_hook"] as? String) ?? ""
        let postHook = (d["post_disconnect_hook"] as? [String: Any])?["command"] as? String
            ?? (d["post_disconnect_hook"] as? String) ?? ""
        return SavedHost(
            id: id,
            vaultId: d["vault_id"] as? String ?? "personal",
            groupId: d["group_id"] as? String,
            label: label,
            username: d["username"] as? String ?? "",
            address: address,
            port: port,
            protocolKind: proto,
            environment: env,
            safeMode: sm,
            groupName: (d["group_id"] as? String) ?? (proto == .localPty ? "Local" : "General"),
            jumpSummary: jumpSummary,
            keychainItemId: d["keychain_item_id"] as? String,
            tags: (d["tags"] as? [String]) ?? [],
            favorite: (d["favorite"] as? Bool) ?? false,
            notes: (d["notes"] as? String) ?? "",
            agentForwarding: (d["agent_forwarding"] as? Bool) ?? false,
            keepaliveSeconds: UInt16(clamping: (d["keepalive_seconds"] as? Int) ?? 30),
            preConnectHook: preHook,
            postDisconnectHook: postHook,
            rdpConfig: (d["rdp"] as? [String: Any]).map(RdpHostConfig.fromRustDict)
        )
    }
}

public enum TunnelDirectionKind: String, CaseIterable, Sendable {
    case local = "Local -L"
    case remote = "Remote -R"
    case dynamicSocks5 = "Dynamic -D"

    public var rustWire: String {
        switch self {
        case .local: return "local"
        case .remote: return "remote"
        case .dynamicSocks5: return "dynamic_socks5"
        }
    }

    public static func fromRustWire(_ raw: String) -> TunnelDirectionKind {
        switch raw {
        case "remote": return .remote
        case "dynamic_socks5": return .dynamicSocks5
        default: return .local
        }
    }
}

public struct PortForwardRule: Identifiable, Hashable, Sendable {
    public let id: String
    public var vaultId: String
    public var hostId: String
    public var label: String
    public var direction: TunnelDirectionKind
    public var bindAddress: String
    public var bindPort: UInt16
    public var targetHost: String
    public var targetPort: UInt16
    public var autoStart: Bool
    public var active: Bool
    public var environment: EnvironmentTier
    public var bytesRx: UInt64 = 0
    public var bytesTx: UInt64 = 0
    public var activeConnections: Int = 0
    public var lastError: String?

    public init(
        id: String = UUID().uuidString.lowercased(),
        vaultId: String = "personal",
        hostId: String,
        label: String,
        direction: TunnelDirectionKind = .local,
        bindAddress: String = "127.0.0.1",
        bindPort: UInt16,
        targetHost: String = "",
        targetPort: UInt16 = 0,
        autoStart: Bool = false,
        active: Bool = false,
        environment: EnvironmentTier = .default
    ) {
        self.id = id
        self.vaultId = vaultId
        self.hostId = hostId
        self.label = label
        self.direction = direction
        self.bindAddress = bindAddress
        self.bindPort = bindPort
        self.targetHost = targetHost
        self.targetPort = targetPort
        self.autoStart = autoStart
        self.active = active
        self.environment = environment
    }

    public var bindEndpoint: String { "\(bindAddress):\(bindPort)" }
    public var targetEndpoint: String {
        direction == .dynamicSocks5 ? "Dynamic SOCKS5" : "\(targetHost):\(targetPort)"
    }

    public func toRustDict() -> [String: Any] {
        var d: [String: Any] = [
            "id": id,
            "vault_id": vaultId,
            "host_id": hostId,
            "label": label,
            "direction": direction.rustWire,
            "bind_address": bindAddress,
            "bind_port": Int(bindPort),
            "auto_start": autoStart,
        ]
        if direction != .dynamicSocks5 {
            d["target_host"] = targetHost
            d["target_port"] = Int(targetPort)
        }
        return d
    }

    public static func fromRustDict(_ d: [String: Any], hosts: [SavedHost]) -> PortForwardRule? {
        guard let id = d["id"] as? String,
              let label = d["label"] as? String,
              let hostId = d["host_id"] as? String,
              let bindPort = d["bind_port"] as? Int
        else { return nil }
        let env = hosts.first(where: { $0.id == hostId })?.environment ?? .default
        return PortForwardRule(
            id: id,
            vaultId: d["vault_id"] as? String ?? "personal",
            hostId: hostId,
            label: label,
            direction: TunnelDirectionKind.fromRustWire(d["direction"] as? String ?? "local"),
            bindAddress: d["bind_address"] as? String ?? "127.0.0.1",
            bindPort: UInt16(clamping: bindPort),
            targetHost: d["target_host"] as? String ?? "",
            targetPort: UInt16(clamping: (d["target_port"] as? Int) ?? 0),
            autoStart: (d["auto_start"] as? Bool) ?? false,
            active: false,
            environment: env
        )
    }
}

public struct KeychainEntry: Identifiable, Hashable, Sendable {
    public let id: String
    public var vaultId: String
    public var label: String
    public var kind: String
    public var defaultUsername: String
    public var publicKeyFingerprint: String
    public var publicKeyOpenSSH: String
    public var hardwareBacked: Bool

    public init(
        id: String = UUID().uuidString.lowercased(),
        vaultId: String = "personal",
        label: String,
        kind: String = "ed25519",
        defaultUsername: String = "",
        publicKeyFingerprint: String = "",
        publicKeyOpenSSH: String = "",
        hardwareBacked: Bool = false
    ) {
        self.id = id
        self.vaultId = vaultId
        self.label = label
        self.kind = kind
        self.defaultUsername = defaultUsername
        self.publicKeyFingerprint = publicKeyFingerprint
        self.publicKeyOpenSSH = publicKeyOpenSSH
        self.hardwareBacked = hardwareBacked
    }

    public func toRustDict() -> [String: Any] {
        var d: [String: Any] = [
            "id": id,
            "vault_id": vaultId,
            "label": label,
            "kind": kind,
            "hardware_backed": hardwareBacked,
        ]
        if !defaultUsername.isEmpty { d["default_username"] = defaultUsername }
        if !publicKeyFingerprint.isEmpty { d["public_key_fingerprint"] = publicKeyFingerprint }
        if !publicKeyOpenSSH.isEmpty { d["public_key_openssh"] = publicKeyOpenSSH }
        return d
    }

    public static func fromRustDict(_ d: [String: Any]) -> KeychainEntry? {
        guard let id = d["id"] as? String, let label = d["label"] as? String else { return nil }
        return KeychainEntry(
            id: id,
            vaultId: d["vault_id"] as? String ?? "personal",
            label: label,
            kind: d["kind"] as? String ?? "ed25519",
            defaultUsername: d["default_username"] as? String ?? "",
            publicKeyFingerprint: d["public_key_fingerprint"] as? String ?? "",
            publicKeyOpenSSH: d["public_key_openssh"] as? String ?? "",
            hardwareBacked: (d["hardware_backed"] as? Bool) ?? false
        )
    }
}

public struct SnippetItem: Identifiable, Hashable, Sendable {
    public let id: String
    public var vaultId: String
    public var name: String
    public var folder: String
    public var body: String
    public var executeImmediately: Bool
    public var tags: [String]

    public init(
        id: String = UUID().uuidString.lowercased(),
        vaultId: String = "personal",
        name: String,
        folder: String = "Ops",
        body: String,
        executeImmediately: Bool = false,
        tags: [String] = []
    ) {
        self.id = id
        self.vaultId = vaultId
        self.name = name
        self.folder = folder
        self.body = body
        self.executeImmediately = executeImmediately
        self.tags = tags
    }

    public func toRustDict() -> [String: Any] {
        var d: [String: Any] = [
            "id": id,
            "vault_id": vaultId,
            "name": name,
            "body": body,
            "execute_immediately": executeImmediately,
            "tags": tags,
        ]
        if !folder.isEmpty { d["folder"] = folder }
        return d
    }

    public static func fromRustDict(_ d: [String: Any]) -> SnippetItem? {
        guard let id = d["id"] as? String,
              let name = d["name"] as? String,
              let body = d["body"] as? String
        else { return nil }
        return SnippetItem(
            id: id,
            vaultId: d["vault_id"] as? String ?? "personal",
            name: name,
            folder: d["folder"] as? String ?? "Ops",
            body: body,
            executeImmediately: (d["execute_immediately"] as? Bool) ?? false,
            tags: (d["tags"] as? [String]) ?? []
        )
    }
}

public struct SavedWorkspace: Identifiable, Hashable, Sendable {
    public let id: String
    public var vaultId: String
    public var name: String
    public var hostIds: [String]
    public var splitAxis: String

    public init(
        id: String = UUID().uuidString.lowercased(),
        vaultId: String = "personal",
        name: String,
        hostIds: [String],
        splitAxis: String = "vertical"
    ) {
        self.id = id
        self.vaultId = vaultId
        self.name = name
        self.hostIds = hostIds
        self.splitAxis = splitAxis
    }

    public func toRustDict() -> [String: Any] {
        let leafNodes: [[String: Any]] = hostIds.enumerated().map { idx, hid in
            ["node": "leaf", "pane_id": "p\(idx)", "host_id": hid]
        }
        let root: [String: Any]
        if leafNodes.count >= 2 {
            root = [
                "node": "split",
                "axis": splitAxis,
                "ratio_bps": 5000,
                "first": leafNodes[0],
                "second": leafNodes[1],
            ]
        } else if let first = leafNodes.first {
            root = first
        } else {
            root = ["node": "leaf", "pane_id": "p0"]
        }
        return [
            "id": id,
            "vault_id": vaultId,
            "name": name,
            "root": root,
            "auto_start_tunnel_ids": [] as [String],
        ]
    }

    public static func fromRustDict(_ d: [String: Any]) -> SavedWorkspace? {
        guard let id = d["id"] as? String, let name = d["name"] as? String else { return nil }
        var hostIds: [String] = []
        var axis = "vertical"
        func walk(_ node: [String: Any]) {
            if let a = node["axis"] as? String, !a.isEmpty { axis = a }
            if let hid = node["host_id"] as? String {
                hostIds.append(hid)
            }
            if let a = node["first"] as? [String: Any] { walk(a) }
            if let b = node["second"] as? [String: Any] { walk(b) }
        }
        if let root = d["root"] as? [String: Any] {
            walk(root)
        }
        return SavedWorkspace(
            id: id,
            vaultId: d["vault_id"] as? String ?? "personal",
            name: name,
            hostIds: hostIds,
            splitAxis: axis
        )
    }
}

public struct KnownHostItem: Identifiable, Hashable, Sendable {
    public var id: String { "\(protocolKind):\(host):\(port)" }
    public let host: String
    public let port: UInt16
    public let fingerprint: String
    public let protocolKind: String

    public init(host: String, port: UInt16, fingerprint: String, protocolKind: String = "SSH") {
        self.host = host
        self.port = port
        self.fingerprint = fingerprint
        self.protocolKind = protocolKind
    }
}

public struct SftpEntryItem: Identifiable, Hashable, Sendable {
    public var id: String { path }
    public let name: String
    public let path: String
    public let isDir: Bool
    public let size: UInt64
    public let mode: String

    public init(name: String, path: String, isDir: Bool, size: UInt64, mode: String) {
        self.name = name
        self.path = path
        self.isDir = isDir
        self.size = size
        self.mode = mode
    }
}

public struct SerialPortItem: Identifiable, Hashable, Sendable {
    public var id: String { portName }
    public let portName: String
    public let portType: String
    public let product: String?

    public init(portName: String, portType: String, product: String?) {
        self.portName = portName
        self.portType = portType
        self.product = product
    }
}

public struct CloudAccountInfo: Codable, Equatable, Sendable {
    public let id: String
    public let email: String
    public let displayName: String

    public init(id: String, email: String, displayName: String) {
        self.id = id
        self.email = email
        self.displayName = displayName
    }
}

public struct ServerReachabilityInfo: Codable, Equatable, Sendable {
    public let reachable: Bool
    public let origin: String
    public let profile: String?
    public let version: String?
    public let latencyMs: UInt64
    public let isPrivateOrUnreachable: Bool
    public let statusLabel: String
    public let detail: String?

    public init(
        reachable: Bool,
        origin: String,
        profile: String? = nil,
        version: String? = nil,
        latencyMs: UInt64 = 0,
        isPrivateOrUnreachable: Bool = false,
        statusLabel: String = "Checking…",
        detail: String? = nil
    ) {
        self.reachable = reachable
        self.origin = origin
        self.profile = profile
        self.version = version
        self.latencyMs = latencyMs
        self.isPrivateOrUnreachable = isPrivateOrUnreachable
        self.statusLabel = statusLabel
        self.detail = detail
    }
}

public struct LinkedServerInfo: Codable, Identifiable, Equatable, Sendable {
    public let id: String
    public let origin: String
    public var label: String
    public var includePersonalVault: Bool
    public var reachable: Bool
    public var isPrivateOrUnreachable: Bool
    public var reachabilityLabel: String
    public var reachabilityDetail: String?
    public var signedIn: Bool
    public var accountEmail: String?
    public var authExpired: Bool

    public init(
        id: String,
        origin: String,
        label: String,
        includePersonalVault: Bool = false,
        reachable: Bool = false,
        isPrivateOrUnreachable: Bool = false,
        reachabilityLabel: String = "Checking…",
        reachabilityDetail: String? = nil,
        signedIn: Bool = false,
        accountEmail: String? = nil,
        authExpired: Bool = false
    ) {
        self.id = id
        self.origin = origin
        self.label = label
        self.includePersonalVault = includePersonalVault
        self.reachable = reachable
        self.isPrivateOrUnreachable = isPrivateOrUnreachable
        self.reachabilityLabel = reachabilityLabel
        self.reachabilityDetail = reachabilityDetail
        self.signedIn = signedIn
        self.accountEmail = accountEmail
        self.authExpired = authExpired
    }

    public func scopedVaultId(_ wireScope: String) -> String {
        "server:\(id)::\(wireScope)"
    }
}

public struct CloudOrgSummary: Codable, Identifiable, Equatable, Sendable {
    public let id: String
    public let name: String
    public let slug: String
    public let role: String
    public let serverId: String?
    public let serverLabel: String?
    public let serverOrigin: String?

    public var vaultScope: String {
        if let sid = serverId, !sid.isEmpty {
            return "server:\(sid)::org:\(id)"
        }
        return "org:\(id)"
    }

    public var uniqueKey: String {
        if let sid = serverId, !sid.isEmpty { return "\(sid)::\(id)" }
        return id
    }

    public init(
        id: String,
        name: String,
        slug: String,
        role: String,
        serverId: String? = nil,
        serverLabel: String? = nil,
        serverOrigin: String? = nil
    ) {
        self.id = id
        self.name = name
        self.slug = slug
        self.role = role
        self.serverId = serverId
        self.serverLabel = serverLabel
        self.serverOrigin = serverOrigin
    }
}

public struct CloudTeamSummary: Codable, Identifiable, Equatable, Sendable {
    public let id: String
    public let name: String
    public let parentTeamId: String?
    public let organizationId: String
    public let role: String
    public let serverId: String?
    public let serverLabel: String?
    public let serverOrigin: String?

    public var vaultScope: String {
        if let sid = serverId, !sid.isEmpty {
            return "server:\(sid)::team:\(id)"
        }
        return "team:\(id)"
    }

    public init(
        id: String,
        name: String,
        parentTeamId: String?,
        organizationId: String = "",
        role: String = "member",
        serverId: String? = nil,
        serverLabel: String? = nil,
        serverOrigin: String? = nil
    ) {
        self.id = id
        self.name = name
        self.parentTeamId = parentTeamId
        self.organizationId = organizationId
        self.role = role
        self.serverId = serverId
        self.serverLabel = serverLabel
        self.serverOrigin = serverOrigin
    }
}

public struct CloudIncomingInvitation: Identifiable, Equatable, Sendable {
    public let id: String
    public let kind: String // "org" or "team"
    public let targetName: String
    public let role: String
    public let email: String
    public let serverId: String?
    public let serverLabel: String?
    public let serverOrigin: String?

    public init(
        id: String,
        kind: String,
        targetName: String,
        role: String,
        email: String,
        serverId: String? = nil,
        serverLabel: String? = nil,
        serverOrigin: String? = nil
    ) {
        self.id = id
        self.kind = kind
        self.targetName = targetName
        self.role = role
        self.email = email
        self.serverId = serverId
        self.serverLabel = serverLabel
        self.serverOrigin = serverOrigin
    }
}

public struct CloudSyncScopeInfo: Codable, Identifiable, Equatable, Sendable {
    public var id: String { scope }
    public let scope: String
    public let wireScope: String?
    public let name: String
    public let role: String
    public let epoch: Int64
    public let horizon: Int64
    public let stopped: Bool
    public let serverId: String?
    public let serverOrigin: String?

    public var effectiveWireScope: String {
        if let w = wireScope, !w.isEmpty { return w }
        if scope.hasPrefix("server:"), let range = scope.range(of: "::") {
            return String(scope[range.upperBound...])
        }
        return scope
    }

    public init(
        scope: String,
        name: String,
        role: String,
        epoch: Int64 = 1,
        horizon: Int64 = 0,
        stopped: Bool = false,
        wireScope: String? = nil,
        serverId: String? = nil,
        serverOrigin: String? = nil
    ) {
        self.scope = scope
        self.wireScope = wireScope
        self.name = name
        self.role = role
        self.epoch = epoch
        self.horizon = horizon
        self.stopped = stopped
        self.serverId = serverId
        self.serverOrigin = serverOrigin
    }
}

public struct AuthProvidersInfo: Codable, Equatable, Sendable {
    public let google: Bool
    public let password: Bool

    public init(google: Bool, password: Bool) {
        self.google = google
        self.password = password
    }
}

public enum WorkspaceTabKind: Hashable, Sendable {
    case vaults
    case terminal(hostID: String)
    case sftp(hostID: String?)
    case portForwarding
}

public struct OpenTab: Identifiable, Hashable, Sendable {
    public let id: String
    public var title: String
    public var kind: WorkspaceTabKind
    public var environment: EnvironmentTier
    public var splitHostID: String?

    public init(id: String, title: String, kind: WorkspaceTabKind, environment: EnvironmentTier, splitHostID: String? = nil) {
        self.id = id
        self.title = title
        self.kind = kind
        self.environment = environment
        self.splitHostID = splitHostID
    }
}

public enum OtaUpdateState: Equatable, Sendable {
    case idle
    case checking
    case upToDate(version: String)
    case available(version: String, notes: String, url: String?)
    case error(String)
}

public struct AiComposeResult: Equatable, Sendable {
    public let command: String
    public let explanation: String
    public let risk: String
    public let blockedBySafeMode: Bool

    public init(command: String, explanation: String, risk: String, blockedBySafeMode: Bool) {
        self.command = command
        self.explanation = explanation
        self.risk = risk
        self.blockedBySafeMode = blockedBySafeMode
    }
}

public struct ImportFormatOption: Identifiable, Hashable, Sendable {
    public let id: String
    public let name: String
    public let category: String
    public let extensions: [String]
    public let description: String
    public let exportHint: String

    public init(
        id: String,
        name: String,
        category: String,
        extensions: [String],
        description: String,
        exportHint: String
    ) {
        self.id = id
        self.name = name
        self.category = category
        self.extensions = extensions
        self.description = description
        self.exportHint = exportHint
    }
}

public struct LocalImportSource: Identifiable, Hashable, Sendable {
    public var id: String { path }
    public let formatId: String
    public let formatName: String
    public let path: String
    public let label: String

    public init(formatId: String, formatName: String, path: String, label: String) {
        self.formatId = formatId
        self.formatName = formatName
        self.path = path
        self.label = label
    }
}

public struct ImportPreviewResult: Equatable, Sendable {
    public let detectedFormatId: String
    public let detectedFormatName: String
    public let hosts: [SavedHost]
    public let tunnels: [PortForwardRule]
    public let warnings: [String]

    public init(
        detectedFormatId: String,
        detectedFormatName: String,
        hosts: [SavedHost],
        tunnels: [PortForwardRule],
        warnings: [String]
    ) {
        self.detectedFormatId = detectedFormatId
        self.detectedFormatName = detectedFormatName
        self.hosts = hosts
        self.tunnels = tunnels
        self.warnings = warnings
    }
}
