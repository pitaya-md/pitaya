import type {
	AccountDevice,
	ConflictTexts,
	DeletedFileInfo,
	InvitePreview,
	NoteSyncMetadata,
	SyncActivity,
	SyncPreferences,
	SyncStatus,
	VaultGroup,
	VaultPeople,
	VersionInfo,
} from "@pitaya/platform"
import type {
	PluginContextMenuItemContribution,
	PluginManifest,
	PluginSettingsSchema,
	PluginSidebarItemContribution,
	PluginViewContribution,
	ViewDescriptor,
} from "@pitaya.md/api"
import { type EventSubscription, requireOptionalNativeModule } from "expo"

export interface NoteSummary {
	path: string
	title: string
	/** Empty at the top of the vault. */
	folder: string
	/** Milliseconds since 1970. */
	modified: number
	/** The first line with text, without marks of Markdown. Empty when the note has none. */
	firstLine: string
}

export type AccountPlan = "free" | "dragon" | "unknown"

export interface Account {
	userId: string
	email: string
	displayName: string | null
	/** Without them a private vault stays closed until the person enters the password. */
	hasKeys: boolean
}

/** A note of a vault that everyone with its link can read. */
export interface PublicNote {
	id: string
	path: string
	/** It opens the note, so it goes into no log. `null` when this version cannot make it. */
	link: string | null
}

export type TemplateKind = "note" | "database"

/** The members of the vault or one group of them, everyone with the link, or the Marketplace. */
export type TemplateAudience = "team" | "link" | "market"

export interface SharedTemplate {
	id: string
	kind: TemplateKind
	audience: TemplateAudience
	groupId: string | null
	groupName: string | null
	ownerName: string
	name: string
	description: string
	/** Goes up with every new content. */
	version: number
	/** Only a template for people outside of the vault has one. */
	link: string | null
	updatedAt: string
}

export interface NewTemplate {
	kind: TemplateKind
	audience: TemplateAudience
	/** Only for the team. */
	groupId: string | null
	name: string
	description: string
	includesSamples: boolean
	content: string
}

/** A template that everyone can use. A stranger wrote all of it. */
export interface PublicTemplate {
	slug: string
	kind: TemplateKind
	name: string
	description: string
	ownerName: string
	version: number
	fileCount: number
	updatedAt: string
}

/** Who can read the content of a vault: the server too, or only its members. */
export type Protection = "standard" | "private"

/**
 * `locked` needs `unlockKeys` first, `waiting` needs another member to share the key, and `lost`
 * means that nobody can open the content any more.
 */
export type VaultAccess = "open" | "locked" | "waiting" | "lost"

export interface ServerVault {
	id: string
	name: string
	role: "owner" | "admin" | "editor" | "viewer" | "guest" | "unknown"
	protection: Protection
	access: VaultAccess
	teamId: string | null
	memberCount: number | null
	noteCount: number | null
}

export interface VaultIdentity {
	id: string
	/** `null` when the vault is called like its folder. */
	name: string | null
}

/** A file or folder. Paths are relative to the vault, and times in milliseconds since 1970. */
export interface VaultEntry {
	path: string
	/** The path as the disk spells it, when that is not `path`. Only `vaultEntries` tells. */
	diskPath: string | null
	isFolder: boolean
	size: number
	modified: number
	created: number
}

/** A note that a search finds. `folder` is empty at the top of the vault. */
export interface FoundNote {
	path: string
	title: string
	folder: string
	/** How often its text has what was searched, also past the passages. */
	matches: number
	passages: Passage[]
}

/** A part of a text without most marks of Markdown. */
export interface Passage {
	/** Counts from zero, after the properties of the note. */
	line: number
	parts: { text: string; isMatch: boolean }[]
}

/** What finishes the text that a person types in a note. */
export interface NoteSuggestion {
	parts: { text: string; isMatch: boolean }[]
	/** The folder of a note, the level of a heading, or how many notes have a tag. */
	detail: string | null
	icon: string | null
	/** What takes the place of the typed text, or `null` when a command does. */
	text: string | null
	command: string | null
}

/** A tag in lower case and without `#`. `work/project` also gives `work`. */
/** A color that the menus offer for a tag. */
export interface TagColor {
	name: string
	color: string
}

export interface VaultTag {
	tag: string
	/** How many notes have exactly this tag. */
	notes: number
	/** How many have this tag or one below it. */
	notesWithin: number
}

export interface TaggedNote {
	path: string
	tags: string[]
}

