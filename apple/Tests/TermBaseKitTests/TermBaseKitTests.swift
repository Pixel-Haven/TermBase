import CryptoKit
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

@MainActor
@Test func rustMultiCompetitorImportRoundTrip() throws {
    let formats = NativeImport.supportedFormats()
    #expect(formats.count >= 12)
    #expect(formats.contains(where: { $0.id == "ssh-config" }))
    #expect(formats.contains(where: { $0.id == "putty" }))
    #expect(formats.contains(where: { $0.id == "mobaxterm" }))
    #expect(formats.contains(where: { $0.id == "tabby" }))
    #expect(formats.contains(where: { $0.id == "securecrt" }))
    #expect(formats.contains(where: { $0.id == "royaltsx" }))
    #expect(formats.contains(where: { $0.id == "mremoteng" }))
    #expect(formats.contains(where: { $0.id == "json" }))

    let termiusPayload = """
    {
      "groups": [{"id": "g1", "label": "Singapore Prod"}],
      "hosts": [{"id": "h1", "label": "prod-sg-01", "address": "10.0.10.5", "port": 2222, "username": "ops", "group": "g1"}],
      "port_forwardings": [{"label": "DB", "type": "local", "host_id": "h1", "local_port": 15432, "destination_address": "127.0.0.1", "destination_port": 5432}]
    }
    """
    let preview = try NativeImport.parse(format: "auto", content: termiusPayload, filename: "termius.json").get()
    #expect(preview.detectedFormatId == "termius-json")
    #expect(preview.hosts.count == 1)
    #expect(preview.hosts[0].groupName == "Singapore Prod")
    #expect(preview.tunnels.count == 1)

    let tmp = FileManager.default.temporaryDirectory.appendingPathComponent("tb-import-\(UUID().uuidString).json").path
    defer { try? FileManager.default.removeItem(atPath: tmp) }
    let state = TermBaseAppState(vaultPath: tmp)
    let firstCommit = state.commitImport(preview)
    #expect(firstCommit.hostsAdded == 1)
    #expect(firstCommit.tunnelsAdded == 1)
    // Second commit should dedupe cleanly
    let secondCommit = state.commitImport(preview)
    #expect(secondCommit.hostsAdded == 0)
    #expect(secondCommit.tunnelsAdded == 0)

    let moba = "[Bookmarks_1]\nSubRep=Windows\nImgNum=41\nwin-dc=#91#4%10.5.5.9%3389%Administrator%0%-1%\n"
    let mobaPreview = try NativeImport.parse(format: "auto", content: moba, filename: "sessions.mxtsessions").get()
    #expect(mobaPreview.detectedFormatId == "mobaxterm")
    #expect(mobaPreview.hosts.first?.protocolKind == .rdp)
}

@Test func otaUpdaterVerifiesCanonicalEd25519SignatureAndRejectsTampering() throws {
    let priv = Curve25519.Signing.PrivateKey()
    let pubRaw = priv.publicKey.rawRepresentation
    let art = TermBaseOtaArtifact(
        filename: "TermBase-0.1.0-macos-arm64.zip",
        download_url: "https://termbase.app/downloads/TermBase-0.1.0-macos-arm64.zip",
        sha256: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        size_bytes: 9_500_000,
        platform: "macos",
        arch: "arm64"
    )
    let canonical = TermBaseUpdater.canonicalSigningPayload(
        domain: "termbase-update-v1",
        platform: "macos",
        arch: "arm64",
        version: "0.1.0",
        buildNumber: 5,
        artifact: art
    )
    #expect(canonical == "termbase-update-v1|macos|arm64|0.1.0|5|aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa|https://termbase.app/downloads/TermBase-0.1.0-macos-arm64.zip")

    let sig = try priv.signature(for: Data(canonical.utf8))
    let validResp = TermBaseOtaCheckResponse(
        update_available: true,
        latest_version: "0.1.0",
        build_number: 5,
        release_notes: "OTA build 5",
        artifact: art,
        signature_domain: "termbase-update-v1",
        signature_b64: sig.base64EncodedString(),
        signing_kid: "kid-test"
    )
    #expect(try TermBaseUpdater.verifyEd25519Signature(response: validResp, platform: "macos", arch: "arm64", publicKeyRaw: pubRaw) == true)

    let tamperedResp = TermBaseOtaCheckResponse(
        update_available: true,
        latest_version: "0.1.0",
        build_number: 6,
        release_notes: "Tampered",
        artifact: art,
        signature_domain: "termbase-update-v1",
        signature_b64: sig.base64EncodedString(),
        signing_kid: "kid-test"
    )
    #expect(try TermBaseUpdater.verifyEd25519Signature(response: tamperedResp, platform: "macos", arch: "arm64", publicKeyRaw: pubRaw) == false)
}

