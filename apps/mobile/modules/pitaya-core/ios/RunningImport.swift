import Foundation

/// The last import that began, which the app watches and stops from another thread.
final class RunningImport {
	private var progress: ImportProgress?
	private let turn = NSLock()

	var current: ImportProgress? {
		turn.lock()
		defer { turn.unlock() }
		return progress
	}

	func start() -> ImportProgress {
		turn.lock()
		defer { turn.unlock() }
		let started = ImportProgress()
		progress = started
		return started
	}
}
