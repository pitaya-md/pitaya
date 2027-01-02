import UIKit

/// The styles of a look as attributes of text, with the font size of the system.
final class NoteSheet {
	let look: NoteLook
	let page: NotePage
	let pictures: NotePictures
	let scale = UIFontMetrics(forTextStyle: .body).scaledValue(for: 1000) / 1000
	private var texts: [NoteTextStyle] = []
	private var lines: [NoteLineStyle] = []
	private var fonts: [UInt32: UIFont] = [:]
	private var paragraphs: [UInt32: NSParagraphStyle] = [:]
	private var boxes: [UInt32: NoteBoxes] = [:]
	private var buttons: [UInt32: NoteButtonLook] = [:]
	private var titles: [NoteCalloutTitle] = []
	private var added: [NoteAddedText] = []
	private var embeds: [NoteEmbedLook] = []
	private var known: [Look: [NSAttributedString.Key: Any]] = [:]
	private var nextLook = 0

	/// The room for text between both margins.
	var textWidth: CGFloat = 0 {
		didSet { if textWidth != oldValue { forgetEmbeds { _ in true } } }
	}

	/// What decides the attributes of a stretch of text.
	struct Look: Hashable {
		let style: UInt32
		let content: SpanContent
		let line: UInt32
		/// An element takes its room after its last character.
		let isEnd: Bool
		/// The width of the cell of a table. `nil` for that of the page.
		let room: CGFloat?
	}

	init(look: NoteLook, pictures: NotePictures) {
		self.look = look
		self.pictures = pictures
		page = look.page()
	}

	/// Gives a part of a text its looks. `room` is the width of the cell of a table.
	func apply(_ patch: NotePatch, to text: NSMutableAttributedString, room: CGFloat? = nil) {
		var lines = patch.lines[...]
		var start = Int(patch.start)
		for span in patch.spans {
			let end = start + Int(span.length)
			while start < end {
				while let first = lines.first, first.range.upperBound <= start { lines.removeFirst() }
				let next = lines.first.flatMap { $0.range.location < end ? $0 : nil }
				let isInside = next.map { $0.range.location <= start } ?? false
				let edge = isInside ? next?.range.upperBound : next?.range.location
				var until = min(end, edge ?? end)
				let isElement = span.content != .text && span.content != .hidden
				if isElement, until == end, end - start > 1 { until -= 1 }
				let look = Look(
					style: span.content == .text ? span.style : 0, content: span.content,
					line: isInside ? next?.style ?? 0 : 0, isEnd: isElement && until == end, room: room)
				paint(NSRange(location: start, length: until - start), of: text, as: look)
				start = until
			}
		}
	}

	/// The text view lays out again whatever is painted, so what already looks right stays as it is.
	private func paint(
		_ range: NSRange, of text: NSMutableAttributedString, as look: Look
	) {
		let attributes = attributes(look)
		var same = NSRange()
		let shown = text.attribute(
			.noteLook, at: range.location, longestEffectiveRange: &same, in: range) as? Int
		if shown == attributes[.noteLook] as? Int, same == range { return }
		text.setAttributes(attributes, range: range)
	}

	/// Of text without any formatting.
	var plain: [NSAttributedString.Key: Any] {
		attributes(Look(style: 0, content: .text, line: 0, isEnd: false, room: nil))
	}

	private func attributes(_ look: Look) -> [NSAttributedString.Key: Any] {
		if let attributes = known[look] { return attributes }
		let line = lineStyle(look.line)
		nextLook += 1
		var attributes: [NSAttributedString.Key: Any] = [
			.noteLook: nextLook, .paragraphStyle: paragraph(look.line),
		]
		if look.content == .text {
			let style = textStyle(look.style)
			let font = font(look.style)
			attributes[.font] = font
			attributes[.foregroundColor] = UIColor(argb: style.color)
			attributes[.noteMark] = NoteMark(style, font: font, scale: scale)
			attributes[.baselineOffset] =
				rise(of: look.style, rowHeight: line.rowHeight) + CGFloat(style.rise) * scale
			add(style.underline, as: .underlineStyle, .underlineColor, to: &attributes)
			add(style.strikethrough, as: .strikethroughStyle, .strikethroughColor, to: &attributes)
		} else {
			attributes[.font] = UIFont.systemFont(ofSize: 0.1)
			attributes[.foregroundColor] = UIColor.clear
			if case .embed(let number) = look.content {
				let size = embed(number).size(room: (look.room ?? textWidth) - CGFloat(line.indent) * scale)
				if look.isEnd { attributes[.kern] = size.width }
				attributes[.baselineOffset] = look.isEnd ? size.above : -size.below
			}
			if look.content != .hidden, look.isEnd {
				let element = NoteElement(look.content, sheet: self)
				attributes[.noteElement] = element
				switch look.content {
				case .bullet, .checkbox:
					attributes[.kern] = CGFloat(line.indent - line.firstIndent) * scale
				case .calloutTitle, .added:
					attributes[.kern] = element.width
				case .text, .hidden, .rule, .embed:
					break
				}
			}
		}
		attributes[.noteBoxes] = boxes(look.line)
		attributes[.noteButton] = button(look.line)
		known[look] = attributes
		return attributes
	}