@Test func hookRunnerExecutesPreConnectAndPostDisconnectCleanly() throws {
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent("tb-hook-test-\(UUID().uuidString)", isDirectory: true)
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: dir) }

    let preFile = dir.appendingPathComponent("pre.txt")
    let postFile = dir.appendingPathComponent("post.txt")

    let host = SavedHost(
        id: "h-hook-1",
        label: "HookTestHost",
        username: "ops",
        address: "10.0.0.42",
        port: 22,
        protocolKind: .ssh,
        environment: .staging,
        preConnectHook: "printf '%s' \"$TERMBASE_HOST_LABEL:$TERMBASE_HOST_ADDRESS\" > '\(preFile.path)'",
        postDisconnectHook: "printf '%s' \"closed:$TERMBASE_HOST_ID\" > '\(postFile.path)'"
    )

    let runner = TermBaseHookRunner()
    runner.runPreConnectAndArmTeardown(tabId: "tab-hook-1", host: host)
    #expect((try? String(contentsOf: preFile, encoding: .utf8)) == "HookTestHost:10.0.0.42")
    #expect(!FileManager.default.fileExists(atPath: postFile.path))

    runner.runTeardown(forTabId: "tab-hook-1", wait: true)
    #expect((try? String(contentsOf: postFile, encoding: .utf8)) == "closed:h-hook-1")
}

@MainActor
@Test func savedGroupsPersistHierarchyBreadcrumbsAndMoveHost() {
    let tmp = FileManager.default.temporaryDirectory.appendingPathComponent("tb-groups-\(UUID().uuidString).json").path
    defer { try? FileManager.default.removeItem(atPath: tmp) }

    let state = TermBaseAppState(vaultPath: tmp)
    let prod = SavedGroup(id: "grp-prod", name: "Production", environment: .production)
    let eu = SavedGroup(id: "grp-eu", parentGroupId: "grp-prod", name: "EU-West", environment: .production)
    state.upsertGroup(prod)
    state.upsertGroup(eu)

    let host = SavedHost(id: "h-eu-1", groupId: "grp-eu", label: "eu-app-01", username: "ops", address: "10.1.0.5", port: 22, groupName: "EU-West")
    state.upsertHost(host)

    #expect(state.recursiveHostCount(in: "grp-prod") == 1)
    #expect(state.childSubgroupCount(in: "grp-prod") == 1)
    #expect(state.groupBreadcrumbs(for: "grp-eu").map(\.name) == ["Production", "EU-West"])

    state.moveHost("h-eu-1", toGroupId: "grp-prod")
    let reloaded = TermBaseAppState(vaultPath: tmp)
    #expect(reloaded.groups.count == 2)
    #expect(reloaded.hosts.first(where: { $0.id == "h-eu-1" })?.groupId == "grp-prod")
}