/** Another note with links to a note. `passage` is the line of the first one. */
export interface Backlink {
	path: string
	title: string
	passage: string
}

/** What a link to a file of the vault leads to. */
export interface LinkEnd {
	/**
	 * The file, or the one that a new note would be. `null` when there is no such file and it would
	 * not be a note.
	 */
	path: string | null
	isMissing: boolean
	/** The line of the heading or block that the link names, in the text after the frontmatter. */
	line: number | null
}

/** How many notes have a property, and how many have each of its texts. */
export interface PropertyUse {
	notes: number
	values: Record<string, number>
}

/** `revision` is the BLAKE3 hash of the bytes on the disk. */
export interface TextFile {
	text: string
	revision: string
	size: number
	modified: number
	created: number
}

/** Why a note got another text. */
export type ChangeReason = "edit" | "external" | "restore"

/** Why the app writes a note. */
export type NoteWrite = "created" | "duplicated" | "saved"

/** A text that a note had until `saved`. `hash` is the start of its revision. */
export interface KeptVersion {
	id: string
	saved: number
	reason: ChangeReason
	size: number
	hash: string
}

/** The `code` of the errors of the core. */
export type Problem =
	| "badAddress"
	| "offline"
	| "busy"
	| "signedOut"
	| "signInExpired"
	| "wrongPassword"
	| "wrongRecoveryKey"
	| "keysLocked"
	| "noAccess"
	| "planLimit"
	| "tooManyVaults"
	| "tooManyDevices"
	| "serverTooOld"
	| "notFound"
	| "missing"
	| "alreadyExists"
	| "vault"
	| "other"

/** Something that this app or sync changed in the vault. */
export type CoreFileChange =
	| { kind: "created" | "deleted"; path: string }
	| { kind: "modified"; path: string; entry: VaultEntry | null }
	| { kind: "renamed"; from: string; path: string }

export type SyncEvent =
	| ({ type: "status" } & SyncStatus)
	/** `activities` are the new ones, the oldest first. */
	| { type: "details"; conflicts: string[]; activities: SyncActivity[] }
	| { type: "files"; changes: CoreFileChange[] }
	/** Sync waits until the app has saved this note and said so with `setUnsavedNotes`. */
	| { type: "save"; note: string }
	/** A rename changed what is excluded. The app has to store it. */
	| { type: "preferences"; preferences: SyncPreferences }

/** What plugins learn about the phone. */
export interface PluginPhone {
	isAndroid: boolean
	isTablet: boolean
	language: string
	timeZone: string
	appVersion: string
	viewport: { width: number; height: number; pixelRatio: number }
}

/** What decides whether plugins may run. */
export interface PluginRules {
	allowsPlugins: boolean
	blocked: BlockedItem[]
}

/** What is on the screen, with paths inside the vault. */
export interface PluginScreen {
	activeFile: string | null
	openFiles: string[]
	theme: string
	isDark: boolean
}

/** What a plugin that runs adds to the screens. */
export interface PluginContributed {
	settings: PluginSettingsSchema
	contextMenuItems: PluginContextMenuItemContribution<string>[]
	views: Pick<PluginViewContribution<string, never>, "id" | "label" | "icon" | "location">[]
	sidebarItems: PluginSidebarItemContribution<string>[]
	/** For `noteTheme` of a note field. */
	callouts?: unknown[]
}

export interface PluginStatusItem {
	id: string
	text: string | null
	tooltip: string | null
	icon: string | null
	command: string | null
	isLeft: boolean
}

/** A plugin of the vault. */
export interface VaultPlugin {
	manifest: PluginManifest
	isOn: boolean
	isRunning: boolean
	/**
	 * What the person has not agreed to yet, for a plugin that is on. It is empty when they agreed to
	 * nothing so far.
	 */
	waitsFor: string[] | null
	/** Why it does not run. */
	problem: string | null
	contributed: PluginContributed | null
	/** Their ids begin with the one of the plugin. `hotkey` is like `Mod+Shift+K`. */
	commands: { id: string; name: string; icon: string | null; hotkey: string | null }[]
	statusItems: PluginStatusItem[]
}

export interface PluginsState {
	plugins: VaultPlugin[]
	/** Folders without a plugin that Pitaya can read. */
	broken: { id: string; reason: string }[]
	/** The types of properties that the running plugins add. */
	propertyTypes: PluginPropertyType[]
}

