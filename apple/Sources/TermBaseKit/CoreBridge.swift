import CTermBaseFFI
import Foundation

/// Safe Swift 6 bridge over TermBase's compiled Rust Zero-Copy C Terminal Frame ABI v2 (`libtb_ffi.a`).
public enum CoreFFI {
    public static var abiVersion: UInt32 {
        tb_abi_version()
    }

    public static var cellByteSize: Int {
        MemoryLayout<TbTermCell>.size
    }
}

/// Helper converting an owned C string returned by Rust FFI and freeing it via `tb_string_free`.
private func consumeCString(_ ptr: UnsafeMutablePointer<CChar>?) -> String? {
    guard let ptr else { return nil }
    defer { tb_string_free(ptr) }
    return String(cString: ptr)
}

private func parseJSONDict(_ raw: String?) -> [String: Any]? {
    guard let raw, let data = raw.data(using: .utf8) else { return nil }
    return (try? JSONSerialization.jsonObject(with: data)) as? [String: Any]
}

/// Swift wrapper owning a Rust `TbTermHandle` (`tb-term` VT100/truecolor/DEC 2026 emulator).
public final class NativeTerminalBuffer: @unchecked Sendable {
    private let handle: OpaquePointer

    public init?(cols: UInt16 = 120, rows: UInt16 = 36) {
        guard let ptr = tb_term_new(cols, rows) else { return nil }
        self.handle = ptr
    }

    deinit {
        tb_term_free(handle)
    }

    public func feed(_ bytes: Data) {
        bytes.withUnsafeBytes { rawBuf in
            guard let base = rawBuf.bindMemory(to: UInt8.self).baseAddress else { return }
            tb_term_feed(handle, base, rawBuf.count)
        }
    }

    public func feed(_ utf8: String) {
        feed(Data(utf8.utf8))
    }

    public func resize(cols: UInt16, rows: UInt16) {
        tb_term_resize(handle, cols, rows)
    }

    /// Acquires Rust's lock-protected zero-copy frame lease and passes direct cell memory to `body`.
    public func withZeroCopyFrame<R>(_ body: (UnsafeBufferPointer<TbTermCell>, UInt16, UInt16, UInt16, UInt16, UInt64) -> R) -> R {
        let lease = tb_term_lock_frame(handle)
        defer { tb_term_unlock_frame(lease) }
        let count = Int(lease.cols) * Int(lease.rows)
        let buffer = UnsafeBufferPointer(start: lease.cells, count: count)
        return body(buffer, lease.cols, lease.rows, lease.cursor_col, lease.cursor_row, lease.dirty_gen)
    }

    /// Convenience visible text lines rendered directly from the zero-copy frame lease.
    public func visibleLines() -> [String] {
        withZeroCopyFrame { cells, cols, rows, _, _, _ in
            var lines: [String] = []
            lines.reserveCapacity(Int(rows))
            let c = Int(cols)
            for r in 0 ..< Int(rows) {
                var rowStr = ""
                rowStr.reserveCapacity(c)
                let start = r * c
                for x in 0 ..< c {
                    let cp = cells[start + x].codepoint
                    if let scalar = UnicodeScalar(cp) {
                        rowStr.append(Character(scalar))
                    } else {
                        rowStr.append(" ")
                    }
                }
                lines.append(rowStr.replacingOccurrences(of: "\\s+$", with: "", options: .regularExpression))
            }
            return lines
        }
    }
}

/// Swift wrapper owning a live Unix PTY spawned inside Rust `tb-pty`.
public final class NativeLocalPTY: @unchecked Sendable {
    private let handle: OpaquePointer

    public init?(shell: String? = nil, cols: UInt16 = 120, rows: UInt16 = 36) {
        let ptr: OpaquePointer?
        if let shell {
            ptr = shell.withCString { tb_pty_spawn($0, cols, rows) }
        } else {
            ptr = tb_pty_spawn(nil, cols, rows)
        }
        guard let ptr else { return nil }
        self.handle = ptr
    }

    deinit {
        tb_pty_free(handle)
    }

    public func readNonBlocking(maxBytes: Int = 8192) -> Data {
        var buf = [UInt8](repeating: 0, count: maxBytes)
        let n = buf.withUnsafeMutableBufferPointer { ptr -> Int in
            guard let base = ptr.baseAddress else { return -1 }
            return Int(tb_pty_read(handle, base, maxBytes))
        }
        if n <= 0 { return Data() }
        return Data(buf[..<n])
    }

    @discardableResult
    public func write(_ data: Data) -> Bool {
        data.withUnsafeBytes { rawBuf in
            guard let base = rawBuf.bindMemory(to: UInt8.self).baseAddress else { return false }
            return tb_pty_write(handle, base, rawBuf.count) == 0
        }
    }

    @discardableResult
    public func write(_ utf8: String) -> Bool {
        write(Data(utf8.utf8))
    }

    public func resize(cols: UInt16, rows: UInt16) {
        _ = tb_pty_resize(handle, cols, rows)
    }

    public var isClosed: Bool {
        tb_pty_is_closed(handle) != 0
    }
}

/// Live interactive SSHv2 PTY shell handle pumped asynchronously by Rust `tb-ssh`.
public final class NativeSSHSession: @unchecked Sendable {
    private let handle: OpaquePointer

    public init?(host: String, port: UInt16, username: String, password: String? = nil, keyPem: String? = nil, cols: UInt16 = 120, rows: UInt16 = 36) {
        let ptr: OpaquePointer? = host.withCString { cHost in
            username.withCString { cUser in
                withOptionalCString(password) { cPass in
                    withOptionalCString(keyPem) { cPem in
                        tb_ssh_session_open(cHost, port, cUser, cPass, cPem, cols, rows)
                    }
                }
            }
        }
        guard let ptr else { return nil }
        self.handle = ptr
    }

    deinit {
        tb_ssh_session_free(handle)
    }

    public func readNonBlocking(maxBytes: Int = 16_384) -> Data {
        var buf = [UInt8](repeating: 0, count: maxBytes)
        let n = buf.withUnsafeMutableBufferPointer { ptr -> Int in
            guard let base = ptr.baseAddress else { return -1 }
            return Int(tb_ssh_session_read(handle, base, maxBytes))
        }
        if n <= 0 { return Data() }
        return Data(buf[..<n])
    }

    @discardableResult
    public func write(_ data: Data) -> Bool {
        data.withUnsafeBytes { rawBuf in
            guard let base = rawBuf.bindMemory(to: UInt8.self).baseAddress else { return false }
            return tb_ssh_session_write(handle, base, rawBuf.count) == 0
        }
    }

    @discardableResult
    public func write(_ utf8: String) -> Bool {
        write(Data(utf8.utf8))
    }

