import UIKit

/// What is drawn in place of the source of a marker or a rule.
final class NoteElement: NSObject {
	private let content: SpanContent
	private let page: NotePage
	private let scale: CGFloat
	private let title: CalloutTitle?
	private let added: NSAttributedString?
	let embed: NoteEmbedLook?

	init(_ content: SpanContent, sheet: NoteSheet) {
		self.content = content
		page = sheet.page
		scale = sheet.scale
		if case .calloutTitle(let number) = content {
			title = CalloutTitle(sheet.title(number), sheet)
		} else {
			title = nil
		}
		if case .added(let number) = content { added = sheet.added(number) } else { added = nil }
		if case .embed(let number) = content { embed = sheet.embed(number) } else { embed = nil }
	}

	/// What a title, or the text of a plugin, takes of its row.
	var width: CGFloat { title?.width ?? added?.size().width ?? 0 }

	/// What a finger can tap. `nil` for what is no button.
	func buttonWidth(in row: CGRect) -> CGFloat? {
		if case .checkbox = content { return CGFloat(page.checkboxSize) * scale }
		if let embed { return embed.isBlock ? row.width : embed.size(room: row.width).width }
		return title?.width ?? added?.size().width
	}

	/// `row` begins where the element does and ends with the room for text. `baseline` is where a text
	/// without any offset would stand.
	func draw(in row: CGRect, baseline: CGFloat, _ context: CGContext) {
		switch content {
		case .bullet:
			let size = CGFloat(page.bulletSize) * scale
			context.setFillColor(UIColor(argb: page.bullet).cgColor)
			context.fillEllipse(in: row.start(width: size, height: size))
		case .checkbox(let isChecked):
			let size = CGFloat(page.checkboxSize) * scale
			let box = row.start(width: size, height: size)
			draw(isChecked ? page.done : page.toDo, isChecked: isChecked, in: box, context)
		case .rule:
			let line = row.start(width: row.width, height: CGFloat(max(page.ruleWidth, 0.5)))
			context.setFillColor(UIColor(argb: page.rule).cgColor)
			context.fill(line)
		case .calloutTitle:
			title?.draw(in: row, context)
		case .added:
			added?.draw(at: row.minX, middle: row.midY, context)
		case .embed:
			embed?.draw(in: row, baseline: baseline, context)
		case .text, .hidden:
			break
		}
	}

	private func draw(_ look: NoteCheckbox, isChecked: Bool, in box: CGRect, _ context: CGContext) {
		let border = CGFloat(look.borderWidth) * scale
		func path(_ inset: CGFloat) -> CGPath {
			let inside = box.insetBy(dx: inset, dy: inset)
			let radius = min(max(CGFloat(look.radius) * scale - inset, 0), inside.width / 2)
			return CGPath(
				roundedRect: inside, cornerWidth: radius, cornerHeight: radius, transform: nil)
		}
		context.addPath(path(0))
		context.setFillColor(UIColor(argb: look.fill).cgColor)
		context.fillPath()
		if border > 0 {
			context.addPath(path(border / 2))
			context.setStrokeColor(UIColor(argb: look.border).cgColor)
			context.setLineWidth(border)
			context.strokePath()
		}
		guard isChecked else { return }
		func point(_ x: CGFloat, _ y: CGFloat) -> CGPoint {
			CGPoint(x: box.minX + x * box.width, y: box.minY + y * box.height)
		}
		context.addLines(between: [point(0.28, 0.52), point(0.44, 0.68), point(0.73, 0.35)])
		context.setStrokeColor(UIColor(argb: look.mark).cgColor)
		context.setLineWidth(box.width / 10)
		context.setLineCap(.round)
		context.setLineJoin(.round)
		context.strokePath()
	}
}

/// The icon of a callout, whether it is folded, and its name when it has no title.
private struct CalloutTitle {
	private let icons: [NoteIcon]
	private let color: UIColor
	private let label: NSAttributedString?
	private let size: CGFloat
	private let gap: CGFloat

	init(_ title: NoteCalloutTitle, _ sheet: NoteSheet) {
		icons = [title.icon] + [title.fold].compactMap { $0 }
		color = UIColor(argb: title.color)
		size = CGFloat(title.iconSize) * sheet.scale
		gap = CGFloat(title.gap) * sheet.scale
		label = title.label.map { label in
			NSAttributedString(
				string: label,
				attributes: [
					.font: sheet.font(title.labelStyle),
					.foregroundColor: sheet.textColor(title.labelStyle),
				])
		}
	}