export interface PluginPropertyType {
	/** As the schema of the vault names it, such as `rating:stars`. */
	kind: string
	name: string
	/** The type whose controls show it. */
	base: string
}

/** `null` for a plugin without settings, or one that is off. */
export type PluginSettings = {
	schema: PluginSettingsSchema
	values: Record<string, unknown>
} | null

export type PluginViewContent =
	| { status: "loading" }
	| { status: "ready"; descriptor: ViewDescriptor }
	| { status: "failed"; message: string }

/** What a plugin asks the app for, by the name of the question. */
export interface PluginQuestions {
	/** The note on the screen, or `null`. Offsets count UTF-16 code units. */
	note: { details: null; answer: { path: string; text: string; from: number; to: number } | null }
	insertText: { details: { text: string; replaces: boolean }; answer: null }
	/** Puts the text that waits on the disk, before a plugin changes a file. */
	saveNotes: { details: null; answer: null }
	openFile: { details: { path: string }; answer: null }
	openMarkdown: { details: { title: string; content: string }; answer: null }
	readClipboard: { details: null; answer: string }
	writeClipboard: { details: { text: string }; answer: null }
	openExternal: { details: { url: string }; answer: null }
	notificationPermission: {
		details: null
		answer: "granted" | "denied" | "prompt" | "unsupported"
	}
	notify: {
		details: { plugin: string; title: string; body: string | null; details: unknown }
		answer: null
	}
}

type PluginQuestion = {
	[What in keyof PluginQuestions]: {
		type: "asked"
		id: number
		what: What
		details: PluginQuestions[What]["details"]
	}
}[keyof PluginQuestions]

export type PluginEvent =
	/** `pluginState` answers something else now. */
	| { type: "changed" }
	/** Waits for `answerPlugin`. */
	| PluginQuestion
	| { type: "bookmarksChanged" }
	| { type: "viewRequested"; plugin: string; view: string }
	| { type: "modalOpened"; plugin: string; id: string; view: string; title: string | null }
	| { type: "viewChanged"; plugin: string; id: string; content: PluginViewContent }
	| { type: "viewClosed"; plugin: string; id: string }
	| { type: "commandFailed"; plugin: string; name: string; reason: string }
	/** Like the one of sync, for the time that sync is off. */
	| { type: "files"; changes: CoreFileChange[] }

/** What someone can do in a vault that they are invited to. */
export type InviteRole = "admin" | "editor" | "viewer" | "guest"

/** What the manifest of a community theme says. */
export interface ThemeManifest {
	id: string
	/** What the settings call the theme. */
	name: string
	displayName: string
	version: string
	/** The paths of both stylesheets, inside of the folder of the theme. */
	light: string
	dark: string
}

export type MarketplaceKind = "plugin" | "theme"
export type MarketplaceOrder = "downloads" | "recent" | "name"

/** A plugin or theme that is in a vault, as its manifest says. */
export interface InstalledItem {
	id: string
	name: string
	author: string
	description: string
	version: string
	/** What the settings call a theme. `null` for a plugin. */
	theme: string | null
}

/** The version that the marketplace checked. */
export interface ItemListing {
	version: string
	/** The page of the repository. */
	source: string
	/** The version of Pitaya that it needs. */
	requires: string
	isSupported: boolean
	/** What a plugin asks for, in plain words. */
	permissions: string[]
	/** Milliseconds since 1970. */
	published: number
	downloads: number
	/** Whether the author still has the files. */
	isAvailable: boolean
}

export interface MarketplaceItem {
	id: string
	name: string
	author: string
	description: string
	/** `null` for what is only in the vault. */
	listing: ItemListing | null
	installed: InstalledItem | null
	/** The version to update to. */
	update: string | null
	/** Whether the version in the list can be installed. */
	canInstall: boolean
	/** Why the installed version is blocked, or why nothing can be installed. */
	refusal: string | null
	/** What was taken back of an item that is not blocked itself. */
	takenBack: { versions: string[]; reason: string }[]
}

export interface MarketplaceGroup {
	kind: "updates" | "installed" | "available"
	items: MarketplaceItem[]
}

/** A plugin or theme that must not run. `versions` is `null` when that is so for all of them. */
export interface BlockedItem {
	id: string
	reason: string
	versions: string[] | null
}

/**
 * Every `server` is an address, and each keeps its own account. Every `vault` is where its folder is
 * on the disk, not a URI, and stays open after the first call.
 */
