import Foundation

/// Every vault that the app has used, because a vault can be open only once.
final class OpenVaults {
	/// Where the app keeps what the person may change in them, next to its other files.
	private let state = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
		.appendingPathComponent("Pitaya/state.json").path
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
		vault.followKnownAccess(state: state)
		known[location] = vault
		return vault
	}
}
