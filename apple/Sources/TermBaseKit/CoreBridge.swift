import CTermBaseFFI
import Foundation

/// Safe Swift 6 bridge over TermBase's compiled Rust Zero-Copy C Terminal Frame ABI (`libtb_ffi.a`).
public enum CoreFFI {
    public static var abiVersion: UInt32 {
        tb_abi_version()
    }

    public static var cellByteSize: Int {
        MemoryLayout<TbTermCell>.size
    }
}

/// Snapshot copied or inspected directly from Rust's zero-copy 16-byte `TbTermCell` grid.
public struct TerminalCellSnapshot: Sendable {
    public let codepoint: UInt32
    public let fgRGB: UInt32
    public let bgRGB: UInt32
    public let flags: UInt16
    public let colorMode: UInt8

    public var scalar: Character {
        if let s = UnicodeScalar(codepoint) {
            return Character(s)
        }
        return " "
    }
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

    public func readNonBlocking(maxBytes: Int = 4096) -> Data {
        var buf = [UInt8](repeating: 0, count: maxBytes)
        let n = buf.withUnsafeMutableBufferPointer { ptr -> Int in
            guard let base = ptr.baseAddress else { return -1 }
            return Int(tb_pty_read(handle, base, maxBytes))
        }
        if n <= 0 {
            return Data()
        }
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
}

public enum SafeModeLevel: UInt8, CaseIterable, Sendable {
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
        let rawPtr = command.withCString { cstr in
            tb_safemode_evaluate_json(cstr, environment.ffiCode, level.rawValue, biometricPolicy ? 1 : 0)
        }
        guard let rawPtr else { return nil }
        defer { tb_string_free(rawPtr) }
        let jsonStr = String(cString: rawPtr)
        guard
            let data = jsonStr.data(using: .utf8),
            let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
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