@MainActor
@Test func selfContainedAesGcmVaultDuplicatesHostSecretsAndGroups() {
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent("tb-vault-dup-\(UUID().uuidString)", isDirectory: true)
    try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: dir) }

    let vaultFile = dir.appendingPathComponent("vault.json").path
    let state = TermBaseAppState(vaultPath: vaultFile)
    let grpA = SavedGroup(id: "grp-a", name: "Folder A", environment: .local)
    let grpB = SavedGroup(id: "grp-b", name: "Folder B", environment: .staging)
    state.upsertGroup(grpA)
    state.upsertGroup(grpB)

    let host = SavedHost(id: "h-orig", groupId: "grp-a", label: "Orbit", username: "admin", address: "10.0.0.10", port: 3389, protocolKind: .rdp, groupName: "Folder A", rdpConfig: RdpHostConfig())
    state.upsertHost(host, password: "vault-only-password")
    #expect(state.hostPassword(for: "h-orig") == "vault-only-password")

    // Duplicate in same group
    let dupSame = state.duplicateHost("h-orig")
    #expect(dupSame != nil)
    #expect(dupSame?.label == "Orbit Copy")
    #expect(dupSame?.groupId == "grp-a")
    #expect(state.hostPassword(for: dupSame!.id) == "vault-only-password")

    // Ctrl+Drag/Drop duplicate directly into Folder B
    let dupIntoB = state.duplicateHost("h-orig", intoGroupId: "grp-b", useSourceGroup: false)
    #expect(dupIntoB != nil)
    #expect(dupIntoB?.groupId == "grp-b")
    #expect(dupIntoB?.groupName == "Folder B")
    #expect(state.hostPassword(for: dupIntoB!.id) == "vault-only-password")

    // Deleting original does not remove duplicate's encrypted secret
    state.deleteHost(id: "h-orig")
    #expect(state.hostPassword(for: "h-orig") == nil)
    #expect(state.hostPassword(for: dupIntoB!.id) == "vault-only-password")
}

@MainActor
@Test func orgVaultScopingAndDeviceKeyGenerationWorkCleanly() {
    let keys = NativeCloud.generateDeviceKeys()
    #expect(keys != nil)
    #expect((keys?["machine_id_hash"]?.count ?? 0) == 64)
    #expect((keys?["dsk_seed_b64"]?.count ?? 0) >= 40)
    #expect((keys?["dsk_public_key_b64"]?.count ?? 0) >= 40)
    #expect((keys?["dek_public_key_b64"]?.count ?? 0) >= 40)

    let tmp = FileManager.default.temporaryDirectory.appendingPathComponent("tb-org-scope-\(UUID().uuidString).json").path
    defer { try? FileManager.default.removeItem(atPath: tmp) }
    let state = TermBaseAppState(vaultPath: tmp)

    let orgScope = "org:0196f1a2-0000-7000-8000-000000000099"
    state.upsertHost(SavedHost(id: "h-personal", vaultId: "personal", label: "Personal Box", username: "me", address: "10.0.0.2", port: 22))
    state.upsertHost(SavedHost(id: "h-org", vaultId: orgScope, label: "Pixel Haven Prod", username: "ops", address: "10.0.4.12", port: 22))
    state.upsertGroup(SavedGroup(id: "g-org", vaultId: orgScope, name: "Infra"))

    // Personal vault excludes org hosts/groups
    state.selectWorkspace(scope: "personal", name: "Personal Vault", role: .owner)
    #expect(state.filteredHosts.contains(where: { $0.id == "h-personal" }))
    #expect(!state.filteredHosts.contains(where: { $0.id == "h-org" }))
    #expect(state.subgroups(in: nil).isEmpty)

    // Org vault shows org hosts/groups and isolates personal hosts
    state.selectWorkspace(scope: orgScope, name: "Pixel Haven", role: .admin)
    #expect(state.filteredHosts.map(\.id) == ["h-org"])
    #expect(state.subgroups(in: nil).map(\.id) == ["g-org"])

    // All Vaults shows both
    state.selectWorkspace(scope: "all", name: "All Vaults", role: .owner)
    #expect(state.filteredHosts.contains(where: { $0.id == "h-personal" }))
    #expect(state.filteredHosts.contains(where: { $0.id == "h-org" }))
}