    public func resize(cols: UInt16, rows: UInt16) {
        _ = tb_ssh_session_resize(handle, cols, rows)
    }

    public var isClosed: Bool {
        tb_ssh_session_is_closed(handle) != 0
    }

    public func status() -> (closed: Bool, fingerprint: String?, error: String?) {
        let dict = parseJSONDict(consumeCString(tb_ssh_session_status_json(handle)))
        return (
            closed: (dict?["closed"] as? Bool) ?? isClosed,
            fingerprint: dict?["fingerprint"] as? String,
            error: dict?["error"] as? String
        )
    }
}

/// Live background SSH port-forwarding tunnel (`-L` or `-D` SOCKS5) managed by Rust `tb-tunnel`.
public final class NativeTunnelHandle: @unchecked Sendable {
    private let handle: OpaquePointer

    public init?(host: String, port: UInt16, username: String, password: String? = nil, keyPem: String? = nil, bindAddr: String, targetHost: String? = nil, targetPort: UInt16 = 0) {
        let ptr: OpaquePointer? = host.withCString { cHost in
            username.withCString { cUser in
                bindAddr.withCString { cBind in
                    withOptionalCString(password) { cPass in
                        withOptionalCString(keyPem) { cPem in
                            withOptionalCString(targetHost) { cTarget in
                                tb_tunnel_start(cHost, port, cUser, cPass, cPem, cBind, cTarget, targetPort)
                            }
                        }
                    }
                }
            }
        }
        guard let ptr else { return nil }
        self.handle = ptr
    }

    deinit {
        tb_tunnel_free(handle)
    }

    public func stats() -> (bytesRx: UInt64, bytesTx: UInt64, activeConnections: Int, error: String?) {
        let dict = parseJSONDict(consumeCString(tb_tunnel_stats_json(handle)))
        return (
            bytesRx: (dict?["bytes_rx"] as? NSNumber)?.uint64Value ?? 0,
            bytesTx: (dict?["bytes_tx"] as? NSNumber)?.uint64Value ?? 0,
            activeConnections: (dict?["active_connections"] as? Int) ?? 0,
            error: dict?["error"] as? String
        )
    }
}

/// Live interactive pure-Rust RDP session handle pumped asynchronously by Rust `tb-rdp`.
public final class NativeRDPSession: @unchecked Sendable {
    private let handle: OpaquePointer

    public init?(
        host: String,
        port: UInt16 = 3389,
        domain: String? = nil,
        username: String,
        password: String? = nil,
        width: UInt16 = 1280,
        height: UInt16 = 800,
        enableTls: Bool = true,
        enableNla: Bool = true
    ) {
        let ptr: OpaquePointer? = host.withCString { cHost in
            withOptionalCString(domain) { cDomain in
                username.withCString { cUser in
                    withOptionalCString(password) { cPass in
                        tb_rdp_session_open(
                            cHost,
                            port,
                            cDomain,
                            cUser,
                            cPass,
                            width,
                            height,
                            enableTls ? 1 : 0,
                            enableNla ? 1 : 0
                        )
                    }
                }
            }
        }
        guard let ptr else { return nil }
        self.handle = ptr
    }

    deinit {
        tb_rdp_session_free(handle)
    }

    public func withZeroCopyFrame<R>(_ body: (UnsafeBufferPointer<UInt8>, UInt32, UInt32, UInt32, UInt64) -> R) -> R {
        let lease = tb_rdp_session_lock_frame(handle)
        defer { tb_rdp_session_unlock_frame(lease) }
        let byteCount = Int(lease.height) * Int(lease.stride)
        let buffer = UnsafeBufferPointer(start: lease.pixels, count: max(0, byteCount))
        return body(buffer, lease.width, lease.height, lease.stride, lease.dirty_gen)
    }

    public func sendMouse(kind: UInt8, x: UInt16, y: UInt16, button: UInt8 = 0, wheelDelta: Int16 = 0) {
        _ = tb_rdp_session_send_mouse(handle, kind, x, y, button, wheelDelta)
    }

    public func sendKey(scancode: UInt8, extended: Bool, pressed: Bool) {
        _ = tb_rdp_session_send_key(handle, scancode, extended ? 1 : 0, pressed ? 1 : 0)
    }

    public func sendUnicode(codeUnit: UInt16, pressed: Bool) {
        _ = tb_rdp_session_send_unicode(handle, codeUnit, pressed ? 1 : 0)
    }

    public func resize(width: UInt16, height: UInt16) {
        _ = tb_rdp_session_resize(handle, width, height)
    }

    public func setClipboard(text: String) {
        _ = text.withCString { tb_rdp_session_set_clipboard(handle, $0) }
    }

    public func takeRemoteClipboard() -> String? {
        consumeCString(tb_rdp_session_take_clipboard(handle))
    }

    public var isClosed: Bool {
        tb_rdp_session_is_closed(handle) != 0
    }

    public func status() -> (connected: Bool, closed: Bool, width: UInt32, height: UInt32, fingerprint: String?, error: String?) {
        let dict = parseJSONDict(consumeCString(tb_rdp_session_status_json(handle)))
        return (
            connected: (dict?["connected"] as? Bool) ?? false,
            closed: (dict?["closed"] as? Bool) ?? isClosed,
            width: (dict?["width"] as? NSNumber)?.uint32Value ?? 0,
            height: (dict?["height"] as? NSNumber)?.uint32Value ?? 0,
            fingerprint: dict?["cert_fingerprint"] as? String,
            error: dict?["error"] as? String
        )
    }
}

private func withOptionalCString<R>(_ value: String?, _ body: (UnsafePointer<CChar>?) -> R) -> R {
    if let value, !value.isEmpty {
        return value.withCString { body($0) }
    }
    return body(nil)
}

public enum SafeModeLevel: UInt8, CaseIterable, Codable, Sendable {
    case off = 0
    case alert = 1
    case guarded = 2

    public var label: String {
        switch self {
        case .off: return "Off"
        case .alert: return "Alert"
        case .guarded: return "Guarded"
        }
    }
}

public struct SafeModeChallengeInfo: Equatable, Sendable {
    public let ruleName: String
    public let command: String
    public let requiresBiometric: Bool
}

