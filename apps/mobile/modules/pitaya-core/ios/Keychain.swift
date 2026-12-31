import Foundation
import Security

/// The keychain of the system. Its entries stay on this phone and out of backups, and the app reads
/// them only after the first unlock.
final class Keychain: PhoneKeychain {
	private func entry(_ name: String) -> [CFString: Any] {
		[
			kSecClass: kSecClassGenericPassword,
			kSecAttrService: "Pitaya Sync",
			kSecAttrAccount: name,
		]
	}

	func read(name: String) throws -> Data? {
		var query = entry(name)
		query[kSecReturnData] = true
		var value: CFTypeRef?
		let status = SecItemCopyMatching(query as CFDictionary, &value)
		if status == errSecItemNotFound { return nil }
		try check(status)
		return value as? Data
	}

	func write(name: String, value: Data) throws {
		let change: [CFString: Any] = [
			kSecValueData: value,
			kSecAttrAccessible: kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly,
		]
		let status = SecItemUpdate(entry(name) as CFDictionary, change as CFDictionary)
		guard status == errSecItemNotFound else { return try check(status) }
		let new = entry(name).merging(change) { _, value in value }
		try check(SecItemAdd(new as CFDictionary, nil))
	}

	func remove(name: String) throws {
		let status = SecItemDelete(entry(name) as CFDictionary)
		if status != errSecItemNotFound { try check(status) }
	}

	private func check(_ status: OSStatus) throws {
		guard status != errSecSuccess else { return }
		let reason = SecCopyErrorMessageString(status, nil) as String?
		throw KeychainFailure.Refused(reason: reason ?? "the keychain answered \(status)")
	}
}
