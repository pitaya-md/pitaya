import Foundation
import UIKit

/// One `Server` for each address, because each renews its session alone. Not for the main thread,
/// which it waits for.
final class Servers {
	private var known: [String: Server] = [:]
	private let turn = NSLock()
	private lazy var deviceName = DispatchQueue.main.sync {
		MainActor.assumeIsolated { UIDevice.current.name }
	}

	func at(_ address: String) throws -> Server {
		turn.lock()
		defer { turn.unlock() }
		if let server = known[address] { return server }
		let server = try Server(
			address: address,
			deviceName: deviceName,
			system: "ios",
			keychain: Keychain()
		)
		// Two spellings of one address share the server.
		let shared = known[server.address()] ?? server
		known[server.address()] = shared
		known[address] = shared
		return shared
	}
}
