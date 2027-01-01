export type HostErrorCode =
	| "permission-denied"
	| "not-found"
	| "already-exists"
	| "invalid"
	| "unsupported"
	| "conflict"
	| "failed"

export interface HostFailure {
	code: HostErrorCode
	message: string
}

export type HostResult = { ok: unknown } | { error: HostFailure }

/** Everything the guest needs from the platform that embeds it. Every platform implements this. */
export interface GuestHost {
	/** Answers from a host snapshot without waiting for I/O. The answer is a JSON `HostResult`. */
	query(message: string): string
	/** Starts work that the host settles later with a `reply` message carrying the same id. */
	request(id: number, message: string, body?: ArrayBuffer): void
	emit(message: string): void
	setTimer(id: number, delay: number): void
	clearTimer(id: number): void
	now(): number
	randomBytes(length: number): ArrayBuffer
	/**
	 * The arithmetic under `crypto`. `operation` is a JSON `CryptoOperation`, and `data` has its parts
	 * one after another. It throws an `OperationError` when the data does not fit.
	 */
	compute(operation: string, data: ArrayBuffer): ArrayBuffer
	/** Present when the engine has no `Intl` of its own. */
	intl?: IntlHost
	/**
	 * Sends a serialized value to a worker, or with 0 from a worker to its owner. It arrives as a
	 * `message` whose body is the value.
	 */
	postMessage(to: number, data: ArrayBuffer): void
	/** Runs a classic script in the global scope. */
	evaluate(source: string, url: string): void
	/**
	 * Evaluates the plugin's bundle as the body of `(function (module, exports, require) { ... })`.
	 * A worker has no bundle.
	 */
	loadPlugin?(): PluginFactory
}

export interface IntlHost {
	language: string
	/** Evaluates the bundle of `src/intl`. */
	load(): InstallIntl
	/** `options` is a JSON `CollatorOptions` without missing members. */
	createCollator(locale: string, options: string): CompareText
}

export type InstallIntl = (host: IntlHost, timeZone: string) => typeof Intl

export type CompareText = (left: string, right: string) => number

export interface CollatorOptions {
	usage?: "sort" | "search"
	sensitivity?: "base" | "accent" | "case" | "variant"
	ignorePunctuation?: boolean
	numeric?: boolean
	caseFirst?: "upper" | "lower" | "false"
}

export type PluginFactory = (
	module: { exports: unknown },
	exports: unknown,
	require: (id: string) => unknown,
) => void

export type PluginKind = "obsidian" | "pitaya"

export interface PluginManifest {
	id: string
	name: string
	version: string
	/** Only of Pitaya plugins. Those of Obsidian have `minAppVersion`. */
	requires?: string
	minAppVersion?: string
	author: string
	description: string
	website?: string
	authorUrl?: string
	isDesktopOnly?: boolean
	dir?: string
	permissions?: readonly string[]
}

export interface PlatformInfo {
	os: "macos" | "windows" | "linux" | "ios" | "android"
	/** The processor's name as compilers write it, such as `aarch64` or `x86_64`. */
	architecture: string
	formFactor: "desktop" | "phone" | "tablet"
	language: string
	/** An IANA name. */
	timeZone: string
	appVersion: string
	obsidianVersion: string
	vaultName: string
	/** The absolute path of the vault's folder, where the platform has one. */
	vaultPath: string | null
	darkMode: boolean
	viewport: { width: number; height: number; pixelRatio: number }
}

export type BootOptions =
	| { kind: PluginKind; manifest: PluginManifest; platform: PlatformInfo; styles: string | null }
	| { kind: "worker"; name: string; url: string; platform: PlatformInfo }

/**
 * Numbers are lengths in the body, except `limit`. A range leaves out its last key. The answers are
 * the length of a value or `null` for `get`, a number for `count`, the lengths of each key and value
 * for `scan`, and `null` for the others.
 */
export type DatabaseOperation =
	| { op: "get" | "delete"; key: number }
	| { op: "put"; key: number; value: number }
	| { op: "delete-range" | "count"; from: number; to: number }
	| {
			op: "scan"
			from: number
			to: number
			reverse: boolean
			limit: number
			values: boolean
	  }

export type HashName = "md5" | "sha1" | "sha224" | "sha256" | "sha384" | "sha512"

export type AesMode = "cbc" | "gcm" | { ctr: { counter: number } }