	/// How far a text stands over the baseline of its row, to be in the middle of it.
	func rise(of style: UInt32, rowHeight: Float) -> CGFloat {
		(CGFloat(rowHeight) * scale - font(style).lineHeight) / 2
	}

	func font(_ number: UInt32) -> UIFont {
		if let font = fonts[number] { return font }
		let font = textStyle(number).font(scale: scale)
		fonts[number] = font
		return font
	}

	func title(_ number: UInt32) -> NoteCalloutTitle {
		if number >= titles.count { titles += look.calloutTitles(first: UInt32(titles.count)) }
		return titles[Int(number)]
	}

	/// The text of a plugin, in one row.
	func added(_ number: UInt32) -> NSAttributedString {
		if number >= added.count { added += look.addedTexts(first: UInt32(added.count)) }
		let text = NSMutableAttributedString()
		for run in added[Int(number)].runs {
			let style = textStyle(run.style)
			var attributes: [NSAttributedString.Key: Any] = [
				.font: font(run.style), .foregroundColor: UIColor(argb: style.color),
			]
			if let background = style.background { attributes[.backgroundColor] = UIColor(argb: background) }
			add(style.underline, as: .underlineStyle, .underlineColor, to: &attributes)
			add(style.strikethrough, as: .strikethroughStyle, .strikethroughColor, to: &attributes)
			text.append(NSAttributedString(string: run.text, attributes: attributes))
		}
		return text
	}

	func embed(_ number: UInt32) -> NoteEmbedLook {
		if number >= embeds.count {
			embeds += look.embeds(first: UInt32(embeds.count)).map { embedLook($0, self) }
		}
		return embeds[Int(number)]
	}

	/// The next attributes of these embeds count as others, because their size or picture changed.
	func forgetEmbeds(where isGone: (NoteEmbedLook) -> Bool) {
		for look in known.keys {
			if case .embed(let number) = look.content, isGone(embed(number)) { known[look] = nil }
		}
	}

	func textColor(_ number: UInt32) -> UIColor { UIColor(argb: textStyle(number).color) }

	private func boxes(_ number: UInt32) -> NoteBoxes? {
		if let boxes = boxes[number] { return boxes }
		let line = lineStyle(number)
		guard !line.boxes.isEmpty else { return nil }
		let boxes = NoteBoxes(line.boxes, scale: scale)
		self.boxes[number] = boxes
		return boxes
	}

	private func button(_ number: UInt32) -> NoteButtonLook? {
		if let button = buttons[number] { return button }
		guard let button = lineStyle(number).button else { return nil }
		let look = NoteButtonLook(button, page: page, scale: scale)
		buttons[number] = look
		return look
	}

	private func add(
		_ stroke: NoteStroke?, as style: NSAttributedString.Key, _ color: NSAttributedString.Key,
		to attributes: inout [NSAttributedString.Key: Any]
	) {
		guard let stroke else { return }
		attributes[style] = NSUnderlineStyle.single.rawValue
		attributes[color] = UIColor(argb: stroke.color)
	}

	private func textStyle(_ number: UInt32) -> NoteTextStyle {
		if number >= texts.count { texts += look.textStyles(first: UInt32(texts.count)) }
		return texts[Int(number)]
	}

	func rowHeight(_ line: UInt32) -> CGFloat { CGFloat(lineStyle(line).rowHeight) * scale }