/// Evaluates a candidate command directly through compiled Rust `tb-safemode`.
public enum NativeSafeMode {
    public static func evaluate(
        command: String,
        environment: EnvironmentTier,
        level: SafeModeLevel,
        biometricPolicy: Bool = true
    ) -> SafeModeChallengeInfo? {
        let raw = command.withCString { cstr in
            consumeCString(tb_safemode_evaluate_json(cstr, environment.ffiCode, level.rawValue, biometricPolicy ? 1 : 0))
        }
        guard
            let obj = parseJSONDict(raw),
            let challenge = obj["Challenge"] as? [String: Any],
            let ruleName = challenge["rule_name"] as? String,
            let cmd = challenge["command"] as? String
        else {
            return nil
        }
        let bio = challenge["requires_biometric"] as? Bool ?? false
        return SafeModeChallengeInfo(ruleName: ruleName, command: cmd, requiresBiometric: bio)
    }
}

/// Atomic `0600` local vault persistence backed by Rust `tb-storage`.
public enum NativeStorage {
    public static func defaultPath() -> String {
        consumeCString(tb_storage_default_path()) ?? ""
    }

    public static func loadJSON(path: String? = nil) -> [String: Any]? {
        let raw = withOptionalCString(path) { consumeCString(tb_storage_load_json($0)) }
        return parseJSONDict(raw)
    }

    @discardableResult
    public static func saveJSON(_ dict: [String: Any], path: String? = nil) -> Bool {
        guard let data = try? JSONSerialization.data(withJSONObject: dict, options: [.prettyPrinted]),
              let jsonStr = String(data: data, encoding: .utf8)
        else { return false }
        let raw = withOptionalCString(path) { cPath in
            jsonStr.withCString { cJSON in
                consumeCString(tb_storage_save_json(cPath, cJSON))
            }
        }
        return (parseJSONDict(raw)?["ok"] as? Bool) == true
    }
}

/// Self-contained Rust AES-256-GCM encrypted local secret vault (`secrets.tbvault`).
/// Eliminates third-party OS keychain dependencies across macOS, Linux, and Windows.
public enum NativeSecretVault {
    @discardableResult
    public static func set(
        _ value: String,
        account: String,
        namespace: String = "host-secrets",
        vaultPath: String? = nil
    ) -> Bool {
        let raw = withOptionalCString(vaultPath) { cPath in
            namespace.withCString { cNs in
                account.withCString { cAcct in
                    value.withCString { cVal in
                        consumeCString(tb_secret_set_json(cPath, cNs, cAcct, cVal))
                    }
                }
            }
        }
        return (parseJSONDict(raw)?["ok"] as? Bool) == true
    }

    public static func get(
        account: String,
        namespace: String = "host-secrets",
        vaultPath: String? = nil
    ) -> String? {
        let raw = withOptionalCString(vaultPath) { cPath in
            namespace.withCString { cNs in
                account.withCString { cAcct in
                    consumeCString(tb_secret_get_json(cPath, cNs, cAcct))
                }
            }
        }
        guard let dict = parseJSONDict(raw), (dict["ok"] as? Bool) == true else { return nil }
        return dict["value"] as? String
    }

    public static func delete(
        account: String,
        namespace: String = "host-secrets",
        vaultPath: String? = nil
    ) {
        _ = withOptionalCString(vaultPath) { cPath in
            namespace.withCString { cNs in
                account.withCString { cAcct in
                    consumeCString(tb_secret_delete_json(cPath, cNs, cAcct))
                }
            }
        }
    }
}

/// Clean-room multi-competitor connection importer backed by Rust `tb-import`.
public enum NativeImport {
    public static func supportedFormats() -> [ImportFormatOption] {
        guard let dict = parseJSONDict(consumeCString(tb_import_formats_json())),
              let arr = dict["formats"] as? [[String: Any]]
        else { return [] }
        return arr.compactMap { row in
            guard let id = row["id"] as? String,
                  let name = row["name"] as? String
            else { return nil }
            return ImportFormatOption(
                id: id,
                name: name,
                category: (row["category"] as? String) ?? "Other",
                extensions: (row["extensions"] as? [String]) ?? [],
                description: (row["description"] as? String) ?? "",
                exportHint: (row["export_hint"] as? String) ?? ""
            )
        }
    }

    public static func discoverLocalSources() -> [LocalImportSource] {
        guard let dict = parseJSONDict(consumeCString(tb_import_discover_local_json())),
              let arr = dict["sources"] as? [[String: Any]]
        else { return [] }
        return arr.compactMap { row in
            guard let formatId = row["format_id"] as? String,
                  let path = row["path"] as? String
            else { return nil }
            return LocalImportSource(
                formatId: formatId,
                formatName: (row["format_name"] as? String) ?? formatId,
                path: path,
                label: (row["label"] as? String) ?? path
            )
        }
    }

    public static func parse(
        format: String = "auto",
        content: String,
        filename: String? = nil,
        vaultId: String = "personal"
    ) -> Result<ImportPreviewResult, Error> {
        let raw = format.withCString { cFmt in
            content.withCString { cBody in
                withOptionalCString(filename) { cFile in
                    vaultId.withCString { cVault in
                        consumeCString(tb_import_parse_json(cFmt, cBody, cFile, cVault))
                    }
                }
            }
        }
        guard let dict = parseJSONDict(raw) else {
            return .failure(NSError(domain: "TermBase.Import", code: 1, userInfo: [NSLocalizedDescriptionKey: "Invalid import parser response"]))
        }
        if (dict["ok"] as? Bool) != true {
            let err = (dict["error"] as? String) ?? "Import failed"
            return .failure(NSError(domain: "TermBase.Import", code: 2, userInfo: [NSLocalizedDescriptionKey: err]))
        }
        let hosts = ((dict["hosts"] as? [[String: Any]]) ?? []).compactMap(SavedHost.fromRustDict)
        let tunnels = ((dict["tunnels"] as? [[String: Any]]) ?? []).compactMap { PortForwardRule.fromRustDict($0, hosts: hosts) }
        let warnings = (dict["warnings"] as? [String]) ?? []
        let detectedId = (dict["detected_format"] as? String) ?? format
        let detectedName = (dict["detected_format_name"] as? String) ?? detectedId
        return .success(
            ImportPreviewResult(
                detectedFormatId: detectedId,
                detectedFormatName: detectedName,
                hosts: hosts,
                tunnels: tunnels,
                warnings: warnings
            )
        )
    }
}

/// Cross-platform OS serial port enumeration via Rust `tb-serial`.
public enum NativeSerial {
    public static func listPorts() -> [SerialPortItem] {
        guard let dict = parseJSONDict(consumeCString(tb_serial_list_ports_json())),
              let arr = dict["ports"] as? [[String: Any]]
        else { return [] }
        return arr.compactMap { row in
            guard let name = row["port_name"] as? String else { return nil }
            return SerialPortItem(
                portName: name,
                portType: (row["port_type"] as? String) ?? "unknown",
                product: row["product"] as? String
            )
        }
    }
}

