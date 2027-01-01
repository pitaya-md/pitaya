import Foundation
import OSLog
import UIKit

private let types = [
	("public.png", "image/png"), ("public.jpeg", "image/jpeg"), ("com.compuserve.gif", "image/gif"),
	("org.webmproject.webp", "image/webp"), ("public.heic", "image/heic"),
]

private let logger = Logger(subsystem: "app.pitaya", category: "note")

/// A picture that a person pastes into a note.
struct PastedPicture {
	let data: Data
	let mimeType: String

	/// A picture without text, as on the desktop.
	init?(_ pasteboard: UIPasteboard) {
		guard !pasteboard.hasStrings else { return nil }
		for (type, mimeType) in types {
			guard let data = pasteboard.data(forPasteboardType: type) else { continue }
			self.data = data
			self.mimeType = mimeType
			return
		}
		guard let data = pasteboard.image?.pngData() else { return nil }
		self.data = data
		mimeType = "image/png"
	}

	/// Keeps it where the app can read it later. Blocks.
	func save() -> [String: String]? {
		let file = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
		do {
			try data.write(to: file)
			return ["location": file.absoluteString, "mimeType": mimeType]
		} catch {
			let reason = error.localizedDescription
			logger.error("A picture cannot be pasted: \(reason, privacy: .public)")
			return nil
		}
	}
}