export interface PitayaCoreModule {
	/** The notes that changed last, the newest first. */
	recentNotes(vault: string, limit: number): Promise<NoteSummary[]>

	vaultIdentity(vault: string): Promise<VaultIdentity>
	setVaultName(vault: string, name: string | null): Promise<void>
	/** Every file and folder that the app shows, each folder before what is in it. */
	vaultEntries(vault: string): Promise<VaultEntry[]>
	/** What is directly in a folder, hidden or not. */
	listFolder(vault: string, folder: string): Promise<VaultEntry[]>
	statEntry(vault: string, path: string): Promise<VaultEntry>
	readText(vault: string, path: string): Promise<TextFile>
	/** `null` for a file that cannot be read. */
	readTexts(vault: string, paths: string[]): Promise<(TextFile | null)[]>
	readBytes(vault: string, path: string): Promise<Uint8Array>
	/**
	 * Writes whatever the file had, and creates it with its folders. The history of a note keeps the
	 * text that it had, or only some of these texts when a person `isTyping`.
	 */
	writeText(vault: string, path: string, text: string, isTyping: boolean): Promise<TextFile>
	/**
	 * Writes a text made from `base`. Returns whether the file still had that text, and writes
	 * nothing when it did not. Creates a file that is missing when `base` is empty.
	 */
	editText(vault: string, path: string, base: string, text: string): Promise<boolean>
	writeBytes(vault: string, path: string, bytes: Uint8Array): Promise<void>
	createFolder(vault: string, path: string): Promise<void>
	/** Never replaces what is at `to`. */
	renameEntry(vault: string, from: string, to: string): Promise<string>
	/** Moves to the trash of the vault. What the app keeps in `.pitaya` goes for good. */
	deleteEntry(vault: string, path: string): Promise<void>
	/**
	 * The best notes for a query, which can have phrases in quotes and the filters `path:`, `file:`
	 * and `tag:`. The first search of a vault reads every note, and later ones what changed since.
	 */
	searchNotes(vault: string, query: string, limit: number): Promise<FoundNote[]>
	/** The notes whose name, also with its folders, has every word of a query with these filters. */
	searchNoteNames(vault: string, query: string, limit: number): Promise<FoundNote[]>
	/** The notes with the name of `note` in their text, without those in `linked`. */
	unlinkedMentions(
		vault: string,
		note: string,
		linked: string[],
		limit: number,
	): Promise<FoundNote[]>
	/** Each tag before those below it, the most used first. */
	vaultTags(vault: string): Promise<VaultTag[]>
	/** The notes with this tag or one below it. */
	taggedNotes(vault: string, tag: string): Promise<TaggedNote[]>
	backlinks(vault: string, note: string): Promise<Backlink[]>
	/** `target` is written as `[[target]]` when `isWiki`, and as an address otherwise. */
	followLink(vault: string, note: string, target: string, isWiki: boolean): Promise<LinkEnd>
	/** The file of a picture that a note shows, as a path of the system. */
	findPicture(vault: string, note: string, destination: string): Promise<string | null>
	suggest(
		vault: string,
		note: string,
		kind: "command" | "link" | "tag",
		query: string,
	): Promise<NoteSuggestion[]>
	/** What has many parts about databases goes as JSON, in the shapes of `src/platform/databases.ts`. */
	databases(vault: string): Promise<string>
	plainFolders(vault: string, most: number): Promise<string>
	/** Files of the system by the path of their note. */
	galleryPictures(
		vault: string,
		notes: string[],
		property: string | null,
	): Promise<Record<string, string>>
	databasePage(
		vault: string,
		folder: string,
		view: string | null,
		search: string,
		reader: string,
	): Promise<string | null>
	addDatabaseRow(
		vault: string,
		folder: string,
		view: string,
		group: string | null,
		template: string | null,
		reader: string,
	): Promise<string>
	createDatabase(
		vault: string,
		parent: string,
		name: string,
		preset: string,
		hasSamples: boolean,
	): Promise<string>
	detachedDatabase(vault: string, folder: string): Promise<string | null>
	rowTemplate(vault: string, note: string): Promise<string>
	databasePreset(
		vault: string,
		folder: string,
		hint: string | null,
		hasTemplates: boolean,
		hasExamples: boolean,
	): Promise<string>
	/** What has many parts about properties goes as JSON, in the shapes of `src/platform/properties.ts`. */
	sharedProperties(vault: string, note: string): Promise<string>
	noteProperties(vault: string, note: string, text: string, context: string): Promise<string>
	/** Returns the text of the note after the edit. */
	editProperty(vault: string, text: string, key: string, edit: string): Promise<string>
	/** Returns the text with what only the app writes, such as when the note was made. */
	stampNote(vault: string, text: string, write: NoteWrite, author: string | null): Promise<string>
	/** The color of each tag, in lower case. */
	tagColors(vault: string): Promise<Record<string, string>>
	/** Returns all colors. */
	changeTagColors(
		vault: string,
		cleared: string[],
		chosen: Record<string, string>,
	): Promise<Record<string, string>>
	/** Returns the key. */
	defineProperty(vault: string, name: string, kind: string): Promise<string>
	/** Returns the id of a new option. */
	changeProperty(vault: string, key: string, kind: string, change: string): Promise<string | null>
	/** What has many parts about templates goes as JSON, in the shapes of `src/platform/templates.ts`. */
	templates(vault: string, team: string, timeZone: string): Promise<string>
	createTemplate(vault: string, draft: string): Promise<string>
	placeTemplate(vault: string, id: string, folder: string, file: string): Promise<void>
	deleteTemplate(vault: string, id: string): Promise<void>
	templatePlace(vault: string, template: string, title: string, timeZone: string): Promise<string>
	previewTemplate(vault: string, source: string, request: string, timeZone: string): Promise<string>
	noteFromTemplate(vault: string, source: string, request: string, timeZone: string): Promise<string>
	dailyNotePath(vault: string, settings: string, timeZone: string): Promise<string>
	openDailyNote(vault: string, settings: string, timeZone: string): Promise<string>
	rememberSharedDatabase(vault: string, folder: string, share: string): Promise<void>
	templateExamples(vault: string, template: string, title: string, timeZone: string): Promise<string>
	addPublicTemplate(
		vault: string,
		bundle: string,
		slug: string,
		version: number,
	): Promise<string>
	insertTemplate(
		vault: string,
		source: string,
		text: string,
		title: string,
		offset: number | null,
		timeZone: string,
	): Promise<string>
	/** What changes bookmarks returns all of them, as JSON, in the shape of `src/platform/bookmarks.ts`. */
	bookmarks(vault: string): Promise<string>
	setBookmark(vault: string, path: string, isBookmarked: boolean): Promise<string>
	moveBookmark(vault: string, from: string, to: string): Promise<string>
	reorderBookmark(vault: string, path: string, index: number): Promise<string>
	/** Comments go as JSON, in the shapes of `src/platform/comments.ts`. */
	noteComments(vault: string, note: string): Promise<string>
	replyToComment(
		vault: string,
		note: string,
		thread: string,
		author: string | null,
		text: string,
		people: string,
	): Promise<string>
	resolveComment(
		vault: string,
		note: string,
		thread: string,
		author: string | null,
		isResolved: boolean,
	): Promise<string>
	commentNews(vault: string, path: string, person: string, since: number): Promise<string>
	noteMentions(vault: string, note: string, name: string): Promise<boolean>
	/**
	 * Settings are JSON in the shape of `src/platform/settings.ts`. What changes some of them takes a
	 * part of that shape and returns all of the file.
	 */
	settings(vault: string): Promise<string>
	changeSettings(vault: string, changes: string): Promise<string>
	/** `folder` is where the app keeps its own files. */
	deviceSettings(folder: string): Promise<string>
	changeDeviceSettings(folder: string, changes: string): Promise<string>
	defaultSettings(): string
	/** Groups of emoji as JSON: all of them for an empty query, or one with what fits. */
	findEmoji(query: string): string
	/** What a folder outside of a vault has to import. */
	inspectImportFolder(location: string): Promise<string>
	inspectImportFile(location: string): Promise<string>
	previewImportFile(location: string): Promise<string>
	importFiles(vault: string, folder: string, files: string): Promise<string>
	/** Copies a file from outside of the vault, and returns its path there. */
	addFile(vault: string, folder: string, name: string, location: string): Promise<string>
	/** Nothing when it was cancelled. */
	importObsidian(
		vault: string,
		location: string,
		folder: string,
		usesSettings: boolean,
	): Promise<string | null>
	useObsidianSettings(vault: string): Promise<string>
	/** How many files `importObsidian` has written so far. */
	importedFiles(): number
	cancelImport(): void
	portableName(title: string): string
	exportHtml(vault: string, path: string, text: string): Promise<string>
	exportCsv(vault: string, path: string, text: string): Promise<string>
	readTeamTemplate(bundle: string, remote: string, updatedAt: string): string | null
	readSharedPreset(bundle: string): string | null
	sharePreset(preset: string): string
	templatePage(text: string): string
	changeDatabase(text: string, change: string): string
	tagPalette(): TagColor[]
	isDatabaseText(text: string): boolean
	databasePresets(): string
	readDatabasePreset(text: string): string | null
	/** What has many parts about tasks goes as JSON, in the shapes of `src/platform/tasks.ts`. */
	taskLists(vault: string, today: string): Promise<string>
	planReminders(vault: string, now: string, settings: string): Promise<string>
	reminderActions(): string
	readTaskForm(
		source: string | null,
		text: string,
		answers: string,
		today: string,
		settings: string,
	): string
	changeTask(
		text: string,
		line: number,
		source: string,
		change: string,
		today: string,
		settings: string,
	): string | null
	addTask(
		inbox: string,
		text: string,
		answers: string,
		today: string,
		settings: string,
	): string | null
	answerReminder(
		text: string,
		reminder: string,
		action: string,
		now: string,
		settings: string,
	): string | null
	propertyUses(vault: string, keys: string[]): Promise<PropertyUse[]>
	/** The latest first. */
	noteVersions(vault: string, note: string): Promise<KeptVersion[]>
	readNoteVersion(vault: string, note: string, id: string): Promise<string>
	/** For a text that is not on the disk. A write already keeps the one that it replaces. */
	keepNoteVersion(vault: string, note: string, text: string, reason: ChangeReason): Promise<void>

