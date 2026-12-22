import Foundation

/// Runs optional per-host Pre-Connect and Post-Disconnect hook scripts on macOS,
/// armed with a detached parent-PID watchdog so Post-Disconnect teardown executes
/// even if TermBase is force-quit (`kill -9`) or crashes.
public final class TermBaseHookRunner: @unchecked Sendable {
    private struct ArmedTeardown {
        let tabId: String
        let host: SavedHost
        let postScript: String
        let markerFile: URL
        let watchdogPID: Int32?
    }

    private let lock = NSLock()
    private var armedByTab: [String: ArmedTeardown] = [:]

    public init() {}

    public func runPreConnectAndArmTeardown(tabId: String, host: SavedHost) {
        #if os(macOS)
        let pre = host.preConnectHook.trimmingCharacters(in: .whitespacesAndNewlines)
        let post = host.postDisconnectHook.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !pre.isEmpty || !post.isEmpty else { return }

        let env = hookEnvironment(for: host)
        if !pre.isEmpty {
            executeShellScript(pre, env: env, wait: true)
        }

        if !post.isEmpty {
            let markerDir = FileManager.default.temporaryDirectory
                .appendingPathComponent("termbase-hooks", isDirectory: true)
            try? FileManager.default.createDirectory(
                at: markerDir,
                withIntermediateDirectories: true,
                attributes: [.posixPermissions: 0o700]
            )
            let marker = markerDir.appendingPathComponent("hook-\(UUID().uuidString).armed")
            FileManager.default.createFile(atPath: marker.path, contents: Data(), attributes: [.posixPermissions: 0o600])
            let watchdogPID = spawnForceQuitWatchdog(marker: marker, postScript: post, env: env)
            lock.lock()
            armedByTab[tabId] = ArmedTeardown(
                tabId: tabId,
                host: host,
                postScript: post,
                markerFile: marker,
                watchdogPID: watchdogPID
            )
            lock.unlock()
        }
        #endif
    }

    public func runTeardown(forTabId tabId: String, wait: Bool = false) {
        #if os(macOS)
        lock.lock()
        let entry = armedByTab.removeValue(forKey: tabId)
        lock.unlock()
        guard let entry else { return }
        // Remove marker BEFORE running so detached watchdog sees clean exit and does not double-run.
        try? FileManager.default.removeItem(at: entry.markerFile)
        if let pid = entry.watchdogPID, pid > 0 {
            kill(pid, SIGTERM)
        }
        executeShellScript(entry.postScript, env: hookEnvironment(for: entry.host), wait: wait)
        #endif
    }

    public func teardownAll(wait: Bool = true) {
        #if os(macOS)
        lock.lock()
        let all = Array(armedByTab.values)
        armedByTab.removeAll()
        lock.unlock()
        for entry in all {
            try? FileManager.default.removeItem(at: entry.markerFile)
            if let pid = entry.watchdogPID, pid > 0 {
                kill(pid, SIGTERM)
            }
            executeShellScript(entry.postScript, env: hookEnvironment(for: entry.host), wait: wait)
        }
        #endif
    }

    #if os(macOS)
    private func hookEnvironment(for host: SavedHost) -> [String: String] {
        var env = ProcessInfo.processInfo.environment
        env["TERMBASE_HOST_ID"] = host.id
        env["TERMBASE_HOST_LABEL"] = host.label
        env["TERMBASE_HOST_ADDRESS"] = host.address
        env["TERMBASE_HOST_PORT"] = String(host.port)
        env["TERMBASE_HOST_USER"] = host.username
        env["TERMBASE_HOST_PROTOCOL"] = host.protocolKind.rustWire
        env["TERMBASE_HOST_ENV"] = host.environment.rawValue
        return env
    }

    private func executeShellScript(_ script: String, env: [String: String], wait: Bool) {
        let proc = Process()
        proc.executableURL = URL(fileURLWithPath: "/bin/sh")
        proc.arguments = ["-c", script]
        proc.environment = env
        proc.standardOutput = FileHandle.nullDevice
        proc.standardError = FileHandle.nullDevice
        do {
            try proc.run()
            if wait {
                let deadline = Date().addingTimeInterval(15)
                while proc.isRunning && Date() < deadline {
                    Thread.sleep(forTimeInterval: 0.05)
                }
                if proc.isRunning {
                    proc.terminate()
                }
            }
        } catch {}
    }

    private func spawnForceQuitWatchdog(marker: URL, postScript: String, env: [String: String]) -> Int32? {
        let parentPID = ProcessInfo.processInfo.processIdentifier
        let quotedMarker = "'" + marker.path.replacingOccurrences(of: "'", with: "'\\''") + "'"
        let quotedScript = "'" + postScript.replacingOccurrences(of: "'", with: "'\\''") + "'"
        let watchdog = """
        while kill -0 \(parentPID) 2>/dev/null; do
          [ -f \(quotedMarker) ] || exit 0
          sleep 1
        done
        if [ -f \(quotedMarker) ]; then
          rm -f \(quotedMarker)
          /bin/sh -c \(quotedScript) >/dev/null 2>&1 || true
        fi
        """
        let proc = Process()
        proc.executableURL = URL(fileURLWithPath: "/bin/sh")
        proc.arguments = ["-c", watchdog]
        proc.environment = env
        proc.standardOutput = FileHandle.nullDevice
        proc.standardError = FileHandle.nullDevice
        do {
            try proc.run()
            return proc.processIdentifier
        } catch {
            return nil
        }
    }
    #endif
}