	private var labelStart: CGFloat { CGFloat(icons.count) * (size + gap) }

	var width: CGFloat { labelStart + (label.map { $0.size().width + gap } ?? 0) }

	func draw(in row: CGRect, _ context: CGContext) {
		let box = row.start(width: size, height: size)
		for (index, icon) in icons.enumerated() {
			icon.draw(in: box.offsetBy(dx: CGFloat(index) * (size + gap), dy: 0), color, context)
		}
		label?.draw(at: row.minX + labelStart, middle: row.midY, context)
	}
}

/// Copies the code of a block, after the name of its language. It is at the end of the line.
final class NoteButtonLook: NSObject {
	let button: NoteLineButton
	private let icon: NoteIcon
	private let color: UIColor
	private let size: CGFloat
	private let gap: CGFloat
	private let label: NSAttributedString

	init(_ button: NoteLineButton, page: NotePage, scale: CGFloat) {
		self.button = button
		let name: String
		switch button {
		case .copy(let language): (icon, name) = (page.copy, language)
		case .unfold: (icon, name) = (page.unfold, "")
		}
		color = UIColor(argb: page.copyColor)
		size = CGFloat(page.copySize) * scale
		gap = name.isEmpty ? 0 : size / 2
		let font = UIFont.systemFont(ofSize: CGFloat(page.copyLabelSize) * scale)
		label = NSAttributedString(
			string: name, attributes: [.font: font, .foregroundColor: color])
	}

	var width: CGFloat { label.size().width + gap + size }

	func draw(in row: CGRect, _ context: CGContext) {
		let box = CGRect(x: row.maxX - size, y: row.midY - size / 2, width: size, height: size)
		icon.draw(in: box, color, context)
		label.draw(at: row.maxX - width, middle: row.midY, context)
	}
}

private extension NoteIcon {
	func draw(in box: CGRect, _ color: UIColor, _ context: CGContext) {
		context.saveGState()
		context.translateBy(x: box.minX, y: box.minY)
		context.addPath(outline(steps, box.width))
		context.restoreGState()
		context.setStrokeColor(color.cgColor)
		context.setLineWidth(CGFloat(strokeWidth) * box.width)
		context.setLineCap(.round)
		context.setLineJoin(.round)
		context.strokePath()
	}
}

private extension NSAttributedString {
	func draw(at x: CGFloat, middle: CGFloat, _ context: CGContext) {
		UIGraphicsPushContext(context)
		draw(at: CGPoint(x: x, y: middle - size().height / 2))
		UIGraphicsPopContext()
	}
}

private extension CGRect {
	/// At the start of this one, in the middle of its height.
	func start(width: CGFloat, height: CGFloat) -> CGRect {
		CGRect(x: minX, y: midY - height / 2, width: width, height: height)
	}
}

/// A paragraph that draws its boxes behind the text, and its elements over it.
final class NoteParagraph: NSTextLayoutFragment {
	/// How far beyond a button a tap still counts for it.
	private static let reach: CGFloat = 8

	enum Hit {
		case button(NoteLineButton)
		/// Counted from where this paragraph begins.
		case character(Int)
		/// The same for what stands for a part of the source, where the cursor goes into that part.
		case embed(Int)
	}

	override var renderingSurfaceBounds: CGRect {
		guard boxes != nil || button != nil || !elements.isEmpty else { return super.renderingSurfaceBounds }
		let outset = boxes?.outset ?? 0
		return super.renderingSurfaceBounds.union(wholeLine.insetBy(dx: -outset, dy: 0))
	}

	override func draw(at point: CGPoint, in context: CGContext) {
		boxes?.draw(behind: wholeLine.offsetBy(dx: point.x, dy: point.y), context)
		for line in writtenLines { drawMarks(of: line, at: point, context) }
		super.draw(at: point, in: context)
		for (element, row, baseline, _) in elements {
			let row = row.offsetBy(dx: point.x, dy: point.y)
			element.draw(in: row, baseline: baseline + point.y, context)
		}
		button?.draw(in: firstRow.offsetBy(dx: point.x, dy: point.y), context)
	}