@MainActor
@Test func keychainPromotionDeduplicatesHostSecretsAndGeneratesEd25519Keypair() {
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent("tb-kc-promo-\(UUID().uuidString)", isDirectory: true)
    try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: dir) }

    let vaultFile = dir.appendingPathComponent("vault.json").path

    // Simulate two legacy hosts storing identical direct passwords in secrets.tbvault (no keychain_items yet)
    let seed = TermBaseAppState(vaultPath: vaultFile)
    seed.upsertHost(SavedHost(id: "h-orbit", label: "Orbit", username: "mhd@example.com", address: "10.0.0.1", port: 3389, protocolKind: .rdp))
    seed.upsertHost(SavedHost(id: "h-orion", label: "Orion", username: "mhd@example.com", address: "10.0.0.2", port: 3389, protocolKind: .rdp))
    _ = NativeSecretVault.set("shared-secret-pw", account: "host:h-orbit:password", namespace: "host-secrets", vaultPath: vaultFile)
    _ = NativeSecretVault.set("shared-secret-pw", account: "host:h-orion:password", namespace: "host-secrets", vaultPath: vaultFile)

    // Reloading automatically promotes and deduplicates into ONE visible TermBase Keychain identity
    let loaded = TermBaseAppState(vaultPath: vaultFile)
    #expect(loaded.keychainItems.count == 1)
    let kcId = loaded.keychainItems[0].id
    #expect(loaded.hostsUsingKeychain(id: kcId).count == 2)
    #expect(loaded.hostPassword(for: "h-orbit") == "shared-secret-pw")
    #expect(loaded.hostPassword(for: "h-orion") == "shared-secret-pw")
    #expect(loaded.keychainSecret(for: kcId) == "shared-secret-pw")

    // Pure-Rust Ed25519 keypair generation works via FFI
    let kp = NativeSSHKeygen.generateEd25519(comment: "ops@pixelhaven")
    #expect(kp != nil)
    #expect(kp?.privateKeyPem.contains("BEGIN OPENSSH PRIVATE KEY") == true)
    #expect(kp?.publicKeyOpenSSH.hasPrefix("ssh-ed25519 ") == true)
    #expect(kp?.fingerprint.hasPrefix("SHA256:") == true)
}

@MainActor
@Test func keychainTunnelsSnippetsAndWorkspacesRespectVaultScopeSwitch() {
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent("termbase-vault-scope-\(UUID().uuidString)")
    defer { try? FileManager.default.removeItem(at: dir) }
    let vpath = dir.appendingPathComponent("vault.json").path

    let st = TermBaseAppState(vaultPath: vpath)
    let orgScope = "org:01a2c000-0000-7000-8000-000000000001"
    let linkedScope = "server:srv-corp::org:01a2c000-0000-7000-8000-000000000002"

    st.upsertKeychainEntry(KeychainEntry(id: "kc-personal", vaultId: "personal", label: "Personal Key", kind: "ed25519"), secret: "secret-a")
    st.upsertKeychainEntry(KeychainEntry(id: "kc-org", vaultId: orgScope, label: "Org Key", kind: "ed25519"), secret: "secret-a")
    st.upsertKeychainEntry(KeychainEntry(id: "kc-linked", vaultId: linkedScope, label: "Corp Key", kind: "password"), secret: "secret-b")
    st.upsertTunnel(PortForwardRule(id: "tun-p", vaultId: "personal", hostId: "local-shell", label: "Personal Tun", bindPort: 5433, targetPort: 5432))
    st.upsertTunnel(PortForwardRule(id: "tun-o", vaultId: orgScope, hostId: "local-shell", label: "Org Tun", bindPort: 5434, targetPort: 5432))
    st.upsertSnippet(SnippetItem(id: "sn-p", vaultId: "personal", name: "Personal Snip", body: "uptime"))
    st.upsertSnippet(SnippetItem(id: "sn-o", vaultId: orgScope, name: "Org Snip", body: "df -h"))
    st.upsertWorkspace(SavedWorkspace(id: "ws-p", vaultId: "personal", name: "Personal WS", hostIds: ["local-shell"]))
    st.upsertWorkspace(SavedWorkspace(id: "ws-o", vaultId: orgScope, name: "Org WS", hostIds: ["local-shell"]))

    // Default: personal vault
    #expect(st.scopedKeychainItems.map(\.id) == ["kc-personal"])
    #expect(st.scopedTunnels.map(\.id) == ["tun-p"])
    #expect(st.scopedSnippets.map(\.id) == ["sn-p"])
    #expect(st.scopedWorkspaces.map(\.id) == ["ws-p"])

    // Switch to primary org vault
    st.selectWorkspace(scope: orgScope, name: "Acme", role: .owner)
    #expect(st.scopedKeychainItems.map(\.id) == ["kc-org"])
    #expect(st.scopedTunnels.map(\.id) == ["tun-o"])
    #expect(st.scopedSnippets.map(\.id) == ["sn-o"])
    #expect(st.scopedWorkspaces.map(\.id) == ["ws-o"])

    // Switch to linked self-hosted server org vault
    st.selectWorkspace(scope: linkedScope, name: "Corp", role: .member)
    #expect(st.scopedKeychainItems.map(\.id) == ["kc-linked"])

    // All Vaults merges across every server & scope
    st.selectWorkspace(scope: "all", name: "All Vaults", role: .owner)
    #expect(st.scopedKeychainItems.count == 3)
    #expect(st.scopedTunnels.count == 2)
    #expect(st.scopedSnippets.count == 2)
    #expect(st.scopedWorkspaces.count == 2)

    // Host password deduplication must stay isolated per vault (never link an Org host to a Personal key)
    let orgHost = SavedHost(id: "h-org-1", vaultId: orgScope, label: "Org DB", username: "ops", address: "10.0.0.10")
    st.upsertHost(orgHost, password: "shared-password")
    let persHost = SavedHost(id: "h-pers-1", vaultId: "personal", label: "Personal Box", username: "ops", address: "10.0.0.11")
    st.upsertHost(persHost, password: "shared-password")
    let orgKcId = st.hosts.first(where: { $0.id == "h-org-1" })?.keychainItemId
    let persKcId = st.hosts.first(where: { $0.id == "h-pers-1" })?.keychainItemId
    #expect(orgKcId != nil && persKcId != nil && orgKcId != persKcId)
}

