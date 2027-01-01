import UIKit

/// A table, which moves sideways under the finger when it is wider than the page.
final class TableLook: NoteEmbedLook {
	private struct Row {
		let frame: CGRect
		let cells: [CellText]
	}

	private struct Laid {
		let room: CGFloat
		let columns: [CGFloat]
		let rows: [Row]

		var width: CGFloat { columns.reduce(0, +) }
		var height: CGFloat { rows.last?.frame.maxY ?? 0 }
	}

	let isBlock = false
	private let table: NoteTable
	private unowned let sheet: NoteSheet
	private let look: NoteTableLook
	private let padding: UIEdgeInsets
	private let gap: CGFloat
	private var laid: Laid?
	private var hidden: CGFloat = 0

	init(_ table: NoteTable, _ sheet: NoteSheet) {
		self.table = table
		self.sheet = sheet
		look = sheet.page.table
		gap = CGFloat(sheet.page.pictureGap) * sheet.scale
		padding = UIEdgeInsets(
			top: CGFloat(look.paddingTop) * sheet.scale, left: CGFloat(look.paddingLeft) * sheet.scale,
			bottom: CGFloat(look.paddingBottom) * sheet.scale,
			right: CGFloat(look.paddingRight) * sheet.scale)
	}

	func forget(_ picture: PictureKey) -> Bool {
		let spans = table.rows.flatMap(\.cells).flatMap(\.spans)
		let hasIt = spans.contains { span in
			guard case .embed(let number) = span.content else { return false }
			return sheet.embed(number).forget(picture)
		}
		if hasIt { laid = nil }
		return hasIt
	}

	func size(room: CGFloat) -> EmbedSize {
		let laid = laid(room)
		return EmbedSize(width: min(laid.width, room), above: laid.height + 2 * gap, below: 0)
	}

	func isWider(than room: CGFloat) -> Bool { laid(room).width > room }

	func move(by distance: CGFloat, room: CGFloat) {
		hidden = min(max(hidden - distance, 0), max(laid(room).width - room, 0))
	}

	private func laid(_ room: CGFloat) -> Laid {
		if let laid, laid.room == room { return laid }
		let new = layOut(room)
		laid = new
		hidden = min(hidden, max(new.width - room, 0))
		return new
	}

	private func layOut(_ room: CGFloat) -> Laid {
		let sides = padding.left + padding.right
		var wanted = table.columns.map { _ in CGFloat(look.minColumn) * sheet.scale }
		for row in table.rows {
			for (column, cell) in row.cells.enumerated() {
				let text = CellText(cell, .start, sheet, room: sheet.textWidth, width: 0)
				wanted[column] = max(wanted[column], text.size.width.rounded(.up) + 1 + sides)
			}
		}
		let columns = tableColumns(
			wanted: wanted.map(Float.init), least: look.shrunkColumn * Float(sheet.scale), room: Float(room)
		).map(CGFloat.init)
		var top: CGFloat = 0
		let rows = table.rows.map { row in
			let cells = row.cells.enumerated().map { column, cell in
				let width = max(columns[column] - sides, 1)
				return CellText(cell, table.columns[column], sheet, room: width, width: width)
			}
			let least = row.cells.map { sheet.rowHeight($0.line) }.max() ?? sheet.rowHeight(0)
			let height = max(cells.map(\.size.height).max() ?? 0, least) + padding.top + padding.bottom
			defer { top += height }
			return Row(frame: CGRect(x: 0, y: top, width: room, height: height), cells: cells)
		}
		return Laid(room: room, columns: columns, rows: rows)
	}

	private func origin(in row: CGRect, _ laid: Laid) -> CGPoint {
		CGPoint(x: row.minX, y: row.midY - laid.height / 2)
	}

	func draw(in row: CGRect, baseline: CGFloat, _ context: CGContext) {
		let laid = laid(row.width)
		let origin = origin(in: row, laid)
		let width = min(laid.width, row.width)
		context.saveGState()
		defer { context.restoreGState() }
		context.translateBy(x: origin.x, y: origin.y)
		context.clip(to: CGRect(x: 0, y: 0, width: width, height: laid.height))
		let shown = context.boundingBoxOfClipPath
		for (index, row) in laid.rows.enumerated() where row.frame.intersects(shown) {
			drawBehind(row, width, isHeader: index == 0, isLast: index == laid.rows.count - 1, context)
			var x = padding.left - hidden
			for (cell, column) in zip(row.cells, laid.columns) {
				cell.draw(at: CGPoint(x: x, y: row.frame.minY + padding.top), context)
				x += column
			}
		}
	}

