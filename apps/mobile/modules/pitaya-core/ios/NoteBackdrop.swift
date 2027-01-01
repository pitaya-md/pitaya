import UIKit

/// What is behind the text of a line.
final class NoteBoxes: NSObject {
	private let boxes: [NoteBox]
	private let scale: CGFloat

	init(_ boxes: [NoteBox], scale: CGFloat) {
		self.boxes = boxes
		self.scale = scale
	}

	/// How far the boxes go beyond the text of the page.
	var outset: CGFloat { CGFloat(boxes.map(\.beyond).max() ?? 0) * scale }

	/// `line` is as wide as the page.
	func draw(behind line: CGRect, _ context: CGContext) {
		for box in boxes {
			let left = CGFloat(box.left) * scale
			let above = CGFloat(box.above) * scale
			let area = CGRect(
				x: line.minX + left, y: line.minY + above,
				width: line.width - left + CGFloat(box.beyond) * scale,
				height: line.height - above - CGFloat(box.below) * scale)
			draw(box, in: area.onPixels, context)
		}
	}

	private func draw(_ box: NoteBox, in area: CGRect, _ context: CGContext) {
		let shape = path(area, box.corners, inset: 0)
		if let color = box.background {
			context.addPath(shape)
			context.setFillColor(UIColor(argb: color).cgColor)
			context.fillPath()
		}
		if let bar = box.bar {
			context.saveGState()
			context.addPath(shape)
			context.clip()
			context.setFillColor(UIColor(argb: bar.color).cgColor)
			context.fill(CGRect(origin: area.origin, size: CGSize(width: stroke(bar.width), height: area.height)))
			context.restoreGState()
		}
		if let border = box.border {
			let insets = UIEdgeInsets(
				top: stroke(border.top), left: stroke(border.left), bottom: stroke(border.bottom),
				right: stroke(border.right))
			let widest = max(insets.top, insets.left, insets.bottom, insets.right)
			context.addPath(shape)
			context.addPath(path(area.inset(by: insets), box.corners, inset: widest))
			context.setFillColor(UIColor(argb: border.color).cgColor)
			context.fillPath(using: .evenOdd)
		}
	}

	private func stroke(_ width: Float) -> CGFloat { width > 0 ? max(CGFloat(width), 0.5) : 0 }

	private func path(_ area: CGRect, _ corners: NoteCorners, inset: CGFloat) -> CGPath {
		func radius(_ corner: Float) -> CGFloat {
			min(max(CGFloat(corner) * scale - inset, 0), area.width / 2, area.height / 2)
		}
		let path = CGMutablePath()
		let points = [
			(CGPoint(x: area.maxX, y: area.minY), CGPoint(x: area.maxX, y: area.maxY), corners.topRight),
			(CGPoint(x: area.maxX, y: area.maxY), CGPoint(x: area.minX, y: area.maxY), corners.bottomRight),
			(CGPoint(x: area.minX, y: area.maxY), CGPoint(x: area.minX, y: area.minY), corners.bottomLeft),
			(CGPoint(x: area.minX, y: area.minY), CGPoint(x: area.maxX, y: area.minY), corners.topLeft),
		]
		path.move(to: CGPoint(x: area.midX, y: area.minY))
		for (corner, next, size) in points {
			path.addArc(tangent1End: corner, tangent2End: next, radius: radius(size))
		}
		path.closeSubpath()
		return path
	}
}

/// What is behind a stretch of text. Equal ones next to each other are drawn as one.
final class NoteMark: NSObject {
	private let color: UInt32
	private let border: UInt32?
	private let radius: CGFloat
	private let outset: CGFloat
	private let ascent: CGFloat
	private let descent: CGFloat

	init?(_ style: NoteTextStyle, font: UIFont, scale: CGFloat) {
		guard let color = style.background else { return nil }
		self.color = color
		border = style.border
		radius = CGFloat(style.cornerRadius) * scale
		outset = CGFloat(style.outset) * scale
		ascent = font.ascender + CGFloat(style.rise) * scale
		descent = font.descender + CGFloat(style.rise) * scale
	}

	override func isEqual(_ object: Any?) -> Bool {
		guard let other = object as? NoteMark else { return false }
		return color == other.color && border == other.border && radius == other.radius
			&& outset == other.outset && ascent == other.ascent && descent == other.descent
	}

	override var hash: Int { Int(color) }

	func draw(from start: CGPoint, to end: CGFloat, _ context: CGContext) {
		let area = CGRect(
			x: min(start.x, end) - outset, y: start.y - ascent,
			width: abs(end - start.x) + 2 * outset, height: ascent - descent)
		func shape(_ area: CGRect) -> CGPath {
			let corner = min(radius, area.width / 2, area.height / 2)
			return CGPath(roundedRect: area, cornerWidth: corner, cornerHeight: corner, transform: nil)
		}
		context.addPath(shape(area))
		context.setFillColor(UIColor(argb: color).cgColor)
		context.fillPath()
		if let border {
			context.addPath(shape(area.insetBy(dx: 0.5, dy: 0.5)))
			context.setStrokeColor(UIColor(argb: border).cgColor)
			context.setLineWidth(1)
			context.strokePath()
		}
	}
}

private extension CGRect {
	/// Lines that follow each other would leave a seam where they share a pixel.
	var onPixels: CGRect {
		let scale = UITraitCollection.current.displayScale
		func rounded(_ length: CGFloat) -> CGFloat { (length * scale).rounded() / scale }
		let (left, top) = (rounded(minX), rounded(minY))
		return CGRect(x: left, y: top, width: rounded(maxX) - left, height: rounded(maxY) - top)
	}
}
