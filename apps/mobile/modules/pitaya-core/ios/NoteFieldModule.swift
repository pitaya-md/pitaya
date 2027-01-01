import ExpoModulesCore
import UIKit

struct NoteTheme: Record {
	@Field var appearance = "{}"
	@Field var manifest: String?
	@Field var stylesheet: String?
	@Field var isDark = false
	@Field var isSource = false
	@Field var callouts = "[]"
}

struct NoteShortcut: Record {
	@Field var command = ""
	@Field var label = ""
	@Field var key = ""
	@Field var withAlt = false
	@Field var withShift = false
}

public final class NoteFieldModule: Module {
	public func definition() -> ModuleDefinition {
		Name("PitayaNoteField")

		Class("FieldNote", FieldNote.self) {
			Constructor { () -> FieldNote in
				FieldNote()
			}

			AsyncFunction("isShown") { (note: FieldNote, promise: Promise) in
				note.whenShown { promise.resolve() }
			}
			.runOnQueue(.main)

			AsyncFunction("open") { (note: FieldNote, name: String, source: String) in
				let field = try note.shownField()
				field.name = name
				try field.text.open(source)
			}
			.runOnQueue(.main)

			AsyncFunction("rename") { (note: FieldNote, name: String) in
				try note.shownField().name = name
			}
			.runOnQueue(.main)

			AsyncFunction("share") {
				(note: FieldNote, location: String, path: String, id: String, name: String) in
				let vault = try note.vault(at: location)
				try note.shownField().text.share { open, listener in
					try vault.shareNote(path: path, note: open, id: id, name: name, listener: listener)
				}
			}
			.runOnQueue(.main)

			AsyncFunction("showPlugins") { (note: FieldNote, location: String, path: String) in
				let vault = try note.vault(at: location)
				try note.shownField().text.showPlugins { open, listener in
					try vault.showPlugins(path: path, note: open, listener: listener)
				}
			}
			.runOnQueue(.main)

			AsyncFunction("close") { (note: FieldNote, version: Int?) -> Bool in
				try note.shownField().text.close(version: version.map(UInt32.init))
			}
			.runOnQueue(.main)

			AsyncFunction("read") { (note: FieldNote) -> [String: Any]? in
				try note.shownField().text.read().map { read, cursor, saved in
					[
						"text": read.front + read.text, "start": read.front.utf16.count,
						"version": Int(read.version), "typedVersion": Int(read.typedVersion),
						"cursor": cursor, "mayWrite": saved?.mayWrite ?? true,
						"leavesStamps": saved?.leavesStamps ?? false,
					]
				}
			}
			.runOnQueue(.main)

			AsyncFunction("catchUp") { (note: FieldNote) in
				try note.shownField().text.takeTurn(isLast: true)
			}
			.runOnQueue(.main)

			AsyncFunction("noteIsSaved") { (note: FieldNote, number: Int) in
				try note.shownField().text.noteIsSaved(UInt32(number))
			}
			.runOnQueue(.main)

			AsyncFunction("reload") { (note: FieldNote, source: String, version: Int) -> Int? in
				try note.shownField().text.reload(source, version: UInt32(version)).map(Int.init)
			}
			.runOnQueue(.main)
		}

		View(NoteField.self) {
			Events(
				"onEdit", "onWritingContext", "onLink", "onCopyCode", "onPictureWanted",
				"onPicturePasted", "onTyped", "onShortcut", "onFilling", "onScrolled")

			OnViewDidUpdateProps { (view: NoteField) in
				view.note?.show(in: view)
			}

			Prop("note") { (view: NoteField, note: FieldNote) in
				view.note = note
			}

			Prop("noteTheme") { (view: NoteField, theme: NoteTheme) in
				view.setTheme(theme)
			}

			Prop("isWritable") { (view: NoteField, isWritable: Bool) in
				view.setWritable(isWritable)
			}

			Prop("mayChange") { (view: NoteField, mayChange: Bool) in
				view.text.mayChange = mayChange
			}

			Prop("shortcuts") { (view: NoteField, shortcuts: [NoteShortcut]) in
				view.text.shortcuts = shortcuts
			}

			Prop("coveredBelow") { (view: NoteField, height: Double) in
				view.text.coveredBelow = height
			}

			Prop("spaceAbove") { (view: NoteField, height: Double) in
				view.setSpaceAbove(height)
			}

			AsyncFunction("run") { (view: NoteField, command: String) in
				view.text.run(command)
			}

			AsyncFunction("fold") { (view: NoteField, command: String) in
				view.text.fold(command)
			}

			AsyncFunction("copied") { (view: NoteField, command: String) -> String? in
				try view.text.copied(command)
			}

			AsyncFunction("insert") { (view: NoteField, text: String, replaces: Bool) in
				view.text.insertInNote(text, replaces: replaces)
			}

			AsyncFunction("choose") { (view: NoteField, text: String?, command: String?) in
				view.text.choose(
					text.map { .text(text: $0) } ?? .command(command: command ?? ""))
			}

			AsyncFunction("startWriting") { (view: NoteField) in
				view.startWriting()
			}

			AsyncFunction("stopWriting") { (view: NoteField) in
				_ = view.text.resignFirstResponder()
			}

			AsyncFunction("showPicture") { (view: NoteField, name: String, location: String?) in
				view.text.pictures.locate(name, location)
			}

			AsyncFunction("wantMissingPictures") { (view: NoteField) in
				view.text.pictures.wantMissing()
			}

			AsyncFunction("showTop") { (view: NoteField) in
				view.text.setContentOffset(.zero, animated: false)
			}

			AsyncFunction("showLine") { (view: NoteField, number: Int) in
				view.text.showLine(number)
			}

			AsyncFunction("putCursor") { (view: NoteField, offset: Int) in
				view.text.selectedRange = NSRange(
					location: min(offset, view.text.textStorage.length), length: 0)
			}

			AsyncFunction("find") { (view: NoteField, query: String, steps: Int?) -> [String: Int] in
				let (current, total) = view.text.search(query, steps: steps)
				return ["current": current, "total": total]
			}
		}
	}
}

