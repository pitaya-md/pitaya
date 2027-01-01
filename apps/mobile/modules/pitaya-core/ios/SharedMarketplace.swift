import Foundation

/// The one `Marketplace` of the app, which keeps its lists next to the other files of the app.
final class SharedMarketplace {
	private var known: Marketplace?
	private let turn = NSLock()

	func get() throws -> Marketplace {
		turn.lock()
		defer { turn.unlock() }
		if let known { return known }
		let folder = try FileManager.default.url(
			for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true)
		let marketplace = Marketplace(folder: folder.appendingPathComponent("marketplace").path)
		known = marketplace
		return marketplace
	}
}
