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
	/// Tells what the person here did from what others did.
	var onEdit: (_ isTyped: Bool) -> Void = { _ in }
	/// The app saves the note, and then calls `noteIsSaved` with the number.
	var onSaveWanted: (UInt32) -> Void = { _ in }
	/// Without it a tap on a task does nothing, also while nobody writes.
	var mayChange = false
	var shortcuts: [NoteShortcut] = []
	var onShortcut: (String) -> Void = { _ in }
	/// Text of the person here went to the history of the note.
	var onTextSetAside: () -> Void = {}
	var onTextUnkept: (String) -> Void = { _ in }
	var onWritingContext: (WritingContext) -> Void = { _ in }
	var onLink: (NoteLink) -> Void = { _ in }
	var onCopyCode: (String) -> Void = { _ in }
	var onPicturePasted: (PastedPicture) -> Void = { _ in }
	/// `nil` when suggestions cannot finish what the person types.
	var onTyped: (TypedStart?) -> Void = { _ in }
	let pictures = NotePictures()
	private let diagrams = NoteDiagrams()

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
	private var typed: TypedStart?
	private var live: LiveNote?
	private var plugins: NotePlugins?
	private var people: [LivePerson] = []
	private let others = NoteOthers()
	private var nextTurn: DispatchWorkItem?

	private var query = ""
	private var matches: [NSRange] = []
	private var match = -1

	var onScrolled: (CGFloat) -> Void = { _ in }
	var onDragged: () -> Void = {}

	/// What the app shows above the text, which scrolls away with it.
	var spaceAbove: CGFloat = 0 {
		didSet {
			guard spaceAbove != oldValue else { return }
			let isAway = contentOffset.y > oldValue
			textContainerInset.top = marginAbove + spaceAbove
			if isAway { contentOffset.y += spaceAbove - oldValue }
		}
	}

	/// What covers the end of the view, such as the bar above the keyboard.
	var coveredBelow: CGFloat = 0 {
		didSet {
			contentInset.bottom = coveredBelow
			verticalScrollIndicatorInsets.bottom = coveredBelow
			if coveredBelow > oldValue, isFirstResponder { scrollRangeToVisible(selectedRange) }
		}
	}

	/// The system picks TextKit 2 when the view gets no container of its own. Its initializer that asks
	/// for TextKit 2 would skip the values that the properties of this class start with.
	init() {
		super.init(frame: .zero, textContainer: nil)
		if textLayoutManager == nil { logger.fault("The note has no TextKit 2") }
		prepare()
	}

	@available(*, unavailable)
	required init?(coder: NSCoder) { nil }

	private func prepare() {
		alwaysBounceVertical = true
		contentInsetAdjustmentBehavior = .never
		keyboardDismissMode = .onDrag
		smartDashesType = .no
		smartQuotesType = .no
		spellCheckingType = .no
		textContainer.lineFragmentPadding = 0
		textStorage.delegate = self
		textLayoutManager?.delegate = NoteParagraphs.shared
		delegate = self
		taps.attach(to: self)
		layer.addSublayer(others.layer)
		pictures.onRead = { [weak self] name in self?.paintEmbeds { $0.forget(name) } }
		diagrams.onDrawn = { [weak self] source, picture in self?.showDiagram(source, picture) }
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
		diagrams.clear()
		stale = nil
		pending = []
		let selected = selectedRange
		show(note, next)
		following { selectedRange = selected }
	}

	func open(_ source: String) throws {
		guard let sheet else { throw ThemeMissing() }
		close()
		let note = try OpenNote(text: source, look: sheet.look)
		self.note = note
		show(note, sheet)
		following { selectedRange = NSRange(location: 0, length: 0) }
		followCursor()
		contentOffset = .zero
	}

	/// With a `version`, closes only when the note is still that one. Returns whether it is closed.
	@discardableResult
	func close(version: UInt32? = nil) -> Bool {
		if let version {
			takeTurn(isLast: true)
			if let note, note.text().version != version { return false }
		}
		stopSharing()
		stopPlugins()
		reveal?.cancel()
		color?.cancel()
		note = nil
		pending = []
		stale = nil
		if typed != nil { onTyped(nil) }
		typed = nil
		pictures.clear()
		diagrams.clear()
		_ = search("", steps: nil)
		return true
	}

	/// Others can write in the note from now on.
	func share(_ share: (OpenNote, LiveNoteListener) throws -> LiveNote) rethrows {
		guard let note else { return }
		stopSharing()
		live = try share(note, LiveWake { [weak self] in self?.takeTurn() })
		takeTurn()
	}

	private func stopSharing() {
		nextTurn?.cancel()
		live?.stopSharing()
		live = nil
		people = []
		drawOthers()
	}

	/// Plugins change how the note looks from now on.
	func showPlugins(_ show: (OpenNote, LiveNoteListener) throws -> NotePlugins) rethrows {
		guard let note else { return }
		stopPlugins()
		plugins = try show(note, LiveWake { [weak self] in self?.paintPlugins() })
	}

	private func stopPlugins() {
		plugins?.stop()
		plugins = nil
	}

	private func paintPlugins() {
		guard let patches = plugins?.take(), !patches.isEmpty else { return }
		// The keyboard holds on to the text that it composes.
		guard markedTextRange == nil else { return postpone(patches.map(\.range)) }
		paint(patches)
	}

	func noteIsSaved(_ number: UInt32) {
		live?.noteIsSaved(number: number)
		takeTurn()
	}

	/// Not inside of what the keyboard does, which expects to find its own text after it.
	private func turnSoon(after wait: TimeInterval = 0) {
		guard live != nil else { return }
		nextTurn?.cancel()
		let work = DispatchWorkItem { [weak self] in self?.takeTurn() }
		nextTurn = work
		DispatchQueue.main.asyncAfter(deadline: .now() + wait, execute: work)
	}

	/// `isLast` says that what the others wrote waits no longer for a pause.
	func takeTurn(isLast: Bool = false) {
		nextTurn?.cancel()
		guard let live else { return }
		finishEdit()
		let turn = live.turn(isComposing: markedTextRange != nil, isLast: isLast)
		if !turn.updates.isEmpty {
			unmarkText()
			for update in turn.updates {
				keepingPlace(placeAfter: { update.placeAfter($0) }) { follow(update) }
			}
		}
		people = turn.people
		drawOthers()
		if let wait = turn.wait { turnSoon(after: TimeInterval(wait) / 1000) }
		if !turn.updates.isEmpty { onEdit(false) }
		if let number = turn.savesFor { onSaveWanted(number) }
		if turn.hasSetTextAside { onTextSetAside() }
		turn.unkeptTexts.forEach(onTextUnkept)
	}

	/// What the screen shows stays where it is when others write above it.
	private func keepingPlace(placeAfter: (Int) -> Int, _ change: () -> Void) {
		let corner = CGPoint(x: bounds.minX + textContainerInset.left, y: bounds.minY)
		guard bounds.minY > spaceAbove, let first = closestPosition(to: corner) else { return change() }
		let offset = offset(from: beginningOfDocument, to: first)
		let before = caretRect(for: first).minY
		change()
		guard let place = position(from: beginningOfDocument, offset: placeAfter(offset)) else {
			return
		}
		contentOffset.y += caretRect(for: place).minY - before
	}

	private func drawOthers() {
		guard let shown = shownRange() else { return }
		others.draw(people, in: self, shown: shown)
	}

	private func shownRange() -> NSRange? {
		guard let layout = textLayoutManager,
			let shown = layout.textViewportLayoutController.viewportRange
		else { return nil }
		let start = layout.offset(from: layout.documentRange.location, to: shown.location)
		let end = layout.offset(from: layout.documentRange.location, to: shown.endLocation)
		return NSRange(location: start, length: end - start)
	}

	/// The note as the core has it, which the app writes into the file.
	func read() -> (note: NoteText, cursor: Int, saved: SavedNote?)? {
		takeTurn()
		return note.map { ($0.text(), selectedRange.location, live?.isBeingSaved()) }
	}

	/// Returns the new version, or `nil` when somebody typed after `version`.
	func reload(_ source: String, version: UInt32) throws -> UInt32? {
		guard let note else { return nil }
		do {
			guard let update = try note.reload(text: source, version: version) else { return nil }
			if !update.edits.isEmpty { unmarkText() }
			follow(update)
			live?.hasFile()
			turnSoon()
			return update.version
		} catch {
			if let update = restart(note, selectedRange, after: error) { follow(update) }
			throw error
		}
	}

	func run(_ command: String) {
		write { try $0.run(command: command) }
	}

	/// Folds or opens lines, by default those of the cursor.
	func fold(_ command: String, at place: NSRange? = nil) {
		guard let note else { return }
		let place = NoteRange(place ?? selectedRange)
		guard let update = note.fold(command: command, at: place) else { return }
		unmarkText()
		follow(update)
	}

	func copied(_ command: String) throws -> String? {
		try note?.copied(command: command, at: NoteRange(selectedRange))
	}

	/// Opens what hides a place of the note.
	private func reveal(_ offset: Int) {
		guard let update = note?.reveal(offset: UInt32(offset)) else { return }
		unmarkText()
		follow(update)
	}

	func insertInNote(_ text: String, replaces: Bool) {
		write { try $0.insert(text: text, replaces: replaces) }
	}

	/// Puts a suggestion in the place of what the person typed.
	func choose(_ choice: SuggestionChoice) {
		write { try $0.choose(choice: choice) }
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
		let found = matches.indices.contains(match) ? matches[match] : nil
		if let update = note?.showFound(found: found.map { NoteRange($0) }) {
			unmarkText()
			follow(update)
		}
		showMatches()
		if let found { scrollRangeToVisible(found) }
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
		reveal(start)
		// The start of a line comes to the top when the end of the text was on the screen before.
		scrollRangeToVisible(NSRange(location: textStorage.length, length: 0))
		scrollRangeToVisible(NSRange(location: start, length: 0))
	}

	override func layoutSubviews() {
		if let sheet {
			let widest = CGFloat(sheet.page.maxTextWidth)
			let sides = max(margin, (bounds.width - widest) / 2)
			let insets = UIEdgeInsets(
				top: marginAbove + spaceAbove, left: sides, bottom: marginBelow, right: sides)
			if textContainerInset != insets { textContainerInset = insets }
			let width = bounds.width - 2 * sides
			if sheet.textWidth != width {
				sheet.textWidth = width
				paintEmbeds { _ in true }
			}
		}
		super.layoutSubviews()
		wantDiagrams()
		if !people.isEmpty { drawOthers() }
	}

	/// Asks for the diagrams that come near the screen.
	private func wantDiagrams() {
		guard let note, let sheet, let shown = shownRange() else { return }
		diagrams.want(note.undrawnDiagrams(part: NoteRange(shown)), sheet.look)
	}

	private func showDiagram(_ source: String, _ picture: SvgPicture?) {
		guard let patches = note?.showDiagram(source: source, picture: picture) else { return }
		// The keyboard holds on to the text that it composes.
		guard markedTextRange == nil else { return postpone(patches.map(\.range)) }
		paint(patches)
	}

	override var keyCommands: [UIKeyCommand]? {
		shortcuts.map { shortcut in
			var modifiers: UIKeyModifierFlags = .command
			if shortcut.withAlt { modifiers.insert(.alternate) }
			if shortcut.withShift { modifiers.insert(.shift) }
			let key = UIKeyCommand(
				title: shortcut.label, action: #selector(runShortcut),
				input: shortcut.key == "enter" ? "\r" : shortcut.key, modifierFlags: modifiers,
				propertyList: shortcut.command)
			key.wantsPriorityOverSystemBehavior = true
			return key
		}
	}

	@objc private func runShortcut(_ key: UIKeyCommand) {
		if let command = key.propertyList as? String { onShortcut(command) }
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

	override func canPerformAction(_ action: Selector, withSender sender: Any?) -> Bool {
		let pasteboard = UIPasteboard.general
		let isPaste = action == #selector(paste(_:))
		if isPaste, isEditable, pasteboard.hasImages || pasteboard.hasURLs { return true }
		return super.canPerformAction(action, withSender: sender)
	}

	override func paste(_ sender: Any?) {
		let pasteboard = UIPasteboard.general
		if let picture = PastedPicture(pasteboard) {
			onPicturePasted(picture)
		} else if let text = pasteboard.string ?? pasteboard.url?.absoluteString {
			write { try $0.paste(text: text) }
			scrollRangeToVisible(selectedRange)
		}
	}

	override func cut(_ sender: Any?) {
		guard let selected = selectedTextRange, selectedRange.length > 0 else { return }
		copy(sender)
		replace(selected, withText: "")
	}

	/// The paragraph at a point, the point in it, and where it starts.
	private func paragraph(at point: CGPoint) -> (NoteParagraph, CGPoint, Int)? {
		let inside = CGPoint(x: point.x - textContainerInset.left, y: point.y - textContainerInset.top)
		guard let layout = textLayoutManager,
			let paragraph = layout.textLayoutFragment(for: inside) as? NoteParagraph
		else { return nil }
		let frame = paragraph.layoutFragmentFrame
		guard frame.minY..<frame.maxY ~= inside.y else { return nil }
		let start = layout.offset(
			from: layout.documentRange.location, to: paragraph.rangeInElement.location)
		return (paragraph, CGPoint(x: inside.x - frame.minX, y: inside.y - frame.minY), start)
	}

	/// What a tap does there, other than to move the cursor.
	fileprivate func button(at point: CGPoint) -> NoteButton? {
		guard let note, let (paragraph, inside, start) = paragraph(at: point) else { return nil }
		switch paragraph.hit(inside) {
		case .button(.copy):
			return note.code(offset: UInt32(start)).map(NoteButton.copy)
		case .button(.unfold):
			return .unfold(UInt32(start))
		case .character(let place):
			let offset = UInt32(start + place)
			return note.takesTap(offset: offset) ? .place(offset) : nil
		case .embed(let place):
			let offset = UInt32(start + place)
			if note.takesTap(offset: offset) { return .place(offset) }
			return isEditable ? .source(note.placeInSource(offset: offset)) : nil
		case nil:
			return nil
		}
	}

	fileprivate func wideLook(at point: CGPoint) -> (look: NoteSidewaysLook, room: CGFloat)? {
		guard let (paragraph, inside, _) = paragraph(at: point) else { return nil }
		return paragraph.wideLook(at: inside)
	}

	fileprivate func move(_ look: NoteSidewaysLook, by distance: CGFloat, room: CGFloat) {
		look.move(by: distance, room: room)
		paintEmbeds { $0 === look }
	}

	fileprivate func press(_ button: NoteButton) {
		guard let note else { return }
		switch button {
		case .copy(let code):
			onCopyCode(code)
		case .unfold(let start):
			fold("editor.unfold-current", at: NSRange(location: Int(start), length: 0))
		case .source(let offset):
			selectedRange = NSRange(location: Int(offset), length: 0)
			becomeFirstResponder()
		case .place(let offset):
			unmarkText()
			do {
				switch try note.tap(offset: offset, mayChange: mayChange) {
				case .update(let update):
					follow(update)
					if !update.edits.isEmpty { onEdit(true) }
					turnSoon()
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
		sheet.apply(note.paint(part: whole), to: text)
		following {
			textStorage.setAttributedString(text)
			// The cursor of an empty note has no letter to take its size from.
			if text.length == 0 { typingAttributes = sheet.plain }
		}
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
		onEdit(true)
		turnSoon()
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
			for patch in patches { sheet.apply(patch, to: textStorage) }
			textStorage.endEditing()
		}
		// A diagram that the cursor left can need a picture again.
		setNeedsLayout()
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
		turnSoon()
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
		guard let note else { return }
		let typed = note.typed()
		if typed != self.typed {
			self.typed = typed
			onTyped(typed)
		}
		correct(!note.isWritingCode())
		let context = note.writingContext()
		guard context != writingContext else { return }
		writingContext = context
		onWritingContext(context)
	}

	/// Code is not for the keyboard to correct.
	private func correct(_ isProse: Bool) {
		guard isProse != (autocorrectionType == .default) else { return }
		autocorrectionType = isProse ? .default : .no
		autocapitalizationType = isProse ? .sentences : .none
		// Not inside of the change that the keyboard makes.
		DispatchQueue.main.async { [weak self] in
			guard let self, isFirstResponder, markedTextRange == nil else { return }
			reloadInputViews()
		}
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
	/// The core ends the line, because it also goes on with a list, and writes pairs of signs.
	func textView(
		_ view: UITextView, shouldChangeTextIn range: NSRange, replacementText text: String
	) -> Bool {
		guard markedTextRange == nil, let note else { return true }
		finishEdit()
		guard text == "\n" || note.isPairKey(part: NoteRange(range), text: text) else { return true }
		let cursor = text.isEmpty ? NSRange(location: range.upperBound, length: 0) : range
		_ = note.select(cursor: NoteRange(cursor))
		let edit = NoteEdit(start: UInt32(range.location), length: UInt32(range.length), text: text)
		let update: NoteUpdate
		do {
			update = try note.edit(edit: edit, isComposing: false)
		} catch {
			_ = restart(note, cursor, after: error)
			return true
		}
		following {
			textStorage.replaceCharacters(in: range, with: text)
			selectedRange = NSRange(location: range.location + text.utf16.count, length: 0)
		}
		follow(update)
		scrollRangeToVisible(selectedRange)
		onEdit(true)
		turnSoon()
		return false
	}

	func textViewDidChange(_ view: UITextView) {
		finishEdit()
		onEdit(true)
		turnSoon()
	}

	func textViewDidChangeSelection(_ view: UITextView) {
		guard !isFollowing, pending.isEmpty else { return }
		followCursor()
	}

	func scrollViewDidScroll(_ scrollView: UIScrollView) {
		onScrolled(contentOffset.y)
	}

	func scrollViewWillBeginDragging(_ scrollView: UIScrollView) {
		onDragged()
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

/// Hears of a note on any thread, and tells the view.
private final class LiveWake: LiveNoteListener, @unchecked Sendable {
	private let take: @MainActor () -> Void

	init(_ take: @escaping @MainActor () -> Void) {
		self.take = take
	}

	func wake() {
		DispatchQueue.main.async { self.take() }
	}
}

private enum NoteButton {
	case copy(String)
	case unfold(UInt32)
	case place(UInt32)
	case source(UInt32)
}

/// Takes the taps that do more than move the cursor, and the finger that moves a wide table or
/// diagram, before the gestures of the system see them.
private final class NoteTaps: NSObject, UIGestureRecognizerDelegate {
	private weak var view: NoteTextView?
	private let sideways = UIPanGestureRecognizer()
	private var moved: (look: NoteSidewaysLook, room: CGFloat)?

	func attach(to view: NoteTextView) {
		self.view = view
		let recognizer = UITapGestureRecognizer(target: self, action: #selector(tap))
		recognizer.delegate = self
		view.addGestureRecognizer(recognizer)
		sideways.addTarget(self, action: #selector(move))
		sideways.maximumNumberOfTouches = 1
		sideways.delegate = self
		view.addGestureRecognizer(sideways)
	}

	@objc private func move(_ recognizer: UIPanGestureRecognizer) {
		guard let view, let (look, room) = moved else { return }
		view.move(look, by: recognizer.translation(in: view).x, room: room)
		recognizer.setTranslation(.zero, in: view)
	}

	@objc private func tap(_ recognizer: UITapGestureRecognizer) {
		guard let view, let button = view.button(at: recognizer.location(in: view)) else { return }
		view.press(button)
	}

	func gestureRecognizerShouldBegin(_ recognizer: UIGestureRecognizer) -> Bool {
		guard recognizer === sideways else {
			return view?.button(at: recognizer.location(in: view)) != nil
		}
		let speed = sideways.velocity(in: view)
		moved = abs(speed.x) > abs(speed.y) ? view?.wideLook(at: sideways.location(in: view)) : nil
		return moved != nil
	}

	func gestureRecognizer(
		_ recognizer: UIGestureRecognizer, shouldBeRequiredToFailBy other: UIGestureRecognizer
	) -> Bool {
		recognizer === sideways ? other === view?.panGestureRecognizer : other is UITapGestureRecognizer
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

private extension NotePatch {
	var range: NSRange { NSRange(location: Int(start), length: Int(length)) }
}

private extension NoteUpdate {
	/// Where a place of the text is after this update.
	func placeAfter(_ offset: Int) -> Int {
		edits.reduce(offset) { place, edit in
			if edit.range.upperBound <= offset {
				return place + edit.text.utf16.count - edit.range.length
			}
			return edit.range.location < offset ? place - (offset - edit.range.location) : place
		}
	}
}
