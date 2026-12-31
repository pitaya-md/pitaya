import Foundation

/// Every vault that the app has used, because a vault can be open only once.
final class OpenVaults {
	private var known: [String: OpenVault] = [:]
	private let turn = NSLock()

	func at(_ location: String) throws -> OpenVault {
		turn.lock()
		defer { turn.unlock() }
		if let vault = known[location] {
			if vault.isPresent() { return vault }
			known[location] = nil
		}
		let vault = try OpenVault(location: location)
		known[location] = vault
		return vault
	}
}