	/** `event` is a `SyncEvent` as JSON. */
	addListener(
		name: "sync",
		listener: (sent: { vault: string; event: string }) => void,
	): EventSubscription
	/**
	 * Syncs with the vault `id` of a server until `stopSync`. `oldState` is where the app kept its
	 * sync state before the core did.
	 */
	startSync(vault: string, server: string, id: string, oldState: string | null): Promise<void>
	/** What the person may change as JSON, also before sync connects. `null` if nobody said it yet. */
	knownAccess(vault: string): Promise<string | null>
	/** `isUnlinked` says that the vault leaves the server. */
	stopSync(vault: string, isUnlinked: boolean): Promise<void>
	/** For the time that the app is in the background. */
	pauseSync(vault: string, isPaused: boolean): Promise<void>
	/** Asks the server at once, also when an earlier try did not work. */
	syncNow(vault: string): Promise<void>
	/** Every note with text that is not on the disk yet. Sync leaves its file alone. */
	setUnsavedNotes(vault: string, notes: string[]): Promise<void>
	/** Takes `SyncPreferences` as JSON, and writes them to `.pitaya/sync.json`. */
	setSyncPreferences(vault: string, preferences: string): Promise<void>
	conflictTexts(vault: string, note: string): Promise<ConflictTexts>
	/** `text` is what the person made of both sides. */
	resolveConflict(
		vault: string,
		note: string,
		side: "local" | "remote" | "text",
		text: string | null,
	): Promise<void>
	/** The versions of a file on the server. These calls need a sync that has started. */
	syncedVersions(vault: string, path: string): Promise<VersionInfo[]>
	readSyncedVersion(vault: string, path: string, version: number): Promise<string>
	/** Without a version, a deleted file comes back with its last content. */
	restoreSyncedVersion(vault: string, path: string, version: number | null): Promise<void>
	deletedFiles(vault: string): Promise<DeletedFileInfo[]>
	/** `null` for a file that the server does not have. */
	fileOrigin(vault: string, path: string): Promise<NoteSyncMetadata | null>

