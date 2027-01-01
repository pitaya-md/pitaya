import OSLog
import UIKit

private let margin: CGFloat = 16
private let marginAbove: CGFloat = 8
private let marginBelow: CGFloat = 24

/// Syntax that a selection reaches waits this long, so that the text stays still under the finger.
private let revealDelay: TimeInterval = 0.25

/// The colors of long code come when the person stops typing for this long.
private let colorDelay: TimeInterval = 0.3

private let logger = Logger(subsystem: "app.pitaya", category: "note")

/// Shows the source of a note with the look that the core gives it, and tells the core each change.
final class NoteTextView: UITextView {
	var onEdit: () -> Void = {}
	var onWritingContext: (WritingContext) -> Void = { _ in }
	var onLink: (NoteLink) -> Void = { _ in }
	var onCopyCode: (String) -> Void = { _ in }
	let pictures = NotePictures()

	private var note: OpenNote?
	private var sheet: NoteSheet?
	private let history = NoteHistory()
	private let taps = NoteTaps()
	/// Whether the text or the cursor changes because the core said so.
	private var isFollowing = false
	private var pending: [NotePatch] = []
	/// What gets its look later, because a keyboard composes text or a finger selects it.
	private var stale: NSRange?
	private var reveal: DispatchWorkItem?
	private var color: DispatchWorkItem?
	private var writingContext: WritingContext?

	private var query = ""
	private var matches: [NSRange] = []
	private var match = -1

	/// What covers the end of the view, such as the bar above the keyboard.
	var coveredBelow: CGFloat = 0 {
		didSet {
			contentInset.bottom = coveredBelow
			verticalScrollIndicatorInsets.bottom = coveredBelow
		}
	}

	/// The system makes the view with TextKit 2 only when it gets no container of its own.
	static func make() -> NoteTextView {
		let view = NoteTextView(usingTextLayoutManager: true)
		view.prepare()
		return view
	}

	private func prepare() {
		alwaysBounceVertical = true
		contentInsetAdjustmentBehavior = .never
		keyboardDismissMode = .onDrag
		smartDashesType = .no
		smartQuotesType = .no
		spellCheckingType = .no
		textContainer.lineFragmentPadding = 0
		textStorage.delegate = self
		textLayoutManager?.delegate = self
		delegate = self
		taps.attach(to: self)
		pictures.onRead = { [weak self] name in self?.paintEmbeds { $0.picture == name } }
		history.run = { [weak self] command in self?.run(command) }
	}

	override var undoManager: UndoManager? { history }

	func setSheet(_ next: NoteSheet) {
		sheet = next
		tintColor = UIColor(argb: next.page.caret)
		backgroundColor = UIColor(argb: next.page.background)
		setNeedsLayout()
		guard let note else { return }
		note.setLook(look: next.look)
		stale = nil
		pending = []
		let selected = selectedRange
		show(note, next)
		following { selectedRange = selected }
	}

	func open(_ source: String) throws {
		guard let sheet else { return }
		close()
		let note = try OpenNote(text: source, look: sheet.look)
		self.note = note
		show(note, sheet)
		following { selectedRange = NSRange(location: 0, length: 0) }
		followCursor()
		contentOffset = .zero
	}

	func close() {
		reveal?.cancel()
		color?.cancel()
		note = nil
		pending = []
		stale = nil
		pictures.clear()
		_ = search("", steps: nil)
	}

	/// The text as the core has it, and the cursor.
	func read() -> (note: NoteText, cursor: Int)? {
		note.map { ($0.text(), selectedRange.location) }
	}

	/// Returns the new version, or `nil` when somebody typed after `version`.
	func reload(_ source: String, version: UInt32) throws -> UInt32? {
		unmarkText()
		guard let note else { return nil }
		do {
			guard let update = try note.reload(text: source, version: version) else { return nil }
			follow(update)
			return update.version
		} catch {
			if let update = restart(note, selectedRange, after: error) { follow(update) }
			throw error
		}
	}

