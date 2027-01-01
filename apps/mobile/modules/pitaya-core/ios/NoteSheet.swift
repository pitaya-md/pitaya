import UIKit

/// The styles of a look as attributes of text, with the font size of the system.
final class NoteSheet {
	let look: NoteLook
	let page: NotePage
	let scale = UIFontMetrics(forTextStyle: .body).scaledValue(for: 1000) / 1000
	private var texts: [NoteTextStyle] = []
	private var lines: [NoteLineStyle] = []
	private var fonts: [UInt32: UIFont] = [:]
	private var paragraphs: [UInt32: NSParagraphStyle] = [:]
	private var known: [Look: [NSAttributedString.Key: Any]] = [:]

	/// What decides the attributes of a stretch of text.
	struct Look: Hashable {
		let style: UInt32
		let content: SpanContent
		let line: UInt32
		/// An element takes its room after its last character.
		let isEnd: Bool
	}

	init(look: NoteLook) {
		self.look = look
		page = look.page()
	}

	func attributes(_ look: Look) -> [NSAttributedString.Key: Any] {
		if let attributes = known[look] { return attributes }
		let line = lineStyle(look.line)
		var attributes: [NSAttributedString.Key: Any] = [
			.noteLook: known.count, .paragraphStyle: paragraph(look.line),
		]
		if look.content == .text {
			let style = textStyle(look.style)
			let font = font(look.style)
			let above = (CGFloat(line.rowHeight) * scale - font.lineHeight) / 2
			attributes[.font] = font
			attributes[.foregroundColor] = UIColor(argb: style.color)
			attributes[.backgroundColor] = style.background.map(UIColor.init(argb:))
			attributes[.baselineOffset] = above + CGFloat(style.rise) * scale
			add(style.underline, as: .underlineStyle, .underlineColor, to: &attributes)
			add(style.strikethrough, as: .strikethroughStyle, .strikethroughColor, to: &attributes)
		} else {
			attributes[.font] = UIFont.systemFont(ofSize: 0.1)
			attributes[.foregroundColor] = UIColor.clear
			if look.content != .hidden, look.isEnd {
				attributes[.noteElement] = NoteElement(look.content, page: page, scale: scale)
				if look.content != .rule {
					attributes[.kern] = CGFloat(line.indent - line.firstIndent) * scale
				}
			}
		}
		known[look] = attributes
		return attributes
	}

	func font(_ number: UInt32) -> UIFont {
		if let font = fonts[number] { return font }
		let font = textStyle(number).font(scale: scale)
		fonts[number] = font
		return font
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

	private func lineStyle(_ number: UInt32) -> NoteLineStyle {
		if number >= lines.count { lines += look.lineStyles(first: UInt32(lines.count)) }
		return lines[Int(number)]
	}

	private func paragraph(_ number: UInt32) -> NSParagraphStyle {
		if let paragraph = paragraphs[number] { return paragraph }
		let line = lineStyle(number)
		let paragraph = NSMutableParagraphStyle()
		// Zero would mean that the font decides.
		let height = max(CGFloat(line.rowHeight) * scale, 0.01)
		paragraph.minimumLineHeight = height
		paragraph.maximumLineHeight = height
		paragraph.paragraphSpacingBefore = CGFloat(line.spaceAbove) * scale
		paragraph.paragraphSpacing = CGFloat(line.spaceBelow) * scale
		paragraph.firstLineHeadIndent = CGFloat(line.firstIndent) * scale
		paragraph.headIndent = CGFloat(line.indent) * scale
		paragraph.tailIndent = -CGFloat(line.trailingIndent) * scale
		paragraphs[number] = paragraph
		return paragraph
	}
}

extension NSAttributedString.Key {
	/// Equal numbers of one sheet look the same.
	static let noteLook = Self("pitaya.look")
	static let noteElement = Self("pitaya.element")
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