/// Real SFTP operations via Rust `tb-sftp`.
public enum NativeSFTP {
    public static func listDir(
        host: String,
        port: UInt16,
        username: String,
        password: String?,
        keyPem: String? = nil,
        remotePath: String
    ) -> Result<[SftpEntryItem], Error> {
        let raw = host.withCString { cHost in
            username.withCString { cUser in
                withOptionalCString(password) { cPass in
                    withOptionalCString(keyPem) { cPem in
                        remotePath.withCString { cPath in
                            consumeCString(tb_sftp_list_auth_json(cHost, port, cUser, cPass, cPem, cPath))
                        }
                    }
                }
            }
        }
        guard let dict = parseJSONDict(raw) else {
            return .failure(NSError(domain: "TermBase.SFTP", code: 1, userInfo: [NSLocalizedDescriptionKey: "Invalid SFTP response"]))
        }
        if (dict["ok"] as? Bool) != true {
            return .failure(NSError(domain: "TermBase.SFTP", code: 2, userInfo: [NSLocalizedDescriptionKey: (dict["error"] as? String) ?? "SFTP list failed"]))
        }
        let arr = (dict["entries"] as? [[String: Any]]) ?? []
        let items = arr.map { row in
            SftpEntryItem(
                name: (row["name"] as? String) ?? "",
                path: (row["path"] as? String) ?? remotePath,
                isDir: (row["is_dir"] as? Bool) ?? false,
                size: (row["size_bytes"] as? NSNumber)?.uint64Value ?? 0,
                mode: (row["mode_symbolic"] as? String) ?? (row["mode_octal"] as? String) ?? ""
            )
        }
        return .success(items)
    }

    public static func mkdir(host: String, port: UInt16, username: String, password: String?, keyPem: String?, remotePath: String) -> Result<Void, Error> {
        let raw = host.withCString { cHost in
            username.withCString { cUser in
                withOptionalCString(password) { cPass in
                    withOptionalCString(keyPem) { cPem in
                        remotePath.withCString { cPath in
                            consumeCString(tb_sftp_mkdir_json(cHost, port, cUser, cPass, cPem, cPath))
                        }
                    }
                }
            }
        }
        guard let dict = parseJSONDict(raw), (dict["ok"] as? Bool) == true else {
            let msg = (parseJSONDict(raw)?["error"] as? String) ?? "SFTP mkdir failed"
            return .failure(NSError(domain: "TermBase.SFTP", code: 3, userInfo: [NSLocalizedDescriptionKey: msg]))
        }
        return .success(())
    }

    public static func remove(host: String, port: UInt16, username: String, password: String?, keyPem: String?, remotePath: String) -> Result<Void, Error> {
        let raw = host.withCString { cHost in
            username.withCString { cUser in
                withOptionalCString(password) { cPass in
                    withOptionalCString(keyPem) { cPem in
                        remotePath.withCString { cPath in
                            consumeCString(tb_sftp_remove_json(cHost, port, cUser, cPass, cPem, cPath))
                        }
                    }
                }
            }
        }
        guard let dict = parseJSONDict(raw), (dict["ok"] as? Bool) == true else {
            let msg = (parseJSONDict(raw)?["error"] as? String) ?? "SFTP remove failed"
            return .failure(NSError(domain: "TermBase.SFTP", code: 4, userInfo: [NSLocalizedDescriptionKey: msg]))
        }
        return .success(())
    }

    public static func uploadFile(host: String, port: UInt16, username: String, password: String?, keyPem: String?, localPath: String, remotePath: String) -> Result<Int, Error> {
        let raw = host.withCString { cHost in
            username.withCString { cUser in
                withOptionalCString(password) { cPass in
                    withOptionalCString(keyPem) { cPem in
                        localPath.withCString { cLocal in
                            remotePath.withCString { cRemote in
                                consumeCString(tb_sftp_upload_file_json(cHost, port, cUser, cPass, cPem, cLocal, cRemote))
                            }
                        }
                    }
                }
            }
        }
        guard let dict = parseJSONDict(raw), (dict["ok"] as? Bool) == true else {
            let msg = (parseJSONDict(raw)?["error"] as? String) ?? "SFTP upload failed"
            return .failure(NSError(domain: "TermBase.SFTP", code: 5, userInfo: [NSLocalizedDescriptionKey: msg]))
        }
        return .success((dict["bytes"] as? Int) ?? 0)
    }

    public static func downloadFile(host: String, port: UInt16, username: String, password: String?, keyPem: String?, remotePath: String, localPath: String) -> Result<Int, Error> {
        let raw = host.withCString { cHost in
            username.withCString { cUser in
                withOptionalCString(password) { cPass in
                    withOptionalCString(keyPem) { cPem in
                        remotePath.withCString { cRemote in
                            localPath.withCString { cLocal in
                                consumeCString(tb_sftp_download_file_json(cHost, port, cUser, cPass, cPem, cRemote, cLocal))
                            }
                        }
                    }
                }
            }
        }
        guard let dict = parseJSONDict(raw), (dict["ok"] as? Bool) == true else {
            let msg = (parseJSONDict(raw)?["error"] as? String) ?? "SFTP download failed"
            return .failure(NSError(domain: "TermBase.SFTP", code: 6, userInfo: [NSLocalizedDescriptionKey: msg]))
        }
        return .success((dict["bytes"] as? Int) ?? 0)
    }
}

/// Pure-Rust OpenSSH Ed25519 keypair generator (`tb-ssh`) for TermBase's Keychain vault.
public enum NativeSSHKeygen {
    public static func generateEd25519(comment: String = "termbase") -> (privateKeyPem: String, publicKeyOpenSSH: String, fingerprint: String)? {
        let raw = withOptionalCString(comment) { consumeCString(tb_ssh_keygen_ed25519_json($0)) }
        guard let dict = parseJSONDict(raw),
              (dict["ok"] as? Bool) == true,
              let pem = dict["private_key_pem"] as? String,
              let pub = dict["public_key_openssh"] as? String,
              let fp = dict["fingerprint"] as? String
        else { return nil }
        return (pem, pub, fp)
    }
}