	func run(_ command: String) {
		write { try $0.run(command: command) }
	}

	func insertInNote(_ text: String) {
		write { try $0.insert(text: text) }
	}

	/// Goes to the first match after the cursor, or `steps` matches further.
	func search(_ wanted: String, steps: Int?) -> (current: Int, total: Int) {
		if let steps, wanted == query {
			if !matches.isEmpty { match = (match + steps + matches.count) % matches.count }
		} else {
			query = wanted
			findAgain()
			let next = matches.firstIndex { $0.location >= selectedRange.location }
			match = matches.isEmpty ? -1 : next ?? 0
		}
		showMatches()
		if matches.indices.contains(match) { scrollRangeToVisible(matches[match]) }
		return (match + 1, matches.count)
	}

	func showLine(_ number: Int) {
		let text = textStorage.mutableString
		var start = 0
		for _ in 0..<number {
			let rest = NSRange(location: start, length: text.length - start)
			let next = text.range(of: "\n", range: rest)
			if next.location == NSNotFound { break }
			start = next.upperBound
		}
		showPlace(start)
	}

	private func showPlace(_ start: Int) {
		// The start of a line comes to the top when the end of the text was on the screen before.
		scrollRangeToVisible(NSRange(location: textStorage.length, length: 0))
		scrollRangeToVisible(NSRange(location: start, length: 0))
	}

	override func layoutSubviews() {
		if let sheet {
			let widest = CGFloat(sheet.page.maxTextWidth)
			let sides = max(margin, (bounds.width - widest) / 2)
			let insets = UIEdgeInsets(
				top: marginAbove, left: sides, bottom: marginBelow, right: sides)
			if textContainerInset != insets { textContainerInset = insets }
			let width = bounds.width - 2 * sides
			if sheet.textWidth != width {
				sheet.textWidth = width
				paintEmbeds { _ in true }
			}
		}
		super.layoutSubviews()
	}

	override func becomeFirstResponder() -> Bool {
		defer { followCursor() }
		return super.becomeFirstResponder()
	}

	override func resignFirstResponder() -> Bool {
		defer { followCursor() }
		return super.resignFirstResponder()
	}

	/// The system would also copy the looks, with the tiny letters of hidden syntax.
	override func copy(_ sender: Any?) {
		guard selectedRange.length > 0 else { return }
		UIPasteboard.general.string = textStorage.mutableString.substring(with: selectedRange)
	}

	override func cut(_ sender: Any?) {
		guard let selected = selectedTextRange, selectedRange.length > 0 else { return }
		copy(sender)
		replace(selected, withText: "")
	}

	/// What a tap does there, other than to move the cursor.
	fileprivate func button(at point: CGPoint) -> NoteButton? {
		let inside = CGPoint(x: point.x - textContainerInset.left, y: point.y - textContainerInset.top)
		guard let note, let layout = textLayoutManager,
			let paragraph = layout.textLayoutFragment(for: inside) as? NoteParagraph
		else { return nil }
		let frame = paragraph.layoutFragmentFrame
		guard frame.minY..<frame.maxY ~= inside.y else { return nil }
		let start = layout.offset(
			from: layout.documentRange.location, to: paragraph.rangeInElement.location)
		switch paragraph.hit(CGPoint(x: inside.x - frame.minX, y: inside.y - frame.minY)) {
		case .copyButton:
			return note.code(offset: UInt32(start)).map(NoteButton.copy)
		case .character(let place):
			let offset = UInt32(start + place)
			return note.takesTap(offset: offset) ? .place(offset) : nil
		case nil:
			return nil
		}
	}

	fileprivate func press(_ button: NoteButton) {
		guard let note else { return }
		switch button {
		case .copy(let code):
			onCopyCode(code)
		case .place(let offset):
			unmarkText()
			do {
				switch try note.tap(offset: offset) {
				case .update(let update):
					follow(update)
					if !update.edits.isEmpty { onEdit() }
				case .place(let start): showPlace(Int(start))
				case .link(let link): onLink(link)
				case nil: break
				}
			} catch {
				if let update = restart(note, selectedRange, after: error) { follow(update) }
			}
		}
	}