/// The note that a field shows. The field goes away with its screen, and the app still has to take the
/// last letters from it.
final class FieldNote: SharedObject {
	private var field: NoteField?
	private var onShown: () -> Void = {}

	override func sharedObjectDidRelease() {
		// A view has to go away on the main thread too.
		DispatchQueue.main.async {
			self.field?.text.close()
			self.field = nil
		}
	}

	func shownField() throws -> NoteField {
		guard let field else { throw FieldMissing() }
		return field
	}

	func vault(at location: String) throws -> OpenVault {
		guard let core = appContext?.moduleRegistry.get(moduleWithName: "PitayaCore")
			as? PitayaCoreModule
		else { throw Exceptions.AppContextLost() }
		return try core.openVaults.at(location)
	}

	func show(in field: NoteField) {
		guard self.field !== field else { return }
		self.field = field
		onShown()
		onShown = {}
	}

	func whenShown(_ answer: @escaping () -> Void) {
		if field == nil { onShown = answer } else { answer() }
	}
}

final class FieldMissing: Exception, @unchecked Sendable {
	override var reason: String { "The note has no field" }
}

final class ThemeMissing: Exception, @unchecked Sendable {
	override var reason: String { "The note has no theme" }
}

/// The text of a note, in the room that the screen gives it.
final class NoteField: ExpoView {
	let onEdit = EventDispatcher()
	let onWritingContext = EventDispatcher()
	let onLink = EventDispatcher()
	let onCopyCode = EventDispatcher()
	let onPictureWanted = EventDispatcher()
	let onPicturePasted = EventDispatcher()
	let onTyped = EventDispatcher()
	/// Never, because this system takes a long note at once.
	let onFilling = EventDispatcher()
	let onShortcut = EventDispatcher()
	let onScrolled = EventDispatcher()
	let text = NoteTextView()
	/// What the app shows above the text.
	private let above = UIView()
	/// The note holds this field, until the app took the last letters.
	weak var note: FieldNote?
	/// What the app calls the open note.
	var name = ""
	/// Whether the person asked to write before the text could take the keyboard.
	private var wantsToWrite = false

