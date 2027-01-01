import UIKit

/// What shows in place of a part of the source.
protocol NoteEmbedLook: AnyObject {
	/// Returns whether it shows this picture, whose size is another one now.
	func forget(_ picture: PictureKey) -> Bool

	/// Whether it stands in the middle of the page.
	var isBlock: Bool { get }

	/// What it takes of a row, where `room` is the width of the text.
	func size(room: CGFloat) -> EmbedSize

	/// `row` begins where the embed does and ends with the room for text. `baseline` is where a text
	/// without any offset would stand.
	func draw(in row: CGRect, baseline: CGFloat, _ context: CGContext)
}

/// It moves under the finger when it is wider than the page.
protocol NoteSidewaysLook: NoteEmbedLook {
	func isWider(than room: CGFloat) -> Bool

	func move(by distance: CGFloat, room: CGFloat)
}

/// A diagram does not become smaller than this to fit into the page, or nobody could read it.
private let leastDiagram: CGFloat = 0.7

struct EmbedSize {
	let width: CGFloat
	/// From where a text without any offset would stand.
	let above: CGFloat
	let below: CGFloat
}

func embedLook(_ embed: NoteEmbed, _ sheet: NoteSheet) -> NoteEmbedLook {
	switch embed.content {
	case .note:
		return PictureLook(embed.label, sheet)
	case .picture(let name, let width, let height):
		return PictureLook(embed.label, sheet, .named(name), width: width, height: height)
	case .drawing(let source):
		return PictureLook(embed.label, sheet, .drawing(source), isBlock: true)
	case .diagram(let picture):
		let width = UInt32(picture.width().rounded(.up))
		return PictureLook(embed.label, sheet, .diagram(picture), width: width, isBlock: true)
	case .formula(let formula):
		return FormulaLook(formula, sheet)
	case .table(let table):
		return TableLook(table, sheet)
	}
}

private final class FormulaLook: NoteEmbedLook {
	private let formula: NoteFormula
	private let scale: CGFloat
	private let gap: CGFloat
	/// How far the text around it stands over the baseline of the row.
	private let rise: CGFloat
	private let shapes: [(path: CGPath, shape: NoteShape)]

	init(_ formula: NoteFormula, _ sheet: NoteSheet) {
		self.formula = formula
		scale = sheet.scale
		gap = formula.isBlock ? CGFloat(sheet.page.pictureGap) * scale : 0
		rise = sheet.rise(of: formula.textStyle, rowHeight: formula.rowHeight)
		shapes = formula.shapes.map { (outline($0.steps, sheet.scale), $0) }
	}

	var isBlock: Bool { formula.isBlock }

	func forget(_ picture: PictureKey) -> Bool { false }

	/// What does not fit into the room becomes smaller.
	private func shrink(_ room: CGFloat) -> CGFloat {
		min(room / (CGFloat(formula.width) * scale), 1)
	}

	func size(room: CGFloat) -> EmbedSize {
		let scale = scale * shrink(room)
		return EmbedSize(
			width: CGFloat(formula.width) * scale,
			above: CGFloat(formula.ascent) * scale + rise + gap,
			below: CGFloat(formula.descent) * scale - rise + gap)
	}

	func draw(in row: CGRect, baseline: CGFloat, _ context: CGContext) {
		let beside = isBlock ? (row.width - size(room: row.width).width) / 2 : 0
		let shrink = shrink(row.width)
		context.saveGState()
		defer { context.restoreGState() }
		context.translateBy(x: row.minX + beside, y: baseline - rise)
		context.scaleBy(x: shrink, y: shrink)
		for (path, shape) in shapes {
			context.addPath(path)
			let color = UIColor(argb: shape.color).cgColor
			if let width = shape.stroke {
				context.setStrokeColor(color)
				context.setLineWidth(CGFloat(width) * scale)
				context.strokePath()
			} else {
				context.setFillColor(color)
				context.fillPath()
			}
		}
	}
}