	/** `event` is a `PluginEvent` as JSON. */
	addListener(
		name: "plugins",
		listener: (sent: { vault: string; event: string }) => void,
	): EventSubscription
	/**
	 * Lets the plugins of the vault run until `closePlugins`. Takes `PluginPhone`, `PluginRules` and
	 * `PluginScreen` as JSON.
	 */
	openPlugins(vault: string, phone: string, rules: string, screen: string): Promise<void>
	/** They stay turned on. */
	closePlugins(vault: string): Promise<void>
	/** Takes `PluginRules` as JSON, and starts or ends plugins. */
	setPluginRules(vault: string, rules: string): Promise<void>
	/** Takes `PluginScreen` as JSON. */
	setPluginScreen(vault: string, screen: string): Promise<void>
	/** `PluginsState` as JSON. */
	pluginState(vault: string): Promise<string>
	/** Reads the folders of the plugins again, and starts those that are on. */
	lookForPlugins(vault: string): Promise<void>
	/** `accepted` has the permissions that the person agreed to. */
	turnPluginOn(vault: string, plugin: string, accepted: string[]): Promise<void>
	turnPluginOff(vault: string, plugin: string): Promise<void>
	/** Ends a plugin while its files change, until `lookForPlugins`. */
	pausePlugin(vault: string, plugin: string): Promise<void>
	/** Deletes what a plugin kept on this phone, and turns it off. */
	forgetPlugin(vault: string, plugin: string): Promise<void>
	/** `PluginSettings` as JSON. */
	pluginSettings(vault: string, plugin: string): Promise<string>
	/** `value` is JSON. */
	setPluginSetting(vault: string, plugin: string, key: string, value: string): Promise<void>
	/** `payload` is JSON. */
	runPluginCommand(vault: string, plugin: string, command: string, payload: string): Promise<void>
	/** `shown` is an id that the app chooses. What the view shows comes as `viewChanged`. */
	showPluginView(vault: string, plugin: string, shown: string, view: string): Promise<void>
	/** `payload` is JSON. */
	actInPluginView(
		vault: string,
		plugin: string,
		shown: string,
		action: string,
		payload: string,
	): Promise<void>
	hidePluginView(vault: string, plugin: string, shown: string): Promise<void>
	/** Settles what the event `asked` asked for. `answer` is JSON. */
	answerPlugin(vault: string, id: number, answer: string, error: string | null): Promise<void>
	/** Puts on the disk what plugins keep, before the system may end the app. */
	savePlugins(vault: string): Promise<boolean>