	/// What is under a finger. Beside the text of a row that is its end.
	func hit(_ point: CGPoint) -> Hit? {
		if let button, point.y < firstRow.maxY,
			point.x >= firstRow.maxX - button.width - Self.reach
		{
			return .button(button.button)
		}
		for (element, row, _, place) in elements where row.minY..<row.maxY ~= point.y {
			guard let width = element.buttonWidth(in: row) else { continue }
			let area = (row.minX - Self.reach)...(row.minX + width + Self.reach)
			guard area ~= point.x else { continue }
			guard let embed = element.embed else { return .character(place) }
			guard let table = embed as? TableLook else { return .embed(place) }
			// The element is on the last character of the first line.
			return .embed(place + 1 + table.character(in: row, at: point))
		}
		let line = textLineFragments.last { $0.typographicBounds.minY <= point.y }
		guard let line, line.characterRange.length > 0 else { return nil }
		let bounds = line.typographicBounds
		let last = line.characterRange.upperBound
		if point.x >= bounds.maxX {
			let endsInBreak = line.attributedString.string.utf16.last == 0x0a
			let isLast = last == line.attributedString.length
			return .character(isLast && !endsInBreak ? last : last - 1)
		}
		let inside = CGPoint(x: point.x - bounds.minX, y: point.y - bounds.minY)
		return .character(line.characterIndex(for: inside))
	}

	/// What is under a finger and wider than its room.
	func wideLook(at point: CGPoint) -> (look: NoteSidewaysLook, room: CGFloat)? {
		for (element, row, _, _) in elements where row.minY..<row.maxY ~= point.y && point.x >= row.minX {
			guard let look = element.embed as? NoteSidewaysLook, look.isWider(than: row.width)
			else { continue }
			return (look, row.width)
		}
		return nil
	}

	/// The first row of text, as wide as the page.
	private var firstRow: CGRect {
		let bounds = textLineFragments.first?.typographicBounds ?? .zero
		return CGRect(x: wholeLine.minX, y: bounds.minY, width: wholeLine.width, height: bounds.height)
	}

	/// As wide as the page, from where this paragraph begins.
	private var wholeLine: CGRect {
		CGRect(
			x: -layoutFragmentFrame.minX, y: 0, width: roomForText,
			height: layoutFragmentFrame.height)
	}

	private var boxes: NoteBoxes? { ofLine(.noteBoxes) as? NoteBoxes }

	private var button: NoteButtonLook? { ofLine(.noteButton) as? NoteButtonLook }

	private func ofLine(_ key: NSAttributedString.Key) -> Any? {
		guard let text = textLineFragments.first?.attributedString, text.length > 0 else { return nil }
		return text.attribute(key, at: 0, effectiveRange: nil)
	}

	/// After the last line break comes a row without any text, whose range says nothing.
	private var writtenLines: [NSTextLineFragment] {
		textLineFragments.filter { $0.characterRange.length > 0 }
	}

	private func drawMarks(
		of line: NSTextLineFragment, at point: CGPoint, _ context: CGContext
	) {
		let origin = CGPoint(
			x: point.x + line.typographicBounds.minX,
			y: point.y + line.typographicBounds.minY + line.glyphOrigin.y)
		let text = line.attributedString
		text.enumerateAttribute(.noteMark, in: line.characterRange) { value, range, _ in
			guard let mark = value as? NoteMark else { return }
			let start = line.locationForCharacter(at: range.location).x
			let end = line.locationForCharacter(at: range.upperBound).x
			mark.draw(from: CGPoint(x: origin.x + start, y: origin.y), to: origin.x + end, context)
		}
	}

	private var roomForText: CGFloat {
		textLayoutManager?.textContainer?.size.width ?? layoutFragmentFrame.width
	}

	/// Each with its room, the baseline of its row, and the character that it is on.
	private var elements: [(NoteElement, CGRect, CGFloat, Int)] {
		writtenLines.flatMap { line in
			var found: [(NoteElement, CGRect, CGFloat, Int)] = []
			let text = line.attributedString
			text.enumerateAttribute(.noteElement, in: line.characterRange) { value, range, _ in
				guard let element = value as? NoteElement else { return }
				let bounds = line.typographicBounds
				let start = bounds.minX + line.locationForCharacter(at: range.location).x
				let width = roomForText - layoutFragmentFrame.minX - start
				let row = CGRect(x: start, y: bounds.minY, width: width, height: bounds.height)
				found.append((element, row, bounds.minY + line.glyphOrigin.y, range.location))
			}
			return found
		}
	}
}