@Test func suiteTb1E2eeVaultKeyAndKeychainSecretEnvelopeRoundTripViaFFI() throws {
    let devA = try #require(NativeCloud.ensureDeviceIdentity(existingJSON: nil))
    let devB = try #require(NativeCloud.ensureDeviceIdentity(existingJSON: nil))
    let dskSeedA = try #require(devA.identity["dsk_seed_b64"])
    let dskPubA = try #require(devA.identity["dsk_public_key_b64"])
    let dekSeedB = try #require(devB.identity["dek_seed_b64"])
    let dekPubB = try #require(devB.identity["dek_public_key_b64"])

    let vk = try #require(NativeCloud.generateVaultKey())
    let scope = "org:01a2cc2c-2b2d-79f4-8a63-f7b092e1c96b"
    let origin = "https://api.termbase.app"

    // Device A wraps Vault Key to Device B's X25519 DEK
    let wrapDict = try #require(NativeCloud.wrapVaultKey(
        vkB64: vk.vkB64,
        kv: vk.kv,
        recipientDekPubB64: dekPubB,
        senderDskSeedB64: dskSeedA,
        scope: scope,
        origin: origin
    ))
    let wrapData = try JSONSerialization.data(withJSONObject: wrapDict)
    let wrapJSON = try #require(String(data: wrapData, encoding: .utf8))

    // Device B verifies A's Ed25519 signature and unwraps VK
    let unwrapped = try #require(NativeCloud.unwrapVaultKey(
        wrapJSON: wrapJSON,
        recipientDekSeedB64: dekSeedB,
        senderDskPubB64: dskPubA,
        scope: scope,
        origin: origin
    ))
    #expect(unwrapped.vkB64 == vk.vkB64)
    #expect(unwrapped.kv == vk.kv)

    // Device A seals RSA private key into Suite tb1 secret_envelope; Device B opens it
    let pem = "-----BEGIN OPENSSH PRIVATE KEY-----\nTEST-CROSS-DEVICE-KEY\n-----END OPENSSH PRIVATE KEY-----"
    let envDict = try #require(NativeCloud.sealKeychainSecret(
        vkB64: vk.vkB64,
        kv: vk.kv,
        origin: origin,
        scope: scope,
        recordId: "kc-di-rsa",
        kind: "rsa",
        secret: pem
    ))
    let envData = try JSONSerialization.data(withJSONObject: envDict)
    let envJSON = try #require(String(data: envData, encoding: .utf8))

    let decrypted = try #require(NativeCloud.openKeychainSecret(
        vkB64: unwrapped.vkB64,
        origin: origin,
        scope: scope,
        recordId: "kc-di-rsa",
        kind: "rsa",
        envelopeJSON: envJSON
    ))
    #expect(decrypted == pem)
}