/** The parts are named in their order. Those with a length come first, and the last is the rest. */
export type CryptoOperation =
	| { op: "digest"; hash: HashName }
	/** The key, then the message. */
	| { op: "hmac"; hash: HashName; key: number }
	/** The salt, then the password. `length` counts bytes. */
	| { op: "pbkdf2"; hash: HashName; salt: number; iterations: number; length: number }
	/** The salt, the info, then the key. */
	| { op: "hkdf"; hash: HashName; salt: number; info: number; length: number }
	/** The key, the vector, the additional data, then the text. */
	| {
			op: "aes"
			cipher: AesMode
			encrypt: boolean
			key: number
			vector: number
			additional: number
	  }

export interface VaultEntry {
	path: string
	kind: "file" | "folder"
	ctime: number
	mtime: number
	size: number
}

export type VaultChange =
	| { type: "created"; entry: VaultEntry }
	| { type: "modified"; entry: VaultEntry }
	| { type: "deleted"; path: string }
	| { type: "renamed"; from: string; entry: VaultEntry }

export interface EditorState {
	path: string | null
	version: number
	text: string
	selections: { anchor: number; head: number }[]
	focused: boolean
}

export type EditorCommand = "focus" | "blur" | "undo" | "redo"

export interface EditorEdit {
	version: number
	changes: { from: number; to: number; insert: string }[]
	selections: { anchor: number; head: number }[] | null
}

export interface WorkspaceState {
	activeFile: string | null
	openFiles: string[]
}

export interface Bookmark {
	path: string
	addedAt: number
}

export interface DomEventInit {
	type: string
	node: number
	value?: string
	/** Counts what the user did to the value of this node, so that late answers can be told. */
	revision?: number
	checked?: boolean
	/** What a text field has selected now. */
	selection?: [start: number, end: number]
	[property: string]: unknown
}

export type ShownMenuEntry =
	| {
			type: "item"
			index: number
			title: string
			icon: string | null
			checked: boolean
			disabled: boolean
			warning: boolean
	  }
	| { type: "heading"; title: string }
	| { type: "separator" }

export interface MenuInfo {
	id: number
	x: number
	y: number
	entries: ShownMenuEntry[]
}

export type LifecycleMethod =
	| "load"
	| "enable"
	| "openSettings"
	| "closeSettings"
	| "disable"
	| "openView"
	| "renderSection"
	| "releaseSection"
	| "suggest"
	| "chooseSuggestion"
	| "fileMenu"
	| "editorMenu"
	| "closeMenu"
	| "runCommand"
	| "unavailableCommands"
	| "setSetting"
	| "replaceTexts"
	| "findFolds"
	| "encodeProperty"

export type HostMessage =
	| { type: "call"; id: number; method: LifecycleMethod; args: Record<string, unknown> }
	| { type: "reply"; id: number; result: HostResult }
	| { type: "vault"; change: VaultChange }
	| { type: "metadata"; path: string }
	| { type: "active-file"; path: string | null }
	| { type: "editor-changed"; edited: boolean }
	| { type: "layout-changed" }
	| { type: "layout-ready"; isOpening: boolean }
	/** The user followed a link to a plugin's `action`. */
	| { type: "link-opened"; action: string; parameters: Record<string, string> }
	| { type: "theme"; name: string; darkMode: boolean }
	| { type: "bookmarks"; bookmarks: Bookmark[] }
	| { type: "dom-event"; event: DomEventInit }
	/** What a worker posted, or its owner when `from` is 0. The value is the body. */
	| { type: "message"; from: number }
	| { type: "worker-failed"; id: number; failure: GuestFailure }
	/** `reason` is `null` when the worker closed itself. */
	| { type: "worker-stopped"; id: number; reason: string | null }
	/** The first message that a worker gets. */
	| { type: "run-script"; source: string; url: string }
	| { type: "viewport"; width: number; height: number; pixelRatio: number }
	/** The user closed the pane of a leaf. */
	| { type: "leaf-closed"; id: string }
	/** The pane of a leaf is on the screen for the first time. */
	| { type: "leaf-shown"; id: string }
	/** The user went to the pane of a leaf. */
	| { type: "leaf-focused"; id: string }

/** Events that a plugin only receives with a permission. */
export type EventTopic = "vault" | "active-file" | "theme" | "bookmarks"