	/** Whether this app can use what answers there. Returns the address as it is stored. */
	checkServer(server: string): Promise<string>
	account(server: string): Promise<Account | null>
	/** The email of the account that someone removed this phone from, until the next sign-in. */
	removedFrom(server: string): Promise<string | null>
	/** The email of the account that was deleted while this phone was signed in to it. */
	deletedAccount(server: string): Promise<string | null>
	/** Returns the page to open in the browser of the system. It goes into no log. */
	beginSignIn(server: string, registers: boolean): Promise<string>
	/** Takes the `pitaya://sign-in` link that the page came back with. */
	finishSignIn(server: string, link: string): Promise<Account>
	signOut(server: string, everywhere: boolean): Promise<void>
	/** The page where the person changes the account. It opens the account, so it goes into no log. */
	accountPage(server: string): Promise<string>
	/** Takes the password or the recovery key. Returns a recovery key if the account had no keys. */
	unlockKeys(server: string, typed: string): Promise<string | null>

	vaults(server: string): Promise<ServerVault[]>
	/** Use the same `id`, a UUID, again after a lost answer, so that no second vault appears. */
	createVault(
		server: string,
		id: string,
		name: string,
		protection: Protection,
	): Promise<ServerVault>
	deleteVault(server: string, id: string): Promise<void>
	vaultAccess(server: string, id: string): Promise<VaultAccess>
	/**
	 * Use the same `id`, a UUID, again after a lost answer. `note` is the one that a guest may edit.
	 * Returns the link to send, which opens the vault, so it goes into no log. `null` when the server
	 * sends the invitation itself.
	 */
	invite(
		server: string,
		vault: string,
		id: string,
		email: string,
		role: InviteRole,
		note: string | null,
	): Promise<string | null>
	/** `key` is what the link has after `k=`. */
	acceptInvite(server: string, token: string, key: string | null): Promise<ServerVault>
	/** What the link shows to anyone who has it. */
	previewInvite(server: string, token: string): Promise<InvitePreview>
	cancelInvite(server: string, vault: string, id: string): Promise<void>

	/** Nothing on a server without plans. */
	plan(server: string): Promise<AccountPlan | null>
	devices(server: string): Promise<AccountDevice[]>

	vaultPeople(server: string, vault: string): Promise<VaultPeople>
	setMemberRole(server: string, vault: string, member: string, role: InviteRole): Promise<void>
	/** Everyone can take themselves out of a vault, except its owner. */
	removeMember(server: string, vault: string, member: string): Promise<void>
	createGroup(server: string, vault: string, name: string): Promise<VaultGroup>
	deleteGroup(server: string, vault: string, id: string): Promise<void>

