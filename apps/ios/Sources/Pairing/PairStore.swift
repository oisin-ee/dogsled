import Foundation
import Security

/// Only this actor touches the pairing item. A locked Keychain is a failure, not a missing pair.
actor PairStore {
    enum Failure: Error { case keychain, invalidRecord }

    private var item: [String: Any] {
        [kSecClass as String: kSecClassGenericPassword,
         kSecAttrService as String: "ee.dogsled.ios.pairing",
         kSecAttrAccount as String: "device",
         kSecAttrSynchronizable as String: false]
    }

    func restore(_ origin: DirectOrigin) throws -> String? {
        var query = item
        query[kSecMatchLimit as String] = kSecMatchLimitOne
        query[kSecReturnData as String] = true
        var value: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &value)
        if status == errSecItemNotFound { return nil }
        guard status == errSecSuccess else { throw Failure.keychain }
        guard let data = value as? Data, let link = String(data: data, encoding: .utf8),
              let token = origin.credential(in: link) else { throw Failure.invalidRecord }
        return token
    }

    func save(_ link: String, origin: DirectOrigin) throws -> String {
        guard let token = origin.credential(in: link) else { throw Failure.invalidRecord }
        let attributes: [String: Any] = [kSecValueData as String: Data(link.utf8),
                                         kSecAttrAccessible as String: kSecAttrAccessibleWhenUnlockedThisDeviceOnly]
        let record = item.merging(attributes) { _, value in value }
        var status = SecItemAdd(record as CFDictionary, nil)
        if status == errSecDuplicateItem {
            status = SecItemUpdate(item as CFDictionary, attributes as CFDictionary)
        }
        guard status == errSecSuccess else { throw Failure.keychain }
        return token
    }

    func forget() throws {
        let status = SecItemDelete(item as CFDictionary)
        guard status == errSecSuccess || status == errSecItemNotFound else { throw Failure.keychain }
    }
}
