import UIKit

/// What is drawn in place of the source of a marker or a rule.
final class NoteElement: NSObject {
	private let content: SpanContent
	private let page: NotePage
	private let scale: CGFloat
	private let title: CalloutTitle?

	init(_ content: SpanContent, sheet: NoteSheet) {
		self.content = content
		page = sheet.page
		scale = sheet.scale
		if case .calloutTitle(let number) = content {
			title = CalloutTitle(sheet.title(number), sheet)
		} else {
			title = nil
		}
	}

	/// What a title takes of its row.
	var width: CGFloat { title?.width ?? 0 }

	/// `row` begins where the element does and ends with the room for text.
	func draw(in row: CGRect, _ context: CGContext) {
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

/// The icon of a callout, and its name when it has no title.
private struct CalloutTitle {
	private let title: NoteCalloutTitle
	private let label: NSAttributedString?
	private let size: CGFloat
	private let gap: CGFloat

	init(_ title: NoteCalloutTitle, _ sheet: NoteSheet) {
		self.title = title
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

	var width: CGFloat { size + gap + (label.map { $0.size().width + gap } ?? 0) }

	func draw(in row: CGRect, _ context: CGContext) {
		let box = row.start(width: size, height: size)
		func point(_ x: Float, _ y: Float) -> CGPoint {
			CGPoint(x: box.minX + CGFloat(x) * size, y: box.minY + CGFloat(y) * size)
		}
		for step in title.icon.steps {
			switch step {
			case .move(let x, let y): context.move(to: point(x, y))
			case .line(let x, let y): context.addLine(to: point(x, y))
			case .curve(let x1, let y1, let x2, let y2, let x, let y):
				context.addCurve(to: point(x, y), control1: point(x1, y1), control2: point(x2, y2))
			case .close: context.closePath()
			}
		}
		context.setStrokeColor(UIColor(argb: title.color).cgColor)
		context.setLineWidth(CGFloat(title.icon.strokeWidth) * size)
		context.setLineCap(.round)
		context.setLineJoin(.round)
		context.strokePath()
		guard let label else { return }
		UIGraphicsPushContext(context)
		let height = label.size().height
		label.draw(at: CGPoint(x: box.maxX + gap, y: row.midY - height / 2))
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
	override var renderingSurfaceBounds: CGRect {
		guard boxes != nil || !elements.isEmpty else { return super.renderingSurfaceBounds }
		let outset = boxes?.outset ?? 0
		return super.renderingSurfaceBounds.union(wholeLine.insetBy(dx: -outset, dy: 0))
	}

	override func draw(at point: CGPoint, in context: CGContext) {
		boxes?.draw(behind: wholeLine.offsetBy(dx: point.x, dy: point.y), context)
		for line in textLineFragments { drawMarks(of: line, at: point, context) }
		super.draw(at: point, in: context)
		for (element, row) in elements {
			element.draw(in: row.offsetBy(dx: point.x, dy: point.y), context)
		}
	}

	/// As wide as the page, from where this paragraph begins.
	private var wholeLine: CGRect {
		CGRect(
			x: -layoutFragmentFrame.minX, y: 0, width: roomForText,
			height: layoutFragmentFrame.height)
	}

	private var boxes: NoteBoxes? {
		guard let text = textLineFragments.first?.attributedString, text.length > 0 else { return nil }
		return text.attribute(.noteBoxes, at: 0, effectiveRange: nil) as? NoteBoxes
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

	private var elements: [(NoteElement, CGRect)] {
		textLineFragments.flatMap { line in
			var found: [(NoteElement, CGRect)] = []
			let text = line.attributedString
			text.enumerateAttribute(.noteElement, in: line.characterRange) { value, range, _ in
				guard let element = value as? NoteElement else { return }
				let bounds = line.typographicBounds
				let start = bounds.minX + line.locationForCharacter(at: range.location).x
				let width = roomForText - layoutFragmentFrame.minX - start
				let row = CGRect(x: start, y: bounds.minY, width: width, height: bounds.height)
				found.append((element, row))
			}
			return found
		}
	}
}