	publicNotes(server: string, vault: string): Promise<PublicNote[]>
	/** `page` is the JSON that the page of the server reads. It gets there encrypted. */
	publishNote(server: string, vault: string, path: string, page: string): Promise<PublicNote>
	/** Rejects when somebody stopped publishing the note meanwhile. */
	publishNoteAgain(
		server: string,
		vault: string,
		id: string,
		path: string,
		link: string | null,
		page: string,
	): Promise<PublicNote>
	stopPublishing(server: string, vault: string, id: string): Promise<void>
	/** The page behind the link of someone else. `key` is what the link has after `k=`. */
	sharedPage(server: string, id: string, key: string): Promise<string>

	/** The templates for the team that the server gives to this account, its own ones included. */
	teamTemplates(server: string, vault: string): Promise<SharedTemplate[]>
	teamTemplateContent(server: string, vault: string, id: string): Promise<string>
	shareTemplate(server: string, vault: string, template: NewTemplate): Promise<SharedTemplate>
	/** Changes everything but the kind, and keeps the link. */
	changeSharedTemplate(
		server: string,
		vault: string,
		id: string,
		template: NewTemplate,
	): Promise<SharedTemplate>
	/** The newest templates that everyone can use. */
	publicTemplates(server: string): Promise<PublicTemplate[]>
	openPublicTemplate(
		server: string,
		slug: string,
	): Promise<{ template: PublicTemplate; content: string }>

	/** For what TypeScript still asks the server itself. */
	deviceId(server: string): Promise<string>
	/** Pass the token that the server refused to get another one. */
	accessToken(server: string, refused: string | null): Promise<string>
	vaultKey(server: string, id: string): Promise<string | null>

	/** The lines and words that differ, as JSON, in the shapes of `src/platform/noteVersions.ts`. */
	textChanges(before: string, after: string): Promise<string>
	changedWords(before: string, after: string): Promise<string>

	/** One text with both changes of `base`. Where they meet, `typed` stays. */
	joinTypedText(base: string, typed: string, current: string): Promise<string>
	/** Rejects with the reason when the manifest is not valid. */
	readThemeManifest(source: string): Promise<ThemeManifest>
	/**
	 * The built-in theme in light and dark, as JSON in the shape of `src/theme/builtinThemes.json`.
	 * `appearance` is JSON too: that part of `app.json`, with what the person changed.
	 */
	builtinThemes(appearance: string): Promise<string>
	/** Takes the texts of the manifest and of both stylesheets. Answers like `builtinThemes`. */
	communityThemes(
		appearance: string,
		manifest: string,
		light: string,
		dark: string,
	): Promise<string>

	/** What permissions of a manifest let a plugin do, in plain words. */
	permissionWords(names: string[]): Promise<string[]>

	/** Takes the lists of the last time, unless there are newer ones. Returns if there is a list. */
	openSavedMarketplace(): Promise<boolean>
	/** Reads the lists from the web. Without an answer, the ones from before stay. */
	refreshMarketplace(): Promise<void>
	/** What was blocked the last time. `null` before the first time. */
	savedBlocks(): Promise<BlockedItem[] | null>
	refreshBlocks(): Promise<BlockedItem[]>
	/** What the vault has. A folder that holds something else is left out. */
	installedItems(vault: string, kind: MarketplaceKind): Promise<InstalledItem[]>
	/** What the vault has shows also when the marketplace does not have it. */
	browseMarketplace(
		vault: string | null,
		kind: MarketplaceKind,
		query: string,
		order: MarketplaceOrder,
	): Promise<MarketplaceGroup[]>
	/** `null` for what is neither in the list nor in the vault. */
	marketplaceItem(
		vault: string | null,
		kind: MarketplaceKind,
		id: string,
	): Promise<MarketplaceItem | null>
	/** In Markdown, with whole links. `null` when it has none. */
	marketplaceReadme(kind: MarketplaceKind, id: string): Promise<string | null>
	/**
	 * Installs the version in the list, or updates to it and keeps what a plugin stored in its
	 * folder. The plugin must not run meanwhile.
	 */
	installItem(vault: string, kind: MarketplaceKind, id: string): Promise<void>
	/** Deletes it for good, with everything in its folder. */
	uninstallItem(vault: string, kind: MarketplaceKind, id: string): Promise<void>
	/** Ends what a crash interrupted. Returns whether something changed. */
	cleanUpInstallations(vault: string): Promise<boolean>
}

/** The core in Rust. Expo Go does not have it. */
export const PitayaCore = requireOptionalNativeModule<PitayaCoreModule>("PitayaCore")