/// Real AI Shell Composer via Rust `tb-ai` (supports OpenAI, Gemini, Claude, Ollama, Cloudflare Free Relay).
public enum NativeAI {
    public static func compose(provider: String, apiKey: String?, baseUrl: String?, prompt: String, environment: EnvironmentTier) -> Result<AiComposeResult, Error> {
        let raw = provider.withCString { cProv in
            withOptionalCString(apiKey) { cKey in
                withOptionalCString(baseUrl) { cBase in
                    prompt.withCString { cPrompt in
                        consumeCString(tb_ai_complete_json(cProv, cKey, cBase, cPrompt, environment.ffiCode))
                    }
                }
            }
        }
        guard let dict = parseJSONDict(raw) else {
            return .failure(NSError(domain: "TermBase.AI", code: 1, userInfo: [NSLocalizedDescriptionKey: "Invalid AI response"]))
        }
        if let err = dict["error"] as? String, (dict["ok"] as? Bool) == false {
            return .failure(NSError(domain: "TermBase.AI", code: 2, userInfo: [NSLocalizedDescriptionKey: err]))
        }
        return .success(
            AiComposeResult(
                command: (dict["command"] as? String) ?? "",
                explanation: (dict["explanation"] as? String) ?? "",
                risk: (dict["risk"] as? String) ?? "low",
                blockedBySafeMode: (dict["blocked_by_safemode"] as? Bool) ?? false
            )
        )
    }
}

/// Real OAuth2 PKCE, Auth Providers, Orgs/Nested Teams, Invitations, Sync Scopes, and Ed25519 OTA via Rust `tb-cloud-api`.
public enum NativeCloud {
    public static func authProviders(origin: String) -> AuthProvidersInfo? {
        let raw = origin.withCString { consumeCString(tb_cloud_auth_providers_json($0)) }
        guard let dict = parseJSONDict(raw), (dict["ok"] as? Bool) != false else { return nil }
        return AuthProvidersInfo(
            google: (dict["google"] as? Bool) ?? false,
            password: (dict["password"] as? Bool) ?? true
        )
    }

    public static func generatePKCE(origin: String, clientId: String, redirectUri: String, provider: String?) -> (authorizeURL: String, state: String, verifier: String)? {
        let raw = origin.withCString { cOrigin in
            clientId.withCString { cCid in
                redirectUri.withCString { cRedir in
                    withOptionalCString(provider) { cProv in
                        consumeCString(tb_pkce_generate_json(cOrigin, cCid, cRedir, cProv))
                    }
                }
            }
        }
        guard let dict = parseJSONDict(raw),
              let url = dict["authorize_url"] as? String,
              let state = dict["state"] as? String,
              let verifier = dict["code_verifier"] as? String
        else { return nil }
        return (url, state, verifier)
    }

    public struct OAuthTokenBundle: Sendable {
        public let accessToken: String
        public let refreshToken: String?

        public init(accessToken: String, refreshToken: String?) {
            self.accessToken = accessToken
            self.refreshToken = refreshToken
        }
    }

    public static func exchangePKCE(origin: String, clientId: String, code: String, redirectUri: String, verifier: String) -> Result<OAuthTokenBundle, Error> {
        let raw = origin.withCString { cOrigin in
            clientId.withCString { cCid in
                code.withCString { cCode in
                    redirectUri.withCString { cRedir in
                        verifier.withCString { cVer in
                            consumeCString(tb_pkce_exchange_json(cOrigin, cCid, cCode, cRedir, cVer))
                        }
                    }
                }
            }
        }
        guard let dict = parseJSONDict(raw), let accessToken = dict["access_token"] as? String else {
            let err = (parseJSONDict(raw)?["error"] as? String) ?? "OAuth code exchange failed"
            return .failure(NSError(domain: "TermBase.Cloud", code: 1, userInfo: [NSLocalizedDescriptionKey: err]))
        }
        let refreshToken = dict["refresh_token"] as? String
        return .success(OAuthTokenBundle(accessToken: accessToken, refreshToken: refreshToken))
    }

    public static func refreshOAuthToken(origin: String, clientId: String, refreshToken: String) -> Result<OAuthTokenBundle, Error> {
        let raw = origin.withCString { cOrigin in
            clientId.withCString { cCid in
                refreshToken.withCString { cRef in
                    consumeCString(tb_oauth_refresh_json(cOrigin, cCid, cRef))
                }
            }
        }
        guard let dict = parseJSONDict(raw), let accessToken = dict["access_token"] as? String else {
            let err = (parseJSONDict(raw)?["error"] as? String) ?? "OAuth token refresh failed"
            return .failure(NSError(domain: "TermBase.Cloud", code: 1, userInfo: [NSLocalizedDescriptionKey: err]))
        }
        let nextRefresh = dict["refresh_token"] as? String
        return .success(OAuthTokenBundle(accessToken: accessToken, refreshToken: nextRefresh))
    }

    public static func checkUpdates(origin: String, platform: String = "macos", arch: String = "arm64", currentVersion: String) -> OtaUpdateState {
        let raw = origin.withCString { cOrigin in
            platform.withCString { cPlat in
                arch.withCString { cArch in
                    currentVersion.withCString { cVer in
                        consumeCString(tb_updates_check_json(cOrigin, cPlat, cArch, cVer))
                    }
                }
            }
        }
        guard let dict = parseJSONDict(raw) else {
            return .error("Could not decode update manifest response")
        }
        if (dict["ok"] as? Bool) == false, let err = dict["error"] as? String {
            return .error(err)
        }
        let available = (dict["update_available"] as? Bool) ?? false
        if available {
            let artifact = dict["artifact"] as? [String: Any]
            let ver = (dict["latest_version"] as? String) ?? (artifact?["version"] as? String) ?? currentVersion
            let notes = (dict["release_notes"] as? String) ?? (artifact?["release_notes"] as? String) ?? "Signed Ed25519 release available."
            let url = (artifact?["download_url"] as? String) ?? (dict["download_url"] as? String)
            return .available(version: ver, notes: notes, url: url)
        }
        return .upToDate(version: (dict["latest_version"] as? String) ?? currentVersion)
    }

    public static func getMe(origin: String, token: String) -> CloudAccountInfo? {
        getMeDetailed(origin: origin, token: token).account
    }

    public static func getMeDetailed(origin: String, token: String) -> (account: CloudAccountInfo?, authExpired: Bool, error: String?) {
        let raw = origin.withCString { cO in token.withCString { cT in consumeCString(tb_cloud_get_me_json(cO, cT)) } }
        guard let dict = parseJSONDict(raw) else {
            return (nil, false, "Unable to reach \(origin)")
        }
        if (dict["ok"] as? Bool) == false {
            let err = (dict["error"] as? String) ?? "Request failed"
            let lower = err.lowercased()
            let expired = lower.contains("401") || lower.contains("unauthorized") || lower.contains("expired") || lower.contains("invalid token")
            return (nil, expired, err)
        }
        guard let email = dict["email"] as? String else {
            return (nil, false, "Missing account email")
        }
        let acct = CloudAccountInfo(
            id: (dict["account_id"] as? String) ?? (dict["id"] as? String) ?? "",
            email: email,
            displayName: (dict["display_name"] as? String) ?? email
        )
        return (acct, false, nil)
    }