export type Query =
	| { type: "vault.entries" }
	| { type: "metadata.file"; path: string }
	| { type: "metadata.links" }
	| { type: "link.target"; link: string; source: string }
	| { type: "link.text"; path: string }
	| { type: "metadata.tags" }
	| { type: "editor.state" }
	| { type: "editor.edit"; edit: EditorEdit }
	| { type: "editor.insert"; text: string; replaceSelection: boolean }
	/** Focus and history of the active editor. The answer to all of them is `null`. */
	| { type: "editor.command"; command: EditorCommand }
	| { type: "editor.reveal"; from: number; to: number; center: boolean }
	/** The names that `setIcon` draws without a plugin's help. */
	| { type: "icons.names" }
	| { type: "workspace.state" }
	| { type: "theme.name" }
	| { type: "bookmarks.list" }
	| { type: "events.subscribe"; topic: EventTopic }
	| { type: "layout.boxes"; nodes: number[] }
	| { type: "plugins.enabled" }
	| { type: "secret.get"; id: string }
	| { type: "secret.set"; id: string; secret: string }
	| { type: "secret.ids" }
	| { type: "storage.get"; key: string }
	| { type: "storage.set"; key: string; value: string | null }
	| { type: "storage.keys" }
	/** `language` is `null` for a processor of every section. */
	| { type: "processor.add"; id: number; language: string | null; sortOrder: number }
	/** The application's CSS and the theme's, one text for each sheet. */
	| { type: "theme.sheets" }
	/** The text of a computed longhand or custom property. The answer is `null` for other names. */
	| { type: "style.property"; node: number; name: string }
	| { type: "style.names" }
	/** Where a section of `renderSection` is in its note now. The answer is a `SectionInfo` or `null`. */
	| { type: "section.info"; id: number }
	| { type: "worker.start"; id: number; url: string; name: string; source: string }
	| { type: "worker.terminate"; id: number }

/** Milliseconds since the Unix epoch. `null` leaves the time to the host. */
export interface FileTimes {
	ctime: number | null
	mtime: number | null
}

export type Request =
	| { type: "vault.read"; path: string }
	| { type: "vault.read-binary"; path: string }
	| { type: "vault.write"; path: string; text: string; mode: WriteMode; times: FileTimes }
	| { type: "vault.write-binary"; path: string; mode: WriteMode; times: FileTimes }
	| { type: "vault.create-folder"; path: string }
	| { type: "vault.rename"; from: string; to: string }
	/** Changes the links in other notes too. */
	| { type: "vault.move"; from: string; to: string }
	| { type: "vault.delete"; path: string; to: "system-trash" | "vault-trash" | "nowhere" }
	| { type: "vault.stat"; path: string }
	| { type: "vault.list"; path: string }
	| { type: "data.read"; name: string }
	| { type: "data.write"; name: string; text: string }
	| { type: "data.delete"; name: string }
	| { type: "settings.read" }
	| { type: "settings.write"; values: Record<string, unknown> }
	/**
	 * The ordered store under `indexedDB`, one for each plugin. The answer comes when the
	 * transaction can start: after every writing one that was asked for earlier, from any runtime.
	 */
	| { type: "database.begin"; transaction: number; write: boolean }
	/** The body has the keys and values one after another, and so has the body of the answer. */
	| { type: "database.run"; transaction: number; operations: DatabaseOperation[] }
	| { type: "database.finish"; transaction: number; commit: boolean }
	| {
			type: "http"
			url: string
			method: string
			headers: Record<string, string>
	  }
	| { type: "markdown.render"; markdown: string; sourcePath: string }
	| { type: "workspace.open-file"; path: string; target: OpenTarget; newTab: boolean }
	| {
			type: "workspace.open-markdown"
			title: string
			content: string
			target: OpenTarget
			newTab: boolean
	  }
	/** `null` toggles. The answer is the bookmark, or `null` when there is none now. */
	| { type: "bookmarks.set"; path: string; bookmarked: boolean | null }
	| { type: "clipboard.read" }
	| { type: "clipboard.write"; text: string }
	| { type: "open-external"; url: string }
	| { type: "notification.permission" }
	| { type: "notification.send"; notification: Record<string, unknown> }

export type WriteMode = "create" | "replace" | "upsert" | "append"

export interface CommandInfo {
	id: string
	name: string
	icon: string | null
	hotkeys: { modifiers: string[]; key: string }[]
}

export interface MenuEntry {
	id: number
	title: string
	icon: string | null
	section: string | null
	checked: boolean | null
	disabled: boolean
	separator: boolean
}

export type LeafSide = "main" | "left" | "right"

/** A pane that shows a plugin's view. `node` is the view's root in the plugin DOM. */
export interface LeafInfo {
	id: string
	side: LeafSide
	viewType: string
	title: string
	icon: string
	node: number
	active: boolean
	/** The file that the view is about. */
	file: string | null
	/** Where a tab goes that is new. The active pane when it is left out. */
	target?: OpenTarget
	/** Whether it takes the place of the tab that shows its file. */
	replacesFile?: boolean
}