@MainActor
@Test func duplicateThenEditAndDeleteTracksDirtySyncStateAcrossRestarts() throws {
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent("termbase-dirty-sync-\(UUID().uuidString)")
    defer { try? FileManager.default.removeItem(at: dir) }
    let vpath = dir.appendingPathComponent("vault.json").path

    let st = TermBaseAppState(vaultPath: vpath)
    let orig = SavedHost(id: "h-orig", vaultId: "personal", label: "AWS - ORYZON", username: "ubuntu", address: "54.151.198.23", port: 22)
    st.upsertHost(orig)
    #expect(st.isRecordLocallyDirty(kind: "host", id: "h-orig"))

    let dup = try #require(st.duplicateHost("h-orig"))
    #expect(st.isRecordLocallyDirty(kind: "host", id: dup.id))

    var edited = dup
    edited.label = "AWS - TORQUE"
    edited.address = "18.142.178.219"
    st.upsertHost(edited)
    #expect(st.isRecordLocallyDirty(kind: "host", id: dup.id))
    #expect(st.hosts.first(where: { $0.id == dup.id })?.label == "AWS - TORQUE")

    // Reloading state from disk preserves dirty marker so next sync pushes edited label instead of reverting
    let reloaded = TermBaseAppState(vaultPath: vpath)
    #expect(reloaded.isRecordLocallyDirty(kind: "host", id: dup.id))
    #expect(reloaded.hosts.first(where: { $0.id == dup.id })?.label == "AWS - TORQUE")

    // Deleting a host marks it pending delete so server deletion propagates instead of resurrecting
    reloaded.deleteHost(id: dup.id)
    #expect(reloaded.isRecordPendingDelete(kind: "host", id: dup.id))
    #expect(!reloaded.isRecordLocallyDirty(kind: "host", id: dup.id))
}

@MainActor
@Test func duplicatingAndEditingHostReusesExistingKeychainWithoutDuplicating() throws {
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent("termbase-dup-kc-\(UUID().uuidString)")
    defer { try? FileManager.default.removeItem(at: dir) }
    let vpath = dir.appendingPathComponent("vault.json").path

    let st = TermBaseAppState(vaultPath: vpath)
    let pem = "-----BEGIN OPENSSH PRIVATE KEY-----\nSHARED-PROD-KEY-TEST\n-----END OPENSSH PRIVATE KEY-----"
    let orig = SavedHost(id: "h-kc-1", vaultId: "personal", label: "AWS - ORYZON", username: "ubuntu", address: "54.151.198.23", port: 22)
    st.upsertHost(orig, keyPem: pem)
    #expect(st.keychainItems.count == 1)
    let origKcId = try #require(st.hosts.first(where: { $0.id == "h-kc-1" })?.keychainItemId)

    // Duplicating a connection MUST reuse the same Keychain entry (zero new Keychain entries)
    let dup = try #require(st.duplicateHost("h-kc-1"))
    #expect(dup.keychainItemId == origKcId)
    #expect(st.keychainItems.count == 1)

    // Editing the duplicate and re-passing the identical PEM (even with a different username) MUST STILL reuse the same Keychain entry!
    var edited = dup
    edited.label = "AWS - TORQUE"
    edited.username = "deploy"
    edited.address = "18.142.178.219"
    st.upsertHost(edited, keyPem: pem + "\n")
    #expect(st.keychainItems.count == 1)
    #expect(st.hosts.first(where: { $0.id == dup.id })?.keychainItemId == origKcId)
    #expect(st.hostKeyPem(for: dup.id) == pem)
}
