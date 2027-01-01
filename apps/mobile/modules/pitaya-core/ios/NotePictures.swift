import ImageIO
import OSLog
import UIKit

/// How many bytes of pictures stay in memory, which is a few screens.
private let mostKept = 64 * 1024 * 1024
/// Larger pictures take long to read, also when they show small.
private let mostPixels: CGFloat = 120_000_000
private let mostWebBytes = 32 * 1024 * 1024
private let logger = Logger(subsystem: "app.pitaya", category: "note")

/// The pictures of the open note, by what its source calls them. They load when the screen shows them.
final class NotePictures {
	/// The one who hears this answers with `locate`.
	var onWanted: (String) -> Void = { _ in }
	/// A picture is there now, or cannot show.
	var onRead: (String) -> Void = { _ in }

	typealias ShownWidth = (CGSize) -> CGFloat

	private struct Picture {
		let address: URL?
		/// In its own pixels.
		let size: CGSize?
	}

	private var pictures: [String: Picture] = [:]
	private var loading: [String: ShownWidth] = [:]
	private let images = NSCache<NSString, CGImage>()
	/// What was asked for another note has another number.
	private var generation = 0
	private let work = DispatchQueue(label: "app.pitaya.note-pictures", qos: .utility)

	init() {
		images.totalCostLimit = mostKept
	}

	func clear() {
		generation += 1
		pictures = [:]
		loading = [:]
		images.removeAllObjects()
	}

	/// In its own pixels. `nil` until the picture was read.
	func size(_ name: String) -> CGSize? { pictures[name]?.size }

	func isBroken(_ name: String) -> Bool { pictures[name].map { $0.size == nil } ?? false }

	/// Loads the picture when it is not in memory. `shownWidth` says how many pixels of the screen one
	/// of some size takes.
	func image(_ name: String, _ shownWidth: @escaping ShownWidth) -> CGImage? {
		let image = images.object(forKey: name as NSString)
		let known = pictures[name]
		if let image, let size = known?.size,
			CGFloat(image.width) >= min(shownWidth(size), size.width).rounded(.down)
		{
			return image
		}
		guard !isBroken(name), loading[name] == nil else { return image }
		loading[name] = shownWidth
		let web = ["https://", "http://"].contains { name.hasPrefix($0) } ? URL(string: name) : nil
		if let address = known?.address ?? web {
			load(name, address, shownWidth)
		} else {
			// The one who hears this changes the text, which must not happen while it is drawn.
			DispatchQueue.main.async { [onWanted] in onWanted(name) }
		}
		return image
	}

	/// `location` is the path of the file, or `nil` when there is none.
	func locate(_ name: String, _ location: String?) {
		guard let shownWidth = loading[name], pictures[name] == nil else { return }
		guard let location else { return finish(name, nil, nil) }
		load(name, URL(fileURLWithPath: location), shownWidth)
	}

	private func load(_ name: String, _ address: URL, _ shownWidth: @escaping ShownWidth) {
		let asked = generation
		let done: ((size: CGSize, image: CGImage)?) -> Void = { read in
			DispatchQueue.main.async { [weak self] in
				guard let self, asked == generation else { return }
				finish(name, address, read)
			}
		}
		if address.isFileURL {
			work.async { done(CGImageSourceCreateWithURL(address as CFURL, nil).flatMap { read($0, shownWidth) }) }
			return
		}
		URLSession.shared.dataTask(with: address) { [work] data, _, error in
			if let error {
				logger.warning("A picture cannot show: \(error.localizedDescription, privacy: .public)")
			}
			work.async {
				let data = data.flatMap { $0.count <= mostWebBytes ? $0 : nil }
				let source = data.flatMap { CGImageSourceCreateWithData($0 as CFData, nil) }
				done(source.flatMap { read($0, shownWidth) })
			}
		}.resume()
	}

	private func finish(_ name: String, _ address: URL?, _ read: (size: CGSize, image: CGImage)?) {
		loading[name] = nil
		pictures[name] = Picture(address: address, size: read?.size)
		if let image = read?.image {
			images.setObject(image, forKey: name as NSString, cost: image.bytesPerRow * image.height)
		}
		onRead(name)
	}
}

private func read(
	_ source: CGImageSource, _ shownWidth: NotePictures.ShownWidth
) -> (size: CGSize, image: CGImage)? {
	let properties = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any]
	guard let width = properties?[kCGImagePropertyPixelWidth] as? CGFloat,
		let height = properties?[kCGImagePropertyPixelHeight] as? CGFloat,
		width > 0, height > 0, width * height <= mostPixels
	else { return nil }
	// The camera turns a photo on its side and says so beside it.
	let turn = properties?[kCGImagePropertyOrientation] as? Int ?? 1
	let size = turn > 4 ? CGSize(width: height, height: width) : CGSize(width: width, height: height)
	let scale = min(max(shownWidth(size), 1) / size.width, 1)
	let options: [CFString: Any] = [
		kCGImageSourceCreateThumbnailFromImageAlways: true,
		kCGImageSourceCreateThumbnailWithTransform: true,
		kCGImageSourceShouldCacheImmediately: true,
		kCGImageSourceThumbnailMaxPixelSize: (max(size.width, size.height) * scale).rounded(.up),
	]
	let image = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary)
	return image.map { (size, $0) }
}