/** The whole text of a note, and the lines of a section in it. Lines count from zero. */
export interface SectionInfo {
	text: string
	lineStart: number
	lineEnd: number
}

/** What a note stores for a value of a property, or why the value cannot be used. */
export type EncodedProperty = { valid: unknown } | { invalid: string }

/** What a plugin folds in a note, as the line that stays and the last one that hides. They count from one. */
export interface FoundFolds {
	folds: [number, number][]
	/** The line to go on from, while there are more. */
	next: number | null
}

/** A part of a text that shows with one look. */
export interface TextRun {
	text: string
	className?: string
	href?: string
	isCode?: boolean
}

/**
 * How what is from `from` to `to` shows, in UTF-16 code units: as another text, with classes, or as
 * several runs one after the other.
 */
export interface TextReplacement {
	from: number
	to: number
	shown: { text: string } | { className: string } | { runs: TextRun[] }
	/** Of two that overlap the one that starts first shows. This decides when they start together. */
	priority: number
}

export type OpenTarget = "active" | "left" | "right" | "top" | "bottom"

export interface GuestFailure {
	name: string
	message: string
	stack: string | null
	/** The missing API that the error names, or the last one the plugin touched before it. */
	missingApi: string | null
}

export type ViewContent =
	| { status: "loading" }
	/** A `ViewDescriptor` of the API for plugins. */
	| { status: "ready"; descriptor: unknown }
	| { status: "failed"; message: string }

export interface StatusItemInfo {
	id: string
	side: "left" | "right"
	text?: string
	icon?: string
	tooltip?: string
	/** What `runCommand` runs when a person presses the item. */
	command?: string
}

export type GuestMessage =
	| { type: "result"; id: number; ok: unknown }
	| { type: "result"; id: number; error: GuestFailure }
	| { type: "dom"; ops: (number | string)[] }
	| { type: "command-added"; command: CommandInfo }
	| { type: "command-removed"; id: string }
	| { type: "ribbon-added"; icon: string; title: string; node: number }
	| { type: "status-bar-added"; node: number; side?: "left" | "right" }
	| { type: "setting-tab-added"; name: string }
	| { type: "settings-requested" }
	| { type: "layout-observed"; isObserving: boolean }
	| { type: "link-handler-added"; action: string }
	| { type: "view-added"; viewType: string }
	| { type: "view-removed"; viewType: string }
	| { type: "extensions-added"; extensions: string[]; viewType: string }
	| { type: "processor-removed"; id: number }
	| { type: "suggests-added" }
	| { type: "adds-to-menu"; menu: "file" | "editor" }
	| { type: "menu-shown"; menu: MenuInfo }
	| { type: "leaf-opened"; leaf: LeafInfo }
	| { type: "leaf-revealed"; id: string }
	| { type: "leaf-closed"; id: string }
	/** A phone draws the views of a plugin itself, and gets these instead of leaves and nodes. */
	| { type: "view-requested"; view: string; target?: OpenTarget }
	| { type: "modal-opened"; id: string; view: string; title: string }
	| { type: "view-changed"; id: string; content: ViewContent }
	| { type: "view-closed"; id: string }
	| { type: "status-items-changed"; items: StatusItemInfo[] }
	| { type: "contributions"; contributions: unknown }
	/** What `replaceTexts` answers is different from now on. It is not asked while no rule is on. */
	| { type: "text-rules-changed"; areOn: boolean }
	/** A section that had not changed when it was rendered did so later. */
	| { type: "section-changed"; id: number }
	/** The plugin answers `findFolds` from now on. */
	| { type: "folds-added" }
	/** A command that something of the plugin ran failed. The user learns about it. */
	| { type: "command-failed"; name: string; reason: string }
	| { type: "notice"; id: number; text: string; duration: number }
	| { type: "notice-hidden"; id: number }
	| { type: "missing-api"; name: string }
	| { type: "error"; failure: GuestFailure }
	| { type: "console"; level: ConsoleLevel; text: string }
	/** A worker ends itself after the current turn. */
	| { type: "close" }

export type ConsoleLevel = "debug" | "info" | "warn" | "error"

export interface Guest {
	dispatch(message: string, body?: ArrayBuffer): void
	fireTimer(id: number): void
	/** Emits the mutations made since the last flush. Hosts call it once per turn. */
	flush(): void
	reportError(error: unknown): void
}

/** The bundle evaluates to this function. */
export type BootGuest = (host: GuestHost, options: string) => Guest