	private func show(_ note: OpenNote, _ sheet: NoteSheet) {
		let text = NSMutableAttributedString(string: note.text().text)
		let whole = NoteRange(start: 0, length: UInt32(text.length))
		apply(note.paint(part: whole), to: text, sheet)
		following { textStorage.setAttributedString(text) }
	}

	private func following(_ change: () -> Void) {
		let before = isFollowing
		isFollowing = true
		change()
		isFollowing = before
	}

	private func write(_ change: (OpenNote) throws -> NoteUpdate?) {
		guard let note, isEditable else { return }
		if !isFirstResponder { _ = becomeFirstResponder() }
		unmarkText()
		guard let update = answer(note, selectedRange, { try change(note) }) else { return }
		follow(update)
		onEdit()
	}

	/// The text on the screen wins when the core refuses a change.
	private func answer(
		_ note: OpenNote, _ cursor: NSRange, _ change: () throws -> NoteUpdate?
	) -> NoteUpdate? {
		do {
			return try change()
		} catch {
			return restart(note, cursor, after: error)
		}
	}

	private func restart(_ note: OpenNote, _ cursor: NSRange, after error: Error) -> NoteUpdate? {
		let reason = error.localizedDescription
		logger.error("The note starts again from the screen: \(reason, privacy: .public)")
		do {
			return try note.restart(shown: textStorage.string, cursor: NoteRange(cursor))
		} catch {
			let reason = error.localizedDescription
			logger.fault("The note did not take the text of the screen: \(reason, privacy: .public)")
			return nil
		}
	}

	private func follow(_ update: NoteUpdate) {
		following {
			textStorage.beginEditing()
			for edit in update.edits.reversed() {
				textStorage.replaceCharacters(in: edit.range, with: edit.text)
			}
			textStorage.endEditing()
			paint(update.patches)
			if let cursor = update.cursor { selectedRange = cursor.range }
		}
		colorLater()
		findAndShowAgain()
		reportContext()
	}

	private func paint(_ patches: [NotePatch]) {
		guard let sheet, !patches.isEmpty else { return }
		following {
			textStorage.beginEditing()
			for patch in patches { apply(patch, to: textStorage, sheet) }
			textStorage.endEditing()
		}
	}

	/// Gives these embeds the size and the picture that they have now.
	private func paintEmbeds(where isWanted: (NoteEmbedLook) -> Bool) {
		guard let note, let sheet else { return }
		sheet.forgetEmbeds(where: isWanted)
		let whole = NSRange(location: 0, length: textStorage.length)
		var ranges: [NSRange] = []
		textStorage.enumerateAttribute(.noteElement, in: whole) { value, range, _ in
			if let embed = (value as? NoteElement)?.embed, isWanted(embed) { ranges.append(range) }
		}
		// The keyboard holds on to the text that it composes.
		guard markedTextRange == nil else { return postpone(ranges) }
		paint(ranges.map { note.paint(part: NoteRange($0)) })
	}