    public static func probeServer(origin: String) -> ServerReachabilityInfo {
        let raw = origin.withCString { cO in consumeCString(tb_cloud_probe_server_json(cO)) }
        guard let dict = parseJSONDict(raw) else {
            return ServerReachabilityInfo(
                reachable: false,
                origin: origin,
                isPrivateOrUnreachable: true,
                statusLabel: "Private / Unreachable",
                detail: "Empty response from reachability probe"
            )
        }
        return ServerReachabilityInfo(
            reachable: (dict["reachable"] as? Bool) ?? false,
            origin: (dict["origin"] as? String) ?? origin,
            profile: dict["profile"] as? String,
            version: dict["version"] as? String,
            latencyMs: (dict["latency_ms"] as? NSNumber)?.uint64Value ?? 0,
            isPrivateOrUnreachable: (dict["is_private_or_unreachable"] as? Bool) ?? !((dict["reachable"] as? Bool) ?? false),
            statusLabel: (dict["status_label"] as? String) ?? "Unreachable",
            detail: dict["detail"] as? String
        )
    }

    public static func listLinkedServers(origin: String, token: String) -> [LinkedServerInfo] {
        let raw = origin.withCString { cO in token.withCString { cT in consumeCString(tb_cloud_list_linked_servers_json(cO, cT)) } }
        guard let dict = parseJSONDict(raw), let arr = dict["linked_servers"] as? [[String: Any]] else { return [] }
        return arr.compactMap { row in
            guard let id = row["id"] as? String, let srvOrigin = row["origin"] as? String else { return nil }
            let label = (row["label"] as? String).flatMap { $0.isEmpty ? nil : $0 } ?? (URL(string: srvOrigin)?.host ?? srvOrigin)
            let incPv = (row["include_personal_vault"] as? Bool) ?? false
            return LinkedServerInfo(id: id, origin: srvOrigin, label: label, includePersonalVault: incPv)
        }
    }

    public static func addLinkedServer(
        origin: String,
        token: String,
        serverOrigin: String,
        label: String,
        includePersonalVault: Bool
    ) -> Result<LinkedServerInfo, Error> {
        let raw = origin.withCString { cO in
            token.withCString { cT in
                serverOrigin.withCString { cS in
                    label.withCString { cL in
                        consumeCString(tb_cloud_add_linked_server_json(cO, cT, cS, cL, includePersonalVault ? 1 : 0))
                    }
                }
            }
        }
        guard let dict = parseJSONDict(raw),
              (dict["ok"] as? Bool) != false,
              let id = dict["id"] as? String,
              let savedOrigin = dict["origin"] as? String
        else {
            let msg = (parseJSONDict(raw)?["error"] as? String) ?? "Failed to save linked server"
            return .failure(NSError(domain: "TermBase.Cloud", code: 4, userInfo: [NSLocalizedDescriptionKey: msg]))
        }
        let savedLabel = (dict["label"] as? String) ?? label
        let incPv = (dict["include_personal_vault"] as? Bool) ?? includePersonalVault
        return .success(LinkedServerInfo(id: id, origin: savedOrigin, label: savedLabel, includePersonalVault: incPv))
    }

    public static func updateLinkedServer(
        origin: String,
        token: String,
        serverId: String,
        label: String? = nil,
        includePersonalVault: Bool? = nil
    ) -> Result<LinkedServerInfo, Error> {
        let incFlag: Int8 = includePersonalVault == nil ? -1 : (includePersonalVault! ? 1 : 0)
        let raw: String? = origin.withCString { cO in
            token.withCString { cT in
                serverId.withCString { cId in
                    if let lbl = label, !lbl.isEmpty {
                        return lbl.withCString { cL in
                            consumeCString(tb_cloud_update_linked_server_json(cO, cT, cId, cL, incFlag))
                        }
                    }
                    return consumeCString(tb_cloud_update_linked_server_json(cO, cT, cId, nil, incFlag))
                }
            }
        }
        guard let dict = parseJSONDict(raw),
              (dict["ok"] as? Bool) != false,
              let id = dict["id"] as? String,
              let savedOrigin = dict["origin"] as? String
        else {
            let msg = (parseJSONDict(raw)?["error"] as? String) ?? "Failed to update linked server"
            return .failure(NSError(domain: "TermBase.Cloud", code: 5, userInfo: [NSLocalizedDescriptionKey: msg]))
        }
        return .success(LinkedServerInfo(
            id: id,
            origin: savedOrigin,
            label: (dict["label"] as? String) ?? savedOrigin,
            includePersonalVault: (dict["include_personal_vault"] as? Bool) ?? false
        ))
    }

    public static func deleteLinkedServer(origin: String, token: String, serverId: String) -> Bool {
        let raw = origin.withCString { cO in
            token.withCString { cT in
                serverId.withCString { cId in
                    consumeCString(tb_cloud_delete_linked_server_json(cO, cT, cId))
                }
            }
        }
        return (parseJSONDict(raw)?["ok"] as? Bool) == true
    }

    public static func listOrgs(
        origin: String,
        token: String,
        serverId: String? = nil,
        serverLabel: String? = nil
    ) -> [CloudOrgSummary] {
        let raw = origin.withCString { cO in token.withCString { cT in consumeCString(tb_cloud_list_orgs_json(cO, cT)) } }
        guard let dict = parseJSONDict(raw),
              let arr = (dict["organizations"] as? [[String: Any]]) ?? (dict["orgs"] as? [[String: Any]])
        else { return [] }
        return arr.compactMap { row in
            guard let id = row["id"] as? String, let name = row["name"] as? String else { return nil }
            let role = (row["caller_role"] as? String) ?? (row["role"] as? String) ?? "member"
            return CloudOrgSummary(
                id: id,
                name: name,
                slug: (row["slug"] as? String) ?? "",
                role: role,
                serverId: serverId,
                serverLabel: serverLabel,
                serverOrigin: serverId == nil ? nil : origin
            )
        }
    }

    public static func listTeams(
        origin: String,
        token: String,
        orgId: String,
        serverId: String? = nil,
        serverLabel: String? = nil
    ) -> [CloudTeamSummary] {
        let raw = origin.withCString { cO in
            token.withCString { cT in
                orgId.withCString { cId in
                    consumeCString(tb_cloud_get_org_json(cO, cT, cId))
                }
            }
        }
        guard let dict = parseJSONDict(raw), let arr = dict["teams"] as? [[String: Any]] else { return [] }
        return arr.compactMap { row in
            guard let id = row["id"] as? String, let name = row["name"] as? String else { return nil }
            let role = (row["caller_role"] as? String) ?? (row["role"] as? String) ?? "member"
            return CloudTeamSummary(
                id: id,
                name: name,
                parentTeamId: row["parent_team_id"] as? String,
                organizationId: orgId,
                role: role,
                serverId: serverId,
                serverLabel: serverLabel,
                serverOrigin: serverId == nil ? nil : origin
            )
        }
    }

