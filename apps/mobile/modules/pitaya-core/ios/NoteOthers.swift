import UIKit

private let selectionAlpha: CGFloat = 0.25
private let caretWidth: CGFloat = 2
private let nameHeight: CGFloat = 14
private let nameMargin: CGFloat = 4
private let nameFont = UIFont.systemFont(ofSize: 10)

/// Draws where the others are in a note, as on the desktop.
@MainActor
final class NoteOthers {
	/// Lies over the text.
	let layer = CALayer()

	/// `shown` is the part of the text that the screen has, because the system would lay out all the
	/// text before a place that is further.
	func draw(_ people: [LivePerson], in view: UITextView, shown: NSRange) {
		CATransaction.begin()
		CATransaction.setDisableActions(true)
		layer.sublayers = people.flatMap { layers(for: $0, in: view, shown: shown) }
		CATransaction.commit()
	}

	private func layers(for person: LivePerson, in view: UITextView, shown: NSRange) -> [CALayer] {
		let color = UIColor(argb: person.color | 0xFF00_0000)
		let (anchor, head) = (Int(person.anchor), Int(person.head))
		var layers: [CALayer] = []
		let start = max(min(anchor, head), shown.location)
		let end = min(max(anchor, head), shown.location + shown.length)
		if start < end, let from = view.position(from: view.beginningOfDocument, offset: start),
			let to = view.position(from: view.beginningOfDocument, offset: end),
			let range = view.textRange(from: from, to: to)
		{
			layers += view.selectionRects(for: range).map { part in
				box(part.rect, color.withAlphaComponent(selectionAlpha))
			}
		}
		guard shown.location...(shown.location + shown.length) ~= head,
			let place = view.position(from: view.beginningOfDocument, offset: head)
		else { return layers }
		let caret = view.caretRect(for: place)
		let bar = CGRect(
			x: caret.midX - caretWidth / 2, y: caret.minY, width: caretWidth, height: caret.height)
		layers.append(box(bar, color))
		if person.isNamed { layers.append(label(person.name, at: bar, color, in: view)) }
		return layers
	}

	private func box(_ frame: CGRect, _ color: UIColor) -> CALayer {
		let box = CALayer()
		box.frame = frame
		box.backgroundColor = color.cgColor
		return box
	}

	private func label(
		_ name: String, at caret: CGRect, _ color: UIColor, in view: UITextView
	) -> CALayer {
		let text = NSAttributedString(
			string: name, attributes: [.font: nameFont, .foregroundColor: UIColor.white])
		let size = text.size()
		let width = ceil(size.width) + 2 * nameMargin
		let x = max(0, min(caret.minX, view.bounds.width - width))
		let hasRoom = caret.minY >= nameHeight
		let y = hasRoom ? caret.minY - nameHeight : caret.maxY
		let label = box(CGRect(x: x, y: y, width: width, height: nameHeight), color)
		label.cornerRadius = 3
		let words = CATextLayer()
		words.contentsScale = view.traitCollection.displayScale
		words.string = text
		words.frame = CGRect(
			x: nameMargin, y: (nameHeight - size.height) / 2, width: ceil(size.width),
			height: size.height)
		label.addSublayer(words)
		return label
	}
}