	private func drawBehind(
		_ row: Row, _ width: CGFloat, isHeader: Bool, isLast: Bool, _ context: CGContext
	) {
		if let background = isHeader ? look.header : look.row {
			context.setFillColor(UIColor(argb: background).cgColor)
			context.fill(CGRect(x: 0, y: row.frame.minY, width: width, height: row.frame.height))
		}
		guard !isLast else { return }
		let line = CGFloat(max(look.separatorWidth, 0.5))
		context.setFillColor(UIColor(argb: look.separator).cgColor)
		context.fill(CGRect(x: 0, y: row.frame.maxY - line, width: width, height: line))
	}

	/// The character of the source under a finger, counted from the end of the first line of the table.
	func character(in row: CGRect, at point: CGPoint) -> Int {
		let laid = laid(row.width)
		let origin = origin(in: row, laid)
		let down = point.y - origin.y
		let index = laid.rows.firstIndex { down < $0.frame.maxY } ?? laid.rows.count - 1
		let found = laid.rows[index]
		var across = point.x - origin.x + hidden
		var column = 0
		while column < found.cells.count - 1, across >= laid.columns[column] {
			across -= laid.columns[column]
			column += 1
		}
		guard column < found.cells.count else { return 0 }
		let inside = CGPoint(x: across - padding.left, y: down - found.frame.minY - padding.top)
		let cell = table.rows[index].cells[column]
		return Int(cell.start) + found.cells[column].character(at: inside) - Int(table.firstLine)
	}
}

/// The text of a cell, which the system lays out and draws as it does the text of the note.
private final class CellText {
	private let storage = NSTextContentStorage()
	private let layout = NSTextLayoutManager()
	let size: CGSize

	/// `room` is for pictures and formulas. Without a `width` the text stays in one row.
	init(
		_ cell: NoteCell, _ alignment: CellAlignment, _ sheet: NoteSheet, room: CGFloat, width: CGFloat
	) {
		let text = NSMutableAttributedString(string: cell.text)
		let length = UInt32(text.length)
		let line = NoteLines(start: 0, length: length, style: cell.line)
		let patch = NotePatch(start: 0, length: length, spans: cell.spans, lines: [line])
		sheet.apply(patch, to: text, room: room)
		if alignment != .start, length > 0 {
			let style = sheet.paragraph(cell.line).mutableCopy() as? NSMutableParagraphStyle
			style?.alignment = alignment == .center ? .center : .right
			let whole = NSRange(location: 0, length: text.length)
			if let style { text.addAttribute(.paragraphStyle, value: style, range: whole) }
		}
		let container = NSTextContainer(size: CGSize(width: width, height: 0))
		container.lineFragmentPadding = 0
		layout.textContainer = container
		layout.delegate = NoteParagraphs.shared
		storage.addTextLayoutManager(layout)
		storage.attributedString = text
		layout.ensureLayout(for: layout.documentRange)
		size = length == 0 ? .zero : layout.usageBoundsForTextContainer.size
	}

	func draw(at point: CGPoint, _ context: CGContext) {
		for paragraph in paragraphs {
			let frame = paragraph.layoutFragmentFrame
			paragraph.draw(at: CGPoint(x: point.x + frame.minX, y: point.y + frame.minY), in: context)
		}
	}

	func character(at point: CGPoint) -> Int {
		guard let paragraph = paragraphs.first else { return 0 }
		let frame = paragraph.layoutFragmentFrame
		let inside = CGPoint(x: max(point.x - frame.minX, 0), y: max(point.y - frame.minY, 0))
		switch paragraph.hit(inside) {
		case .character(let place), .embed(let place): return place
		case .copyButton, nil: return 0
		}
	}

	/// A cell has one line of the source.
	private var paragraphs: [NoteParagraph] {
		var found: [NoteParagraph] = []
		layout.enumerateTextLayoutFragments(from: nil, options: [.ensuresLayout]) { fragment in
			if let paragraph = fragment as? NoteParagraph { found.append(paragraph) }
			return true
		}
		return found
	}
}

/// Makes the paragraphs of a note and of the cells in its tables.
final class NoteParagraphs: NSObject, NSTextLayoutManagerDelegate {
	static let shared = NoteParagraphs()

	func textLayoutManager(
		_ manager: NSTextLayoutManager, textLayoutFragmentFor location: any NSTextLocation,
		in element: NSTextElement
	) -> NSTextLayoutFragment {
		NoteParagraph(textElement: element, range: element.elementRange)
	}
}