    public static func listInvitations(
        origin: String,
        token: String,
        serverId: String? = nil,
        serverLabel: String? = nil
    ) -> [CloudIncomingInvitation] {
        let raw = origin.withCString { cO in token.withCString { cT in consumeCString(tb_cloud_list_invitations_json(cO, cT)) } }
        guard let dict = parseJSONDict(raw), let arr = dict["invitations"] as? [[String: Any]] else { return [] }
        return arr.compactMap { row in
            guard let id = row["id"] as? String else { return nil }
            let kind = (row["kind"] as? String) ?? "org"
            let teamName = (row["team_name"] as? String).flatMap { $0.isEmpty ? nil : $0 }
            let orgName = (row["organization_name"] as? String).flatMap { $0.isEmpty ? nil : $0 }
            let targetName = teamName
                ?? orgName
                ?? (row["target_name"] as? String)
                ?? (row["org_name"] as? String)
                ?? "Organization"
            let email = (row["inviter_email"] as? String)
                ?? (row["email"] as? String)
                ?? ""
            return CloudIncomingInvitation(
                id: id,
                kind: kind,
                targetName: targetName,
                role: (row["role"] as? String) ?? "member",
                email: email,
                serverId: serverId,
                serverLabel: serverLabel,
                serverOrigin: serverId == nil ? nil : origin
            )
        }
    }

    public static func acceptInvitation(origin: String, token: String, kind: String, id: String) -> Bool {
        let raw = origin.withCString { cO in
            token.withCString { cT in
                kind.withCString { cK in
                    id.withCString { cI in
                        consumeCString(tb_cloud_accept_invitation_json(cO, cT, cK, cI))
                    }
                }
            }
        }
        guard let dict = parseJSONDict(raw) else { return false }
        return (dict["ok"] as? Bool) != false
    }

    public static func declineInvitation(origin: String, token: String, kind: String, id: String) -> Bool {
        let raw = origin.withCString { cO in
            token.withCString { cT in
                kind.withCString { cK in
                    id.withCString { cI in
                        consumeCString(tb_cloud_decline_invitation_json(cO, cT, cK, cI))
                    }
                }
            }
        }
        return (parseJSONDict(raw)?["ok"] as? Bool) == true
    }

    public static func listSyncScopes(
        origin: String,
        token: String,
        serverId: String? = nil
    ) -> [CloudSyncScopeInfo] {
        let raw = origin.withCString { cO in token.withCString { cT in consumeCString(tb_cloud_list_sync_scopes_json(cO, cT)) } }
        guard let dict = parseJSONDict(raw), let arr = dict["scopes"] as? [[String: Any]] else { return [] }
        return arr.compactMap { row in
            guard let wire = row["scope"] as? String else { return nil }
            let localScope = serverId.flatMap { $0.isEmpty ? nil : "server:\($0)::\(wire)" } ?? wire
            let epoch = (row["epoch"] as? NSNumber)?.int64Value ?? 1
            let horizon = (row["horizon"] as? NSNumber)?.int64Value ?? 0
            let stopped = (row["stopped"] as? Bool) ?? false
            let displayName = (row["display_name"] as? String)
                ?? (row["organization_name"] as? String)
                ?? (row["name"] as? String)
                ?? wire
            return CloudSyncScopeInfo(
                scope: localScope,
                name: displayName,
                role: (row["role"] as? String) ?? "member",
                epoch: epoch,
                horizon: horizon,
                stopped: stopped,
                wireScope: wire,
                serverId: serverId,
                serverOrigin: serverId == nil ? nil : origin
            )
        }
    }

    public static func generateDeviceKeys() -> [String: String]? {
        guard let raw = consumeCString(tb_cloud_generate_device_keys_json()),
              let dict = parseJSONDict(raw),
              (dict["ok"] as? Bool) != false
        else { return nil }
        var out: [String: String] = [:]
        for (k, v) in dict {
            if let s = v as? String { out[k] = s }
        }
        return out["dsk_seed_b64"] != nil ? out : nil
    }

    @discardableResult
    public static func registerDevice(origin: String, token: String, payloadJSON: String) -> Bool {
        let raw = origin.withCString { cO in
            token.withCString { cT in
                payloadJSON.withCString { cP in
                    consumeCString(tb_cloud_register_device_json(cO, cT, cP))
                }
            }
        }
        guard let dict = parseJSONDict(raw) else { return false }
        return (dict["ok"] as? Bool) != false && (dict["id"] as? String) != nil
    }

    public static func createOrg(origin: String, token: String, name: String, slug: String) -> Result<CloudOrgSummary, Error> {
        let raw = origin.withCString { cO in
            token.withCString { cT in
                name.withCString { cN in
                    slug.withCString { cS in
                        consumeCString(tb_cloud_create_org_json(cO, cT, cN, cS))
                    }
                }
            }
        }
        guard let dict = parseJSONDict(raw),
              (dict["ok"] as? Bool) != false,
              let id = dict["id"] as? String,
              let createdName = dict["name"] as? String
        else {
            let msg = (parseJSONDict(raw)?["error"] as? String) ?? "Failed to create organization"
            return .failure(NSError(domain: "TermBase.Cloud", code: 2, userInfo: [NSLocalizedDescriptionKey: msg]))
        }
        return .success(CloudOrgSummary(
            id: id,
            name: createdName,
            slug: (dict["slug"] as? String) ?? slug,
            role: (dict["caller_role"] as? String) ?? (dict["role"] as? String) ?? "owner"
        ))
    }

    public static func createTeam(
        origin: String,
        token: String,
        orgId: String,
        name: String,
        slug: String,
        parentTeamId: String? = nil
    ) -> Result<CloudTeamSummary, Error> {
        let raw: String? = origin.withCString { cO in
            token.withCString { cT in
                orgId.withCString { cOrg in
                    name.withCString { cN in
                        slug.withCString { cS in
                            if let pid = parentTeamId, !pid.isEmpty {
                                return pid.withCString { cP in
                                    consumeCString(tb_cloud_create_team_json(cO, cT, cOrg, cN, cS, cP))
                                }
                            }
                            return consumeCString(tb_cloud_create_team_json(cO, cT, cOrg, cN, cS, nil))
                        }
                    }
                }
            }
        }
        guard let dict = parseJSONDict(raw),
              (dict["ok"] as? Bool) != false,
              let id = dict["id"] as? String,
              let createdName = dict["name"] as? String
        else {
            let msg = (parseJSONDict(raw)?["error"] as? String) ?? "Failed to create team"
            return .failure(NSError(domain: "TermBase.Cloud", code: 3, userInfo: [NSLocalizedDescriptionKey: msg]))
        }
        return .success(CloudTeamSummary(
            id: id,
            name: createdName,
            parentTeamId: dict["parent_team_id"] as? String ?? parentTeamId,
            organizationId: orgId,
            role: (dict["caller_role"] as? String) ?? (dict["role"] as? String) ?? "owner"
        ))
    }