/// A picture, or a card with a name for an embedded note and for a picture that cannot show.
private final class PictureLook: NoteSidewaysLook {
	private let picture: PictureKey?
	let isBlock: Bool
	private let width: CGFloat?
	private let height: CGFloat?
	private let page: NotePage
	private let scale: CGFloat
	private let pictures: NotePictures
	private let label: NSAttributedString
	private let leastWidth: CGFloat
	/// How much of its left side is beyond the page.
	private var hidden: CGFloat = 0

	init(
		_ name: String, _ sheet: NoteSheet, _ picture: PictureKey? = nil, width: UInt32? = nil,
		height: UInt32? = nil, isBlock: Bool = false
	) {
		self.picture = picture
		self.isBlock = isBlock
		self.width = width.map(CGFloat.init)
		self.height = height.map(CGFloat.init)
		page = sheet.page
		scale = sheet.scale
		pictures = sheet.pictures
		if case .diagram(let drawn) = picture {
			leastWidth = drawn.size.width * leastDiagram
		} else {
			leastWidth = 0
		}
		let style = NSMutableParagraphStyle()
		style.lineBreakMode = .byTruncatingTail
		label = NSAttributedString(
			string: name,
			attributes: [
				.font: sheet.font(0), .foregroundColor: UIColor(argb: page.card.text),
				.paragraphStyle: style,
			])
	}

	func forget(_ picture: PictureKey) -> Bool { picture == self.picture }

	func isWider(than room: CGFloat) -> Bool { leastWidth > room }

	func move(by distance: CGFloat, room: CGFloat) {
		hidden = min(max(hidden - distance, 0), max(leastWidth - room, 0))
	}

	private var isCard: Bool { picture.map(pictures.isBroken) ?? true }
	private var padding: CGFloat { CGFloat(page.card.padding) * scale }
	private var gap: CGFloat { CGFloat(page.pictureGap) * scale }

	func size(room: CGFloat) -> EmbedSize {
		if isCard {
			let height = label.size().height
			let width = min(label.size().width + 2 * padding, room)
			return EmbedSize(width: width, above: height, below: 0)
		}
		let area = area(room, picture.flatMap(pictures.size))
		return EmbedSize(width: min(area.width, room), above: area.height + 2 * gap, below: 0)
	}

	private func area(_ room: CGFloat, _ size: CGSize?) -> CGSize {
		let highest = CGFloat(page.maxPictureHeight)
		let shape = size.map { $0.width / $0.height } ?? 1
		let width: CGFloat
		switch (self.width, self.height) {
		case (let wide?, let high?): width = min(wide, high * shape)
		case (let wide?, nil): width = wide
		default: width = size.map { min($0.width, highest * shape) } ?? highest / 2
		}
		let across = max(min(width, room), leastWidth)
		return CGSize(width: across, height: across / shape)
	}

	func draw(in row: CGRect, baseline: CGFloat, _ context: CGContext) {
		let room = row.width
		context.saveGState()
		defer { context.restoreGState() }
		guard !isCard, let picture else { return drawCard(in: row, context) }
		let size = area(room, pictures.size(picture))
		let area = CGRect(
			x: row.minX - hidden + (isBlock ? max(row.width - size.width, 0) / 2 : 0),
			y: row.midY - size.height / 2, width: size.width, height: size.height)
		if isWider(than: room) { context.clip(to: row) }
		clip(area, context)
		let density = UITraitCollection.current.displayScale
		let image = pictures.image(picture) { [weak self] in
			(self?.area(room, $0).width ?? 0) * density
		}
		guard let image else { return fill(area, context) }
		let whole = CGSize(
			width: CGFloat(image.width) / density, height: CGFloat(image.height) / density)
		let isAsLarge = abs(whole.width - area.width) < 1 && abs(whole.height - area.height) < 1
		let pixels = isAsLarge ? CGRect(origin: area.origin, size: whole) : area
		context.interpolationQuality = isAsLarge ? .none : .medium
		// Core Graphics draws from the bottom up.
		context.translateBy(x: 0, y: pixels.minY + pixels.maxY)
		context.scaleBy(x: 1, y: -1)
		context.draw(image, in: pixels)
	}

	private func drawCard(in row: CGRect, _ context: CGContext) {
		let size = size(room: row.width)
		let area = CGRect(
			x: row.minX, y: row.midY - size.above / 2, width: size.width, height: size.above)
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
