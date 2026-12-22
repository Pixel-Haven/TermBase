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
}