    public static func syncPull(origin: String, token: String, scope: String, cursor: String? = nil) -> [String: Any]? {
        let raw: String? = origin.withCString { cO in
            token.withCString { cT in
                scope.withCString { cS in
                    if let cursor, !cursor.isEmpty {
                        return cursor.withCString { cC in
                            consumeCString(tb_cloud_sync_pull_json(cO, cT, cS, cC))
                        }
                    }
                    return consumeCString(tb_cloud_sync_pull_json(cO, cT, cS, nil))
                }
            }
        }
        guard let dict = parseJSONDict(raw), (dict["ok"] as? Bool) != false else { return nil }
        return dict
    }

    public static func syncPush(origin: String, token: String, dskSeedB64: String, scope: String, payloadJSON: String) -> [String: Any]? {
        let raw = origin.withCString { cO in
            token.withCString { cT in
                dskSeedB64.withCString { cD in
                    scope.withCString { cS in
                        payloadJSON.withCString { cP in
                            consumeCString(tb_cloud_sync_push_json(cO, cT, cD, cS, cP))
                        }
                    }
                }
            }
        }
        guard let dict = parseJSONDict(raw), (dict["ok"] as? Bool) != false else { return nil }
        return dict
    }

    public static func ensureDeviceIdentity(existingJSON: String?) -> (identity: [String: String], upgraded: Bool)? {
        let raw: String? = if let existingJSON, !existingJSON.isEmpty {
            existingJSON.withCString { cE in
                consumeCString(tb_cloud_ensure_device_identity_json(cE))
            }
        } else {
            consumeCString(tb_cloud_ensure_device_identity_json(nil))
        }
        guard let dict = parseJSONDict(raw),
              (dict["ok"] as? Bool) == true,
              let idObj = dict["identity"] as? [String: Any]
        else { return nil }
        var strMap: [String: String] = [:]
        for (k, v) in idObj {
            if let s = v as? String { strMap[k] = s }
        }
        return (strMap, (dict["upgraded"] as? Bool) ?? false)
    }

    public static func listScopeRecipients(origin: String, token: String, scope: String) -> [[String: Any]] {
        let raw = origin.withCString { cO in
            token.withCString { cT in
                scope.withCString { cS in
                    consumeCString(tb_cloud_list_scope_recipients_json(cO, cT, cS))
                }
            }
        }
        guard let dict = parseJSONDict(raw),
              let arr = dict["recipients"] as? [[String: Any]]
        else { return [] }
        return arr
    }

    public static func generateVaultKey() -> (vkB64: String, kv: UInt32)? {
        let raw = consumeCString(tb_crypto_generate_vault_key_json())
        guard let dict = parseJSONDict(raw),
              (dict["ok"] as? Bool) == true,
              let vk = dict["vk_b64"] as? String
        else { return nil }
        let kv = (dict["kv"] as? NSNumber)?.uint32Value ?? 1
        return (vk, kv)
    }

    public static func wrapVaultKey(
        vkB64: String,
        kv: UInt32,
        recipientDekPubB64: String,
        senderDskSeedB64: String,
        scope: String,
        origin: String
    ) -> [String: Any]? {
        let raw = vkB64.withCString { cVk in
            recipientDekPubB64.withCString { cRec in
                senderDskSeedB64.withCString { cDsk in
                    scope.withCString { cSc in
                        origin.withCString { cOrig in
                            consumeCString(tb_crypto_wrap_vault_key_json(cVk, kv, cRec, cDsk, cSc, cOrig))
                        }
                    }
                }
            }
        }
        guard let dict = parseJSONDict(raw),
              (dict["ok"] as? Bool) == true,
              let wrap = dict["wrap"] as? [String: Any]
        else { return nil }
        return wrap
    }

    public static func unwrapVaultKey(
        wrapJSON: String,
        recipientDekSeedB64: String,
        senderDskPubB64: String,
        scope: String,
        origin: String
    ) -> (vkB64: String, kv: UInt32)? {
        let raw = wrapJSON.withCString { cW in
            recipientDekSeedB64.withCString { cDek in
                senderDskPubB64.withCString { cPub in
                    scope.withCString { cSc in
                        origin.withCString { cOrig in
                            consumeCString(tb_crypto_unwrap_vault_key_json(cW, cDek, cPub, cSc, cOrig))
                        }
                    }
                }
            }
        }
        guard let dict = parseJSONDict(raw),
              (dict["ok"] as? Bool) == true,
              let vk = dict["vk_b64"] as? String
        else { return nil }
        let kv = (dict["kv"] as? NSNumber)?.uint32Value ?? 1
        return (vk, kv)
    }

    public static func sealKeychainSecret(
        vkB64: String,
        kv: UInt32,
        origin: String,
        scope: String,
        recordId: String,
        kind: String,
        secret: String
    ) -> [String: Any]? {
        let raw = vkB64.withCString { cVk in
            origin.withCString { cO in
                scope.withCString { cSc in
                    recordId.withCString { cId in
                        kind.withCString { cK in
                            secret.withCString { cSec in
                                consumeCString(tb_crypto_seal_keychain_secret_json(cVk, kv, cO, cSc, cId, cK, cSec))
                            }
                        }
                    }
                }
            }
        }
        guard let dict = parseJSONDict(raw),
              (dict["ok"] as? Bool) == true,
              let env = dict["secret_envelope"] as? [String: Any]
        else { return nil }
        return env
    }

    public static func openKeychainSecret(
        vkB64: String,
        origin: String,
        scope: String,
        recordId: String,
        kind: String,
        envelopeJSON: String
    ) -> String? {
        let raw = vkB64.withCString { cVk in
            origin.withCString { cO in
                scope.withCString { cSc in
                    recordId.withCString { cId in
                        kind.withCString { cK in
                            envelopeJSON.withCString { cEnv in
                                consumeCString(tb_crypto_open_keychain_secret_json(cVk, cO, cSc, cId, cK, cEnv))
                            }
                        }
                    }
                }
            }
        }
        guard let dict = parseJSONDict(raw),
              (dict["ok"] as? Bool) == true,
              let sec = dict["secret"] as? String
        else { return nil }
        return sec
    }
}
