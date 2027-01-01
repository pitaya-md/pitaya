import UIKit

/// A picture, or a card with a name for an embedded note and for a picture that cannot show.
final class NoteEmbedLook {
	let picture: String?
	private let embed: NoteEmbed
	private let page: NotePage
	private let scale: CGFloat
	private let pictures: NotePictures
	private let label: NSAttributedString

	init(_ embed: NoteEmbed, _ sheet: NoteSheet) {
		self.embed = embed
		picture = embed.picture
		page = sheet.page
		scale = sheet.scale
		pictures = sheet.pictures
		let style = NSMutableParagraphStyle()
		style.lineBreakMode = .byTruncatingTail
		label = NSAttributedString(
			string: embed.label,
			attributes: [
				.font: sheet.font(0), .foregroundColor: UIColor(argb: page.card.text),
				.paragraphStyle: style,
			])
	}

	private var isCard: Bool { picture.map(pictures.isBroken) ?? true }
	private var padding: CGFloat { CGFloat(page.card.padding) * scale }
	private var gap: CGFloat { CGFloat(page.pictureGap) * scale }

	/// What it takes of a row, where `room` is the width of the text.
	func size(room: CGFloat) -> CGSize {
		if isCard {
			let height = label.size().height
			return CGSize(width: min(label.size().width + 2 * padding, room), height: height)
		}
		let area = area(room, picture.flatMap(pictures.size))
		return CGSize(width: area.width, height: area.height + 2 * gap)
	}

	private func area(_ room: CGFloat, _ size: CGSize?) -> CGSize {
		let highest = CGFloat(page.maxPictureHeight)
		let shape = size.map { $0.width / $0.height } ?? 1
		let width: CGFloat
		switch (embed.width.map(CGFloat.init), embed.height.map(CGFloat.init)) {
		case (let wide?, let high?): width = min(wide, high * shape)
		case (let wide?, nil): width = wide
		default: width = size.map { min($0.width, highest * shape) } ?? highest / 2
		}
		let across = min(width, room)
		return CGSize(width: across, height: across / shape)
	}

	/// `row` begins where the embed does and ends with the room for text.
	func draw(in row: CGRect, _ context: CGContext) {
		let room = row.width
		context.saveGState()
		defer { context.restoreGState() }
		guard !isCard, let picture else { return drawCard(in: row, context) }
		let size = area(room, pictures.size(picture))
		let area = CGRect(
			origin: CGPoint(x: row.minX, y: row.midY - size.height / 2), size: size)
		clip(area, context)
		let density = UITraitCollection.current.displayScale
		let image = pictures.image(picture) { [weak self] in
			(self?.area(room, $0).width ?? 0) * density
		}
		guard let image else { return fill(area, context) }
		context.interpolationQuality = .medium
		// Core Graphics draws from the bottom up.
		context.translateBy(x: 0, y: area.minY + area.maxY)
		context.scaleBy(x: 1, y: -1)
		context.draw(image, in: area)
	}

	private func drawCard(in row: CGRect, _ context: CGContext) {
		let size = size(room: row.width)
		let area = CGRect(
			x: row.minX, y: row.midY - size.height / 2, width: size.width, height: size.height)
		clip(area, context)
		fill(area, context)
		UIGraphicsPushContext(context)
		label.draw(in: area.insetBy(dx: padding, dy: 0))
		UIGraphicsPopContext()
	}

	private func clip(_ area: CGRect, _ context: CGContext) {
		let radius = min(CGFloat(page.card.radius) * scale, area.width / 2, area.height / 2)
		context.addPath(
			CGPath(roundedRect: area, cornerWidth: radius, cornerHeight: radius, transform: nil))
		context.clip()
	}

	private func fill(_ area: CGRect, _ context: CGContext) {
		context.setFillColor(UIColor(argb: page.card.background).cgColor)
		context.fill(area)
	}
}
