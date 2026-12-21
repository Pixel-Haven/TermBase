import Foundation
import Testing
@testable import TermBaseKit

@Test func pureNeutralDarkAndLightPaletteObeysRGEqualB() {
    for mode in TermBaseThemeMode.allCases {
        let palette = TermBasePalette.forMode(mode)
        for surface in palette.structuralSurfaces {
            #expect(surface.isPureNeutral, "surface (\(surface.r),\(surface.g),\(surface.b)) must satisfy R==G==B")
        }
    }
}

@Test func rustZeroCopyTerminalFrameABIRoundTrip() {
    #expect(CoreFFI.abiVersion == 2)
    #expect(CoreFFI.cellByteSize == 16)

    let buf = NativeTerminalBuffer(cols: 80, rows: 24)
    #expect(buf != nil)
    buf?.feed("\u{001B}[1;38;2;34;197;94mTermBase Native\u{001B}[0m")

    let lines = buf?.visibleLines() ?? []
    #expect(lines.first == "TermBase Native")

    buf?.withZeroCopyFrame { cells, cols, rows, _, _, _ in
        #expect(cols == 80)
        #expect(rows == 24)
        #expect(cells[0].codepoint == UInt32(UnicodeScalar("T").value))
        #expect(cells[0].fg_rgb == 0x0022C55E)
    }
}

@Test func rustSafeModeInterceptionFromSwift() {
    let blocked = NativeSafeMode.evaluate(
        command: "sudo rm -rf /var/lib/postgresql/data/*",
        environment: .production,
        level: .guarded,
        biometricPolicy: true
    )
    #expect(blocked != nil)
    #expect(blocked?.ruleName == "Recursive Force Delete")
    #expect(blocked?.requiresBiometric == true)

    let allowed = NativeSafeMode.evaluate(
        command: "uptime && df -h",
        environment: .production,
        level: .guarded,
        biometricPolicy: true
    )
    #expect(allowed == nil)
}

@Test func rustLocalPTYExecutesFromSwift() {
    let pty = NativeLocalPTY(shell: "/bin/sh", cols: 80, rows: 24)
    #expect(pty != nil)
    _ = pty?.write("echo SWIFT_RUST_PTY_OK\nexit\n")

    var collected = Data()
    for _ in 0 ..< 40 {
        let chunk = pty?.readNonBlocking() ?? Data()
        if !chunk.isEmpty {
            collected.append(chunk)
            if String(decoding: collected, as: UTF8.self).contains("SWIFT_RUST_PTY_OK") {
                break
            }
        }
        Thread.sleep(forTimeInterval: 0.025)
    }
    #expect(String(decoding: collected, as: UTF8.self).contains("SWIFT_RUST_PTY_OK"))
}

@MainActor
@Test func rustAtomicStorageRoundTripsHosts() {
    let tmp = FileManager.default.temporaryDirectory.appendingPathComponent("tb-swift-\(UUID().uuidString).json").path
    defer { try? FileManager.default.removeItem(atPath: tmp) }
    let state = TermBaseAppState(vaultPath: tmp)
    let host = SavedHost(id: "h-test-1", label: "staging-app", username: "deploy", address: "10.0.2.5", port: 2222, protocolKind: .ssh, environment: .staging, safeMode: .alert)
    state.upsertHost(host)

    let reloaded = TermBaseAppState(vaultPath: tmp)
    #expect(reloaded.hosts.contains(where: { $0.id == "h-test-1" && $0.port == 2222 }))
}

@Test func keychainHygienePinsTeamAccessGroupAndDesignatedRequirement() {
    let teamID = "PIXELHAVEN1"
    #expect(KeychainHygiene.accessGroup(teamID: teamID) == "PIXELHAVEN1.app.termbase.shared")
    let req = KeychainHygiene.designatedRequirement(teamID: teamID)
    #expect(req.contains("app.termbase.macos"))
    #expect(req.contains("subject.OU"))
    #expect(req.contains(teamID))
}

@Test func rdpProtocolDefaultsAndConfigRoundTrip() {
    #expect(ConnectionProtocol.rdp.defaultPort == 3389)
    #expect(ConnectionProtocol.fromRustWire("rdp") == .rdp)
    let host = SavedHost(
        id: "h-rdp-1",
        label: "win-app-01",
        username: "admin",
        address: "10.0.5.10",
        port: 3389,
        protocolKind: .rdp,
        environment: .staging,
        rdpConfig: RdpHostConfig(domain: "CORP", width: 1920, height: 1080, enableTls: true, enableNla: true)
    )
    let roundTripped = SavedHost.fromRustDict(host.toRustDict())
    #expect(roundTripped?.protocolKind == .rdp)
    #expect(roundTripped?.port == 3389)
    #expect(roundTripped?.rdpConfig?.domain == "CORP")
    #expect(roundTripped?.rdpConfig?.width == 1920)
}
