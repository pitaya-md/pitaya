import ImageIO
import OSLog
import UIKit

/// How many bytes of pictures stay in memory. The system lays out more than the screen shows, and a
/// picture that is gone by then loads again and again.
private let mostKept = 192 * 1024 * 1024
/// Each time that pictures show, the system lays out and draws what is around them again.
private let arrivalTime = DispatchTimeInterval.milliseconds(80)
/// Larger pictures take long to read, also when they show small.
private let mostPixels: CGFloat = 120_000_000
private let mostBytes = 32 * 1024 * 1024
private let logger = Logger(subsystem: "app.pitaya", category: "note")

enum PictureKey: Hashable {
	/// What the source calls it.
	case named(String)
	/// The text of its block.
	case drawing(String)
	case diagram(SvgPicture)

	fileprivate var cached: NSString {
		switch self {
		case .named(let name): return "named \(name)" as NSString
		case .drawing(let source): return "drawing \(source)" as NSString
		case .diagram(let picture): return "diagram \(ObjectIdentifier(picture))" as NSString
		}
	}
}

extension SvgPicture: Hashable {
	public static func == (one: SvgPicture, other: SvgPicture) -> Bool { one === other }

	public func hash(into hasher: inout Hasher) { hasher.combine(ObjectIdentifier(self)) }

	var size: CGSize { CGSize(width: CGFloat(width()), height: CGFloat(height())) }
}

/// The pictures and drawings of the open note. They load when the screen shows them.
final class NotePictures {
	/// The one who hears this answers with `locate`.
	var onWanted: (String) -> Void = { _ in }
	/// These pictures are there now, or cannot show.
	var onRead: (Set<PictureKey>) -> Void = { _ in }

	typealias ShownWidth = (CGSize) -> CGFloat
	fileprivate typealias Read = (size: CGSize, image: CGImage)

	private enum Source {
		case address(URL)
		case drawing(String)
		case diagram(SvgPicture)
		case missing
	}

	private struct Picture {
		let source: Source
		/// In its own pixels.
		let size: CGSize?
		/// More pixels than this do not exist, or take too much memory.
		var mostWidth = CGFloat.infinity
	}

	private var pictures: [PictureKey: Picture] = [:]
	private var loading: [PictureKey: ShownWidth] = [:]
	/// What was read and waits for the pictures that come right after it.
	private var arrived: [(key: PictureKey, source: Source, read: Read?)] = []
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
		arrived = []
		images.removeAllObjects()
	}

	/// In its own pixels. `nil` until the picture was read.
	func size(_ key: PictureKey) -> CGSize? {
		if case .diagram(let picture) = key { return picture.size }
		return pictures[key]?.size
	}

	func isBroken(_ key: PictureKey) -> Bool { pictures[key].map { $0.size == nil } ?? false }

	/// Loads the picture when it is not in memory. `shownWidth` says how many pixels of the screen one
	/// of some size takes.
	func image(_ key: PictureKey, _ shownWidth: @escaping ShownWidth) -> CGImage? {
		let image = images.object(forKey: key.cached)
		let known = pictures[key]
		if let image, let known, let size = known.size,
			CGFloat(image.width) >= min(shownWidth(size), known.mostWidth).rounded(.down)
		{
			return image
		}
		guard !isBroken(key), loading[key] == nil else { return image }
		loading[key] = shownWidth
		if let source = known?.source ?? source(of: key) {
			load(key, source, shownWidth)
		} else if case .named(let name) = key {
			// The one who hears this changes the text, which must not happen while it is drawn.
			DispatchQueue.main.async { [onWanted] in onWanted(name) }
		}
		return image
	}

	private func source(of key: PictureKey) -> Source? {
		switch key {
		case .drawing(let source): return .drawing(source)
		case .diagram(let picture): return .diagram(picture)
		case .named(let name):
			let isWeb = ["https://", "http://"].contains { name.hasPrefix($0) }
			return isWeb ? URL(string: name).map { .address($0) } : nil
		}
	}

	/// `location` is the path of the file, or `nil` when there is none.
	func locate(_ name: String, _ location: String?) {
		let key = PictureKey.named(name)
		guard let shownWidth = loading[key] else { return }
		if let location {
			load(key, .address(URL(fileURLWithPath: location)), shownWidth)
		} else if pictures[key] == nil {
			finish(key, .missing, nil)
		} else {
			loading[key] = nil
		}
	}

	/// Asks again for the pictures that had no file, after the files changed.
	func wantMissing() {
		for (key, picture) in pictures {
			guard case .missing = picture.source, case .named(let name) = key, loading[key] == nil
			else { continue }
			loading[key] = { $0.width }
			onWanted(name)
		}
	}

	private func load(_ key: PictureKey, _ source: Source, _ shownWidth: @escaping ShownWidth) {
		let asked = generation
		let done: (Read?) -> Void = { read in
			DispatchQueue.main.async { [weak self] in
				guard let self, asked == generation else { return }
				finish(key, source, read)
			}
		}
		switch source {
		case .missing:
			done(nil)
		case .drawing(let source):
			work.async { done(draw(shownWidth) { try SvgPicture.drawing(source: source) }) }
		case .diagram(let picture):
			work.async { done(draw(shownWidth) { picture }) }
		case .address(let address) where address.isFileURL:
			work.async { done(readFile(address, shownWidth)) }
		case .address(let address):
			PictureDownload.start(address) { [work] data, type in
				work.async {
					guard let data else { return done(nil) }
					if type == "image/svg+xml" {
						return done(draw(shownWidth) { try SvgPicture.read(svg: data) })
					}
					let source = CGImageSourceCreateWithData(data as CFData, nil)
					done(source.flatMap { read($0, shownWidth) })
				}
			}
		}
	}

	private func finish(_ key: PictureKey, _ source: Source, _ read: Read?) {
		arrived.append((key, source, read))
		guard arrived.count == 1 else { return }
		let asked = generation
		DispatchQueue.main.asyncAfter(deadline: .now() + arrivalTime) { [weak self] in
			guard let self, asked == generation else { return }
			let arrived = arrived
			self.arrived = []
			for (key, source, read) in arrived { keep(key, source, read) }
			onRead(Set(arrived.map(\.key)))
		}
	}

	private func keep(_ key: PictureKey, _ source: Source, _ read: Read?) {
		let shownWidth = loading.removeValue(forKey: key)
		var picture = Picture(source: source, size: read?.size)
		if let (size, image) = read {
			let width = CGFloat(image.width)
			if let shownWidth, width < shownWidth(size).rounded(.down) { picture.mostWidth = width }
			images.setObject(image, forKey: key.cached, cost: image.bytesPerRow * image.height)
		}
		pictures[key] = picture
	}
}