	required init(appContext: AppContext? = nil) {
		super.init(appContext: appContext)
		text.isEditable = false
		text.onEdit = { [weak self] isTyped in self?.onEdit(["isTyped": isTyped]) }
		text.onSaveWanted = { [weak self] number in
			self?.note?.emit(event: "saveWanted", payload: ["number": Int(number)])
		}
		text.onShortcut = { [weak self] command in self?.onShortcut(["command": command]) }
		text.onTextSetAside = { [weak self] in
			guard let self else { return }
			note?.emit(event: "textSetAside", payload: ["note": name])
		}
		text.onTextUnkept = { [weak self] text in
			guard let self else { return }
			note?.emit(event: "textUnkept", payload: ["note": name, "text": text])
		}
		text.onWritingContext = { [weak self] context in
			self?.onWritingContext(["context": "\(context)"])
		}
		text.onTyped = { [weak self] typed in self?.onTyped(typed?.fields ?? [:]) }
		text.onPicturePasted = { [weak self] picture in
			guard let note = self?.name else { return }
			DispatchQueue.global(qos: .userInitiated).async {
				guard let file = picture.save() else { return }
				let fields = [
					"note": note, "location": file.absoluteString, "mimeType": picture.mimeType,
				]
				DispatchQueue.main.async { self?.onPicturePasted(fields) }
			}
		}
		text.onLink = { [weak self] link in self?.onLink(link.fields) }
		text.onCopyCode = { [weak self] code in self?.onCopyCode(["code": code]) }
		text.pictures.onWanted = { [weak self] name in self?.onPictureWanted(["name": name]) }
		text.onScrolled = { [weak self] offset in
			self?.placeAbove()
			self?.onScrolled(["offset": Double(offset)])
		}
		text.onDragged = { [weak self] in self?.cancelTouchesOfApp() }
		addSubview(text)
		addSubview(above)
		// A finger on what stands above the text scrolls too.
		addGestureRecognizer(text.panGestureRecognizer)
	}

	override func mountChildComponentView(_ childComponentView: UIView, index: Int) {
		above.insertSubview(childComponentView, at: index)
	}

	override func unmountChildComponentView(_ childComponentView: UIView, index: Int) {
		childComponentView.removeFromSuperview()
	}

	override func layoutSubviews() {
		super.layoutSubviews()
		text.frame = bounds
		placeAbove()
	}

	func setSpaceAbove(_ height: CGFloat) {
		text.spaceAbove = height
		placeAbove()
	}

	private func placeAbove() {
		above.frame = CGRect(
			x: 0, y: -text.contentOffset.y, width: bounds.width, height: text.spaceAbove)
	}

	/// React Native does not hear of a gesture inside its views, and would take the end of a scroll for
	/// a tap.
	private func cancelTouchesOfApp() {
		var view: UIView? = self
		while let current = view {
			for gesture in current.gestureRecognizers ?? []
			where NSStringFromClass(type(of: gesture)) == "RCTSurfaceTouchHandler" {
				gesture.isEnabled = false
				gesture.isEnabled = true
			}
			view = current.superview
		}
	}

	func setTheme(_ theme: NoteTheme) {
		var community: CommunityTheme?
		if let manifest = theme.manifest, let stylesheet = theme.stylesheet {
			community = CommunityTheme(manifest: manifest, stylesheet: stylesheet)
		}
		let look = NoteLook(
			appearance: theme.appearance, community: community, isDark: theme.isDark,
			isSource: theme.isSource, callouts: theme.callouts)
		text.setSheet(NoteSheet(look: look, pictures: text.pictures))
	}

	/// Without it the text takes neither the cursor nor the keyboard.
	func setWritable(_ isWritable: Bool) {
		if !isWritable { _ = text.resignFirstResponder() }
		text.isEditable = isWritable
		if isWritable, wantsToWrite { startWriting() }
	}

	func startWriting() {
		wantsToWrite = !text.isEditable
		if !wantsToWrite { _ = text.becomeFirstResponder() }
	}
}

extension TypedStart {
	fileprivate var fields: [String: Any] {
		switch self {
		case .command(let query): ["kind": "command", "query": query]
		case .link(let target): ["kind": "link", "query": target]
		case .tag(let query): ["kind": "tag", "query": query]
		}
	}
}

extension NoteLink {
	fileprivate var fields: [String: Any] {
		switch self {
		case .web(let address): ["kind": "web", "address": address]
		case .app(let address): ["kind": "app", "address": address]
		case .refused: ["kind": "refused"]
		case .tag(let tag): ["kind": "tag", "tag": tag]
		case .file(let target, let isWiki): ["kind": "file", "link": target, "isWiki": isWiki]
		}
	}
}
