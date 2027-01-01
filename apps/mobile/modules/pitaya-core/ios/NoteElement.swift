import UIKit

/// What is drawn in place of the source of a marker or a rule.
final class NoteElement: NSObject {
	private let content: SpanContent
	private let page: NotePage
	private let scale: CGFloat

	init(_ content: SpanContent, page: NotePage, scale: CGFloat) {
		self.content = content
		self.page = page
		self.scale = scale
	}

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

private extension CGRect {
	/// At the start of this one, in the middle of its height.
	func start(width: CGFloat, height: CGFloat) -> CGRect {
		CGRect(x: minX, y: midY - height / 2, width: width, height: height)
	}
}

/// A paragraph that draws its elements over the text.
final class NoteParagraph: NSTextLayoutFragment {
	override var renderingSurfaceBounds: CGRect {
		guard !elements.isEmpty else { return super.renderingSurfaceBounds }
		let size = CGSize(width: roomForText, height: layoutFragmentFrame.height)
		return super.renderingSurfaceBounds.union(CGRect(origin: .zero, size: size))
	}

	override func draw(at point: CGPoint, in context: CGContext) {
		super.draw(at: point, in: context)
		for (element, row) in elements {
			element.draw(in: row.offsetBy(dx: point.x, dy: point.y), context)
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
