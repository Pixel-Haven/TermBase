import Foundation
import Security

/// Apple Developer ID Keychain access-group hygiene (`AGENTS.md` §6):
/// Pins consistent `<TEAM_ID>.app.termbase.shared` access group and `ThisDeviceOnly`
/// accessibility for `DSK`/`DEK` and host credentials so OTA updates never trigger repeated prompts.
public enum KeychainHygiene {
    public static let bundleIdentifier = "app.termbase.macos"
    public static let sharedAccessGroupSuffix = "app.termbase.shared"

    public static func accessGroup(teamID: String) -> String {
        "\(teamID).\(sharedAccessGroupSuffix)"
    }

    public static func designatedRequirement(teamID: String) -> String {
        """
        identifier "\(bundleIdentifier)" and anchor apple generic and certificate 1[field.1.2.840.113635.100.6.2.6] /* exists */ and certificate leaf[field.1.2.840.113635.100.6.13] /* exists */ and certificate leaf[subject.OU] = "\(teamID)"
        """
    }

    /// Builds a Keychain query enforcing `ThisDeviceOnly` for non-synced device secrets (`DSK`/`DEK`).
    public static func deviceSecretQuery(account: String, service: String = "app.termbase.device-keys", teamID: String? = nil) -> [String: Any] {
        var query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
            kSecAttrAccessible as String: kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly,
        ]
        if let teamID, !teamID.isEmpty {
            query[kSecAttrAccessGroup as String] = accessGroup(teamID: teamID)
        }
        return query
    }

    @discardableResult
    public static func saveSecretWithStatus(
        _ value: String,
        account: String,
        service: String = "app.termbase.host-secrets"
    ) -> OSStatus {
        let data = Data(value.utf8)
        let matchQuery: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
        ]
        let updateAttrs: [String: Any] = [
            kSecValueData as String: data,
        ]
        let updateStatus = SecItemUpdate(matchQuery as CFDictionary, updateAttrs as CFDictionary)
        if updateStatus == errSecSuccess {
            return errSecSuccess
        }
        if updateStatus != errSecItemNotFound {
            SecItemDelete(matchQuery as CFDictionary)
        }
        var addQuery = deviceSecretQuery(account: account, service: service)
        addQuery[kSecValueData as String] = data
        return SecItemAdd(addQuery as CFDictionary, nil)
    }

    @discardableResult
    public static func saveSecret(_ value: String, account: String, service: String = "app.termbase.host-secrets") -> Bool {
        saveSecretWithStatus(value, account: account, service: service) == errSecSuccess
    }

    public static func loadSecretWithStatus(
        account: String,
        service: String = "app.termbase.host-secrets"
    ) -> (value: String?, status: OSStatus) {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
            kSecReturnData as String: true,
            kSecMatchLimit as String: kSecMatchLimitOne,
        ]
        var item: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &item)
        guard status == errSecSuccess, let data = item as? Data else { return (nil, status) }
        return (String(data: data, encoding: .utf8), status)
    }

    public static func loadSecret(account: String, service: String = "app.termbase.host-secrets") -> String? {
        loadSecretWithStatus(account: account, service: service).value
    }

    public static func deleteSecret(account: String, service: String = "app.termbase.host-secrets") {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
        ]
        SecItemDelete(query as CFDictionary)
    }

    /// All legacy Apple Keychain service identifiers ever written by older TermBase builds.
    public static let legacyServices: [String] = [
        "app.termbase.host-secrets",
        "app.termbase.cloud",
        "app.termbase.ai",
        "app.termbase.device-keys",
        "app.termbase.keychain",
    ]

    /// Immediately exports every legacy TermBase entry from Apple Keychain across `services`,
    /// passes `(service, account, plaintextValue)` to `migrate`, and deletes the Apple Keychain
    /// record as soon as `migrate` confirms persistence inside TermBase's own AES-256-GCM vault.
    @discardableResult
    public static func migrateAndPurgeLegacyItems(
        services: [String] = legacyServices,
        migrate: (_ service: String, _ account: String, _ value: String) -> Bool
    ) -> Int {
        var migratedCount = 0
        for service in services {
            let query: [String: Any] = [
                kSecClass as String: kSecClassGenericPassword,
                kSecAttrService as String: service,
                kSecReturnAttributes as String: true,
                kSecReturnData as String: true,
                kSecMatchLimit as String: kSecMatchLimitAll,
            ]
            var result: CFTypeRef?
            let status = SecItemCopyMatching(query as CFDictionary, &result)
            guard status == errSecSuccess, let raw = result else { continue }

            let rows: [[String: Any]]
            if let arr = raw as? [[String: Any]] {
                rows = arr
            } else if let single = raw as? [String: Any] {
                rows = [single]
            } else {
                continue
            }

            for row in rows {
                guard let account = row[kSecAttrAccount as String] as? String,
                      !account.isEmpty,
                      let data = row[kSecValueData as String] as? Data,
                      let value = String(data: data, encoding: .utf8),
                      !value.isEmpty
                else { continue }

                if migrate(service, account, value) {
                    deleteSecret(account: account, service: service)
                    migratedCount += 1
                }
            }
        }
        return migratedCount
    }
}