/// Stops as soon as the picture turns out to be too large.
private final class PictureDownload: NSObject, URLSessionDataDelegate {
	typealias Done = (_ data: Data?, _ type: String?) -> Void

	private var data = Data()
	private let done: Done

	private init(_ done: @escaping Done) {
		self.done = done
	}

	static func start(_ address: URL, _ done: @escaping Done) {
		let session = URLSession(
			configuration: .default, delegate: PictureDownload(done), delegateQueue: nil)
		session.dataTask(with: address).resume()
		session.finishTasksAndInvalidate()
	}

	func urlSession(
		_ session: URLSession, dataTask: URLSessionDataTask, didReceive response: URLResponse,
		completionHandler: @escaping (URLSession.ResponseDisposition) -> Void
	) {
		completionHandler(response.expectedContentLength > Int64(mostBytes) ? .cancel : .allow)
	}

	func urlSession(_ session: URLSession, dataTask: URLSessionDataTask, didReceive part: Data) {
		data.append(part)
		if data.count > mostBytes { dataTask.cancel() }
	}

	func urlSession(
		_ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?
	) {
		if let error { warn(error) }
		done(error == nil ? data : nil, task.response?.mimeType)
	}
}

private func warn(_ error: Error) {
	logger.warning("A picture cannot show: \(error.localizedDescription, privacy: .public)")
}

private func readFile(_ file: URL, _ shownWidth: NotePictures.ShownWidth) -> NotePictures.Read? {
	guard file.pathExtension.lowercased() == "svg" else {
		return CGImageSourceCreateWithURL(file as CFURL, nil).flatMap { read($0, shownWidth) }
	}
	let size = (try? file.resourceValues(forKeys: [.fileSizeKey]))?.fileSize ?? 0
	guard size <= mostBytes else { return nil }
	return draw(shownWidth) { try SvgPicture.read(svg: Data(contentsOf: file)) }
}

private func draw(
	_ shownWidth: NotePictures.ShownWidth, _ open: () throws -> SvgPicture
) -> NotePictures.Read? {
	let picture: SvgPicture
	do {
		picture = try open()
	} catch {
		warn(error)
		return nil
	}
	let size = picture.size
	let wanted = UInt32(min(max(shownWidth(size), 1), CGFloat(UInt16.max)).rounded(.up))
	guard let pixels = picture.pixels(width: wanted),
		let bytes = CGDataProvider(data: pixels.bytes as CFData)
	else { return nil }
	let image = CGImage(
		width: Int(pixels.width), height: Int(pixels.height), bitsPerComponent: 8, bitsPerPixel: 32,
		bytesPerRow: Int(pixels.width) * 4, space: CGColorSpaceCreateDeviceRGB(),
		bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.premultipliedLast.rawValue),
		provider: bytes, decode: nil, shouldInterpolate: true, intent: .defaultIntent)
	return image.flatMap(drawable).map { (size, $0) }
}

private func read(
	_ source: CGImageSource, _ shownWidth: NotePictures.ShownWidth
) -> NotePictures.Read? {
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
	return image.flatMap(drawable).map { (size, $0) }
}

/// The same picture with its pixels as the screen wants them. ImageIO can give a photo that it only decodes
/// when something draws it, each time again, and the text is drawn on the main thread.
private func drawable(_ image: CGImage) -> CGImage? {
	guard let colors = CGColorSpace(name: CGColorSpace.sRGB) else { return image }
	let isOpaque = [.none, .noneSkipFirst, .noneSkipLast].contains(image.alphaInfo)
	let alpha: CGImageAlphaInfo = isOpaque ? .noneSkipFirst : .premultipliedFirst
	let context = CGContext(
		data: nil, width: image.width, height: image.height, bitsPerComponent: 8, bytesPerRow: 0,
		space: colors, bitmapInfo: alpha.rawValue | CGBitmapInfo.byteOrder32Little.rawValue)
	guard let context else { return image }
	context.interpolationQuality = .none
	context.draw(image, in: CGRect(x: 0, y: 0, width: image.width, height: image.height))
	return context.makeImage()
}