	private func apply(
		_ patch: NotePatch, to text: NSMutableAttributedString, _ sheet: NoteSheet
	) {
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
				let look = NoteSheet.Look(
					style: span.content == .text ? span.style : 0, content: span.content,
					line: isInside ? next?.style ?? 0 : 0, isEnd: isElement && until == end)
				paint(NSRange(location: start, length: until - start), of: text, as: look, sheet)
				start = until
			}
		}
	}

	/// The text view lays out again whatever is painted, so what already looks right stays as it is.
	private func paint(
		_ range: NSRange, of text: NSMutableAttributedString, as look: NoteSheet.Look,
		_ sheet: NoteSheet
	) {
		let attributes = sheet.attributes(look)
		var same = NSRange()
		let shown = text.attribute(
			.noteLook, at: range.location, longestEffectiveRange: &same, in: range) as? Int
		if shown == attributes[.noteLook] as? Int, same == range { return }
		text.setAttributes(attributes, range: range)
	}

	/// Follows a change of the text that is done, whatever made it: a key, a paste, or dictation.
	private func follow(_ inserted: String, at range: NSRange, delta: Int) {
		guard let note else { return }
		let edit = NoteEdit(
			start: UInt32(range.location), length: UInt32(range.length - delta), text: inserted)
		let end = NSRange(location: range.upperBound, length: 0)
		let update = answer(note, end) { try note.edit(edit: edit, isComposing: true) }
		let isLate = !pending.isEmpty || stale != nil || markedTextRange != nil
		// Dictation does not always tell the delegate of the view.
		DispatchQueue.main.async { [weak self] in self?.finishEdit() }
		colorLater()
		guard isLate else {
			pending = update?.patches ?? []
			return
		}
		let older = pending.map(\.range) + [stale].compactMap { $0 }
		let moved = older.map { old in
			NSRange(location: old.location, length: max(0, old.length + max(0, delta)))
		}
		postpone(moved + (update?.patches ?? []).map(\.range) + [range])
		pending = []
	}

	private func postpone(_ ranges: [NSRange]) {
		for range in ranges { stale = stale?.union(range) ?? range }
	}

	private func finishEdit() {
		guard markedTextRange == nil, stale != nil || !pending.isEmpty else { return }
		let patches = pending
		pending = []
		paint(patches)
		paintStale()
		findAndShowAgain()
		reportContext()
	}

	private func paintStale() {
		guard let note, let stale, markedTextRange == nil else { return }
		self.stale = nil
		let start = min(stale.location, textStorage.length)
		let length = min(stale.upperBound, textStorage.length) - start
		paint([note.paint(part: NoteRange(start: UInt32(start), length: UInt32(length)))])
	}

	private func colorLater() {
		color?.cancel()
		let work = DispatchWorkItem { [weak self] in self?.paintColors() }
		color = work
		DispatchQueue.main.asyncAfter(deadline: .now() + colorDelay, execute: work)
	}

	private func paintColors() {
		finishEdit()
		guard let patch = note?.color() else { return }
		if markedTextRange == nil { paint([patch]) } else { postpone([patch.range]) }
	}

	private func followCursor() {
		guard let note, markedTextRange == nil else { return }
		let selected = selectedRange
		let patches = note.select(cursor: isFirstResponder ? NoteRange(selected) : nil)
		reportContext()
		reveal?.cancel()
		guard isFirstResponder, selected.length > 0 else {
			paint(patches)
			paintStale()
			return
		}
		postpone(patches.map(\.range))
		let work = DispatchWorkItem { [weak self] in self?.paintStale() }
		reveal = work
		DispatchQueue.main.asyncAfter(deadline: .now() + revealDelay, execute: work)
	}

	private func reportContext() {
		guard let context = note?.writingContext(), context != writingContext else { return }
		writingContext = context
		onWritingContext(context)
	}

	private func findAgain() {
		let found = query.isEmpty ? nil : try? note?.find(text: query)
		matches = (found ?? []).map(\.range)
		match = min(match, matches.count - 1)
	}

	private func findAndShowAgain() {
		guard !query.isEmpty else { return }
		findAgain()
		showMatches()
	}

	private func showMatches() {
		guard let layout = textLayoutManager, let sheet else { return }
		layout.removeRenderingAttribute(.backgroundColor, for: layout.documentRange)
		for (index, found) in matches.enumerated() {
			let start = layout.location(layout.documentRange.location, offsetBy: found.location)
			guard let start, let end = layout.location(start, offsetBy: found.length),
				let range = NSTextRange(location: start, end: end)
			else { continue }
			let color = index == match ? sheet.page.selectedSearchMatch : sheet.page.searchMatch
			layout.addRenderingAttribute(.backgroundColor, value: UIColor(argb: color), for: range)
		}
	}
}