	private func lineStyle(_ number: UInt32) -> NoteLineStyle {
		if number >= lines.count { lines += look.lineStyles(first: UInt32(lines.count)) }
		return lines[Int(number)]
	}

	func paragraph(_ number: UInt32) -> NSParagraphStyle {
		if let paragraph = paragraphs[number] { return paragraph }
		let line = lineStyle(number)
		let paragraph = NSMutableParagraphStyle()
		// Zero would mean that the font decides.
		let height = max(CGFloat(line.rowHeight) * scale, 0.01)
		paragraph.minimumLineHeight = height
		if !line.hasEmbeds { paragraph.maximumLineHeight = height }
		paragraph.paragraphSpacingBefore = CGFloat(line.spaceAbove) * scale
		paragraph.paragraphSpacing = CGFloat(line.spaceBelow) * scale
		paragraph.firstLineHeadIndent = CGFloat(line.firstIndent) * scale
		paragraph.headIndent = CGFloat(line.indent) * scale
		paragraphs[number] = paragraph
		return paragraph
	}
}

private extension NoteLines {
	var range: NSRange { NSRange(location: Int(start), length: Int(length)) }
}

extension NSAttributedString.Key {
	/// Equal numbers of one sheet look the same.
	static let noteLook = Self("pitaya.look")
	static let noteElement = Self("pitaya.element")
	static let noteMark = Self("pitaya.mark")
	static let noteBoxes = Self("pitaya.boxes")
	static let noteButton = Self("pitaya.button")
}

extension UIColor {
	convenience init(argb: UInt32) {
		func part(_ shift: UInt32) -> CGFloat { CGFloat((argb >> shift) & 0xff) / 255 }
		self.init(red: part(16), green: part(8), blue: part(0), alpha: part(24))
	}
}

private extension NoteTextStyle {
	func font(scale: CGFloat) -> UIFont {
		let (size, weight) = (CGFloat(size) * scale, UIFont.Weight(css: weight))
		let fonts = families.lazy.compactMap { Self.font($0, size: size, weight: weight) }
		let font = fonts.first ?? .systemFont(ofSize: size, weight: weight)
		guard isItalic else { return font }
		let traits = font.fontDescriptor.symbolicTraits.union(.traitItalic)
		let italic = font.fontDescriptor.withSymbolicTraits(traits)
		return italic.map { UIFont(descriptor: $0, size: size) } ?? font
	}

	private static func font(_ family: String, size: CGFloat, weight: UIFont.Weight) -> UIFont? {
		let system = UIFont.systemFont(ofSize: size, weight: weight)
		switch family.lowercased() {
		case "system-ui", "-apple-system", "blinkmacsystemfont", "ui-sans-serif", "sans-serif":
			return system
		case "ui-monospace", "monospace":
			return .monospacedSystemFont(ofSize: size, weight: weight)
		case "ui-serif", "serif":
			return system.fontDescriptor.withDesign(.serif).map { UIFont(descriptor: $0, size: size) }
		default:
			guard !UIFont.fontNames(forFamilyName: family).isEmpty else { return nil }
			let traits = [UIFontDescriptor.TraitKey.weight: weight]
			let named = UIFontDescriptor(fontAttributes: [.family: family, .traits: traits])
			return UIFont(descriptor: named, size: size)
		}
	}
}

private extension UIFont.Weight {
	init(css weight: Float) {
		self =
			switch weight {
			case ..<150: .ultraLight
			case ..<250: .thin
			case ..<350: .light
			case ..<450: .regular
			case ..<550: .medium
			case ..<650: .semibold
			case ..<750: .bold
			case ..<850: .heavy
			default: .black
			}
	}
}

func outline(_ steps: [IconStep], _ scale: CGFloat) -> CGPath {
	func point(_ x: Float, _ y: Float) -> CGPoint {
		CGPoint(x: CGFloat(x) * scale, y: CGFloat(y) * scale)
	}
	let path = CGMutablePath()
	for step in steps {
		switch step {
		case .move(let x, let y): path.move(to: point(x, y))
		case .line(let x, let y): path.addLine(to: point(x, y))
		case .curve(let x1, let y1, let x2, let y2, let x, let y):
			path.addCurve(to: point(x, y), control1: point(x1, y1), control2: point(x2, y2))
		case .close: path.closeSubpath()
		}
	}
	return path
}
