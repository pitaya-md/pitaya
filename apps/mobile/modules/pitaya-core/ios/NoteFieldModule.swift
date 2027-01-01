import ExpoModulesCore
import UIKit

struct NoteTheme: Record {
	@Field var appearance = "{}"
	@Field var manifest: String?
	@Field var stylesheet: String?
	@Field var isDark = false
	@Field var isSource = false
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

		View(NoteField.self) {
			Events(
				"onEdit", "onWritingContext", "onLink", "onCopyCode", "onPictureWanted",
				"onPicturePasted", "onTyped", "onSaveWanted", "onTextSetAside",
				"onTextUnkept", "onShortcut", "onFilling")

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

			AsyncFunction("open") { (view: NoteField, name: String, source: String) in
				view.name = name
				try view.text.open(source)
			}

			AsyncFunction("share") {
				(view: NoteField, vault: String, path: String, id: String, name: String) in
				guard let core = view.appContext?.moduleRegistry.get(moduleWithName: "PitayaCore")
					as? PitayaCoreModule
				else { throw Exceptions.AppContextLost() }
				let open = try core.openVaults.at(vault)
				try view.text.share { note, listener in
					try open.shareNote(path: path, note: note, id: id, name: name, listener: listener)
				}
			}

			AsyncFunction("close") { (view: NoteField, version: Int?) -> Bool in
				view.text.close(version: version.map(UInt32.init))
			}

			AsyncFunction("read") { (view: NoteField) -> [String: Any]? in
				view.text.read().map { note, cursor, saved in
					[
						"text": note.front + note.text, "start": note.front.utf16.count,
						"version": Int(note.version), "typedVersion": Int(note.typedVersion),
						"cursor": cursor, "mayWrite": saved?.mayWrite ?? true,
						"leavesStamps": saved?.leavesStamps ?? false,
					]
				}
			}

			AsyncFunction("catchUp") { (view: NoteField) in
				view.text.takeTurn(isLast: true)
			}

			AsyncFunction("noteIsSaved") { (view: NoteField, number: Int) in
				view.text.noteIsSaved(UInt32(number))
			}

			AsyncFunction("reload") { (view: NoteField, source: String, version: Int) -> Int? in
				try view.text.reload(source, version: UInt32(version)).map(Int.init)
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

			AsyncFunction("insert") { (view: NoteField, text: String) in
				view.text.insertInNote(text)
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

			AsyncFunction("showLine") { (view: NoteField, number: Int) in
				view.text.showLine(number)
			}

			AsyncFunction("find") { (view: NoteField, query: String, steps: Int?) -> [String: Int] in
				let (current, total) = view.text.search(query, steps: steps)
				return ["current": current, "total": total]
			}
		}
	}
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
	let onSaveWanted = EventDispatcher()
	let onTextSetAside = EventDispatcher()
	let onTextUnkept = EventDispatcher()
	/// Never, because this system takes a long note at once.
	let onFilling = EventDispatcher()
	let onShortcut = EventDispatcher()
	let text = NoteTextView.make()
	/// What the app calls the open note.
	var name = ""
	/// Whether the person asked to write before the text could take the keyboard.
	private var wantsToWrite = false

	required init(appContext: AppContext? = nil) {
		super.init(appContext: appContext)
		text.isEditable = false
		text.onEdit = { [weak self] isTyped in self?.onEdit(["isTyped": isTyped]) }
		text.onSaveWanted = { [weak self] number in self?.onSaveWanted(["number": Int(number)]) }
		text.onShortcut = { [weak self] command in self?.onShortcut(["command": command]) }
		text.onTextSetAside = { [weak self] in
			guard let self else { return }
			onTextSetAside(["note": name])
		}
		text.onTextUnkept = { [weak self] text in
			guard let self else { return }
			onTextUnkept(["note": name, "text": text])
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
		addSubview(text)
	}

	override func layoutSubviews() {
		super.layoutSubviews()
		text.frame = bounds
	}

	func setTheme(_ theme: NoteTheme) {
		var community: CommunityTheme?
		if let manifest = theme.manifest, let stylesheet = theme.stylesheet {
			community = CommunityTheme(manifest: manifest, stylesheet: stylesheet)
		}
		let look = NoteLook(
			appearance: theme.appearance, community: community, isDark: theme.isDark,
			isSource: theme.isSource)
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