extension NoteTextView: UITextViewDelegate {
	/// The core ends the line, because it also goes on with a list.
	func textView(
		_ view: UITextView, shouldChangeTextIn range: NSRange, replacementText text: String
	) -> Bool {
		guard text == "\n", markedTextRange == nil, let note else { return true }
		finishEdit()
		_ = note.select(cursor: NoteRange(range))
		let edit = NoteEdit(start: UInt32(range.location), length: UInt32(range.length), text: text)
		let update: NoteUpdate
		do {
			update = try note.edit(edit: edit, isComposing: false)
		} catch {
			_ = restart(note, range, after: error)
			return true
		}
		following {
			textStorage.replaceCharacters(in: range, with: text)
			selectedRange = NSRange(location: range.location + 1, length: 0)
		}
		follow(update)
		scrollRangeToVisible(selectedRange)
		onEdit()
		return false
	}

	func textViewDidChange(_ view: UITextView) {
		finishEdit()
		onEdit()
	}

	func textViewDidChangeSelection(_ view: UITextView) {
		guard !isFollowing, pending.isEmpty else { return }
		followCursor()
	}
}

extension NoteTextView: NSTextStorageDelegate {
	nonisolated func textStorage(
		_ storage: NSTextStorage, didProcessEditing mask: NSTextStorage.EditActions,
		range: NSRange, changeInLength delta: Int
	) {
		guard mask.contains(.editedCharacters) else { return }
		MainActor.assumeIsolated {
			guard !isFollowing else { return }
			follow(storage.mutableString.substring(with: range), at: range, delta: delta)
		}
	}
}

extension NoteTextView: NSTextLayoutManagerDelegate {
	nonisolated func textLayoutManager(
		_ manager: NSTextLayoutManager, textLayoutFragmentFor location: any NSTextLocation,
		in element: NSTextElement
	) -> NSTextLayoutFragment {
		NoteParagraph(textElement: element, range: element.elementRange)
	}
}

private enum NoteButton {
	case copy(String)
	case place(UInt32)
}

/// Takes the taps that do more than move the cursor before the gestures of the system see them.
private final class NoteTaps: NSObject, UIGestureRecognizerDelegate {
	private weak var view: NoteTextView?

	func attach(to view: NoteTextView) {
		self.view = view
		let recognizer = UITapGestureRecognizer(target: self, action: #selector(tap))
		recognizer.delegate = self
		view.addGestureRecognizer(recognizer)
	}

	@objc private func tap(_ recognizer: UITapGestureRecognizer) {
		guard let view, let button = view.button(at: recognizer.location(in: view)) else { return }
		view.press(button)
	}

	func gestureRecognizerShouldBegin(_ recognizer: UIGestureRecognizer) -> Bool {
		view?.button(at: recognizer.location(in: view)) != nil
	}

	func gestureRecognizer(
		_ recognizer: UIGestureRecognizer, shouldBeRequiredToFailBy other: UIGestureRecognizer
	) -> Bool {
		other is UITapGestureRecognizer
	}
}

/// Sends the gestures and keys of undo to the core. The steps of the system hold places in the text
/// that a command or another person moves.
private final class NoteHistory: UndoManager {
	var run: (String) -> Void = { _ in }

	override init() {
		super.init()
		disableUndoRegistration()
	}

	override var canUndo: Bool { true }
	override var canRedo: Bool { true }

	override func undo() { run("mobile.undo") }

	override func redo() { run("mobile.redo") }
}

private extension NoteRange {
	init(_ range: NSRange) {
		self.init(start: UInt32(range.location), length: UInt32(range.length))
	}

	var range: NSRange { NSRange(location: Int(start), length: Int(length)) }
}

private extension NoteEdit {
	var range: NSRange { NSRange(location: Int(start), length: Int(length)) }
}

private extension NoteLines {
	var range: NSRange { NSRange(location: Int(start), length: Int(length)) }
}

private extension NotePatch {
	var range: NSRange { NSRange(location: Int(start), length: Int(length)) }
}
