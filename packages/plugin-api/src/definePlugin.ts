import type {
	BookmarkEntry,
	BookmarkToggleResult,
	CalloutTypeRegistration,
	ContextMenuLocation,
	Disposable,
	FileEntry,
	MarkdownInlineRegistration,
	MarkdownPreprocessorRegistration,
	MarkdownProcessorRegistration,
	MarkdownSemanticRegistration,
	ModalOpenOptions,
	PluginFoldProviderRegistration,
	PluginNotification,
	PluginNotificationPermissionState,
	PluginNotificationResult,
	PluginPropertyTypeRegistration,
	TagEntry,
	VaultFileEvent,
	ViewDescriptor,
	WorkspaceMarkdownTab,
	WorkspaceOpenOptions,
} from "./types"

/**
 * What a plugin can ask for in its manifest. Contributions need nothing, except what reads the text
 * of notes: `inline` and `semantic` rules and fold providers need `vault:read`. `plugins:read`
 * gives the ids of the other plugins that are on, and `workers` lets the plugin start a `Worker`.
 *
 * @category Definition
 */
export const PLUGIN_PERMISSIONS = [
	"vault:read",
	"vault:write",
	"vault:delete",
	"vault:watch",
	"editor:read",
	"editor:write",
	"workspace:tabs",
	"theme:read",
	"bookmarks:read",
	"bookmarks:write",
	"data",
	"notifications",
	"plugins:read",
	"workers",
] as const

/**
 * One of {@link PLUGIN_PERMISSIONS}.
 *
 * @category Definition
 */
export type PluginPermission = (typeof PLUGIN_PERMISSIONS)[number]

/**
 * Identity shown by Pitaya. Lives inside the plugin's `definePlugin(...)` call.
 *
 * @category Definition
 */
export interface PluginManifest {
	/** Stable plugin id, unique within a vault. */
	id: string
	/** Name that people see. */
	name: string
	/** Version such as `1.2.0`, which the Marketplace compares to find updates. */
	version: string
	/** Oldest version of Pitaya that the plugin works with. */
	requires: string
	/** Name of the person or team who made the plugin. */
	author: string
	/** Web page of the plugin or its author. */
	website?: string
	/**
	 * GitHub user who may publish the plugin when the repository is not theirs, such as one of an
	 * organization.
	 */
	publisher?: string
	/** One sentence about what the plugin does. */
	description: string
	/** Name of a Lucide icon. */
	icon: string
	/** Bundle path relative to the plugin folder. Only community plugins need it. */
	main?: string
	/** Stylesheet path relative to the plugin folder. */
	styles?: string
	/** What the plugin may use of the app. An unknown value keeps it from loading. */
	permissions?: readonly PluginPermission[]
}

/**
 * What every setting has.
 *
 * @category Settings
 */
export interface PluginSettingBase {
	/** Name of the setting on the settings page. */
	label: string
	/** Text below the name. */
	description?: string
}

/**
 * One choice of a `select` setting.
 *
 * @category Settings
 */
export interface PluginSettingOption {
	/** What is stored. */
	value: string
	/** What the user sees. */
	label: string
}

/**
 * A setting that is on or off.
 *
 * @category Settings
 */
export interface PluginBooleanSetting extends PluginSettingBase {
	type: "boolean"
	/** Value until the user changes it. */
	default: boolean
}

/**
 * A setting with a line of text, a color or a folder. The desktop app shows a folder as text.
 *
 * @category Settings
 */
export interface PluginTextSetting extends PluginSettingBase {
	type: "text" | "color" | "folder-path"
	/** Value until the user changes it. A color chosen by the user is stored as hexadecimal text. */
	default: string
	/** Hint that shows while the field is empty. */
	placeholder?: string
}

/**
 * A setting with a number.
 *
 * @category Settings
 */
export interface PluginNumberSetting extends PluginSettingBase {
	type: "number" | "slider"
	/** Value until the user changes it. */
	default: number
	/** Smallest number to choose. A slider has 0 by default. */
	min?: number
	/** Largest number to choose. A slider has 100 by default. */
	max?: number
	/** Distance between two numbers, 1 by default. */
	step?: number
}

/**
 * A setting with a list of choices.
 *
 * @category Settings
 */
export interface PluginSelectSetting extends PluginSettingBase {
	type: "select"
	/** The `value` of an option, used until the user changes it. */
	default: string
	/** The choices, in the order of the list. */
	options: readonly PluginSettingOption[]
}

/**
 * One field of the plugin settings schema. The host renders it and applies `default`.
 *
 * @category Settings
 */
export type PluginSettingDefinition =
	| PluginBooleanSetting
	| PluginTextSetting
	| PluginNumberSetting
	| PluginSelectSetting

/**
 * The settings of a plugin by key. The app makes a settings page from them.
 *
 * @category Settings
 */
export type PluginSettingsSchema = Record<string, PluginSettingDefinition>

/**
 * Type of the value of a setting. A `select` gives the values of its options.
 *
 * @category Settings
 */
export type PluginSettingValue<Definition extends PluginSettingDefinition> = Definition extends {
	type: "boolean"
}
	? boolean
	: Definition extends { type: "number" | "slider" }
		? number
		: Definition extends { type: "select"; options: readonly (infer Option)[] }
			? Option extends { value: infer Value extends string }
				? Value
				: string
			: string

/**
 * The values of all settings of a schema.
 *
 * @category Settings
 */
export type PluginSettingValues<Schema extends PluginSettingsSchema> = {
	[Key in keyof Schema]: PluginSettingValue<Schema[Key]>
}

/**
 * Keys of boolean settings, for `when`.
 *
 * @category Settings
 */
export type BooleanSettingKey<Schema extends PluginSettingsSchema> = string extends keyof Schema
	? string
	: {
			[Key in keyof Schema]: Schema[Key] extends { type: "boolean" } ? Key : never
		}[keyof Schema] &
			string

/**
 * Typed values of the settings that the plugin declares. Needs no permission.
 *
 * @category Context
 */
export interface PluginSettingsApi<Schema extends PluginSettingsSchema = PluginSettingsSchema> {
	/** Return the stored value, or the default of the schema. */
	get<Key extends keyof Schema & string>(key: Key): PluginSettingValue<Schema[Key]>
	/** Store a value. Rejects when the schema has no such key. */
	set<Key extends keyof Schema & string>(
		key: Key,
		value: PluginSettingValue<Schema[Key]>,
	): Promise<void>
	/** Return the values of all settings, with defaults for those not stored. */
	getAll(): PluginSettingValues<Schema>
	/** Run a callback after the user or the plugin changes this setting. */
	onChange<Key extends keyof Schema & string>(
		key: Key,
		callback: (
			value: PluginSettingValue<Schema[Key]>,
			oldValue: PluginSettingValue<Schema[Key]>,
		) => void,
	): Disposable
}

/**
 * Runs the commands that the plugin declares. Needs no permission.
 *
 * @category Context
 */
export interface PluginCommandsApi<CommandId extends string = string> {
	/**
	 * Start one of this plugin's commands without waiting for it. Returns false when the plugin does
	 * not declare it. The user sees an error when the command fails.
	 */
	execute(commandId: CommandId, payload?: unknown): boolean
}

/**
 * Dialogs and notices.
 *
 * @category Context
 */
export interface PluginUiApi<ViewId extends string = string> {
	/**
	 * Open one of this plugin's `location: "modal"` views. Needs no permission.
	 *
	 * @returns An id for `closeModal`, or null when there is no such view.
	 */
	openModal(viewId: ViewId, options?: ModalOpenOptions): string | null
	/** Close a dialog by the id that `openModal` returned. Needs no permission. */
	closeModal(instanceId: string): void
	/**
	 * Show a native notification with the name of the plugin as its title. Requires `notifications`,
	 * and counts toward the limit of `notifications.send`.
	 */
	showNotice(message: string): void
}

/**
 * Tabs and panes. Every function requires `workspace:tabs`.
 *
 * @category Context
 */
export interface PluginWorkspaceApi<ViewId extends string = string> {
	/** Open a file of the vault. One that already has a tab shows there, unless `newTab` is true. */
	openFile(path: string, options?: WorkspaceOpenOptions): void
	/** Open one of this plugin's views, or show it when it is already open. */
	openView(viewId: ViewId, options?: WorkspaceOpenOptions): void
	/** Open Markdown that is not a file of the vault. The desktop app does not support it yet. */
	openMarkdownTab(tab: WorkspaceMarkdownTab, options?: WorkspaceOpenOptions): void
	/** Return the paths of the files that have a tab. */
	getOpenFiles(): string[]
	/** Run a callback when another file becomes active. It gets null when no file is. */
	onActiveFileChange(callback: (path: string | null) => void): Disposable
}

/**
 * Files of the vault. Paths start at the root of the vault and use forward slashes. A path that
 * leaves the vault is refused, and so are the files of Pitaya and of other plugins.
 *
 * @category Context
 */
export interface PluginVaultApi {
	/** Return the folder of the vault. The desktop app keeps it from plugins and throws. */
	getVaultPath(): string | null
	/**
	 * Read a file as text. Requires `vault:read`. Rejects when the file does not exist.
	 *
	 * @example
	 * ```ts
	 * const plan = await ctx.vault.readFile("Projects/Plan.md")
	 * ```
	 */
	readFile(relativePath: string): Promise<string>
	/** Replace the whole text of a file, or create it. Requires `vault:write`. */
	writeFile(relativePath: string, content: string): Promise<void>
	/** Move a file or folder to the trash of the vault. Requires `vault:delete`. */
	deleteFile(relativePath: string): Promise<void>
	/**
	 * List what is directly in a folder, without its subfolders' content. Requires `vault:read`.
	 *
	 * @param dir - The root of the vault by default.
	 */
	listFiles(dir?: string): Promise<FileEntry[]>
	/** Tell whether a file or folder exists. Requires `vault:read`. */
	exists(relativePath: string): Promise<boolean>
	/** Run a callback when a file or folder changes. Requires `vault:watch`. */
	onFileEvent(callback: (event: VaultFileEvent) => void): Disposable
}

/**
 * The note that the user is editing.
 *
 * @category Context
 */
export interface PluginEditorApi {
	/** Return the path of the active note, or null without one. Requires `editor:read`. */
	getActiveFilePath(): string | null
	/** Return the text of the active note, or null without one. Requires `editor:read`. */
	getActiveFileContent(): string | null
	/**
	 * Insert text after every selection, without replacing it. Requires `editor:write`. Throws
	 * without an active note.
	 */
	insertAtCursor(text: string): void
	/** Replace every selection. Requires `editor:write`. Throws without an active note. */
	replaceSelection(text: string): void
}

/**
 * Properties and tags of notes. Every function requires `vault:read`.
 *
 * @category Context
 */
export interface PluginMetadataApi {
	/** Return the properties of a note, or null when it has none or does not exist. */
	getFrontmatter(path: string): Promise<Record<string, unknown> | null>
	/** Return the tags of a note without `#`, or an empty list when it does not exist. */
	getTags(path: string): Promise<string[]>
	/** Return every tag of the vault. */
	getAllTags(): TagEntry[]
}

/**
 * Files that belong to the plugin, in its folder inside the vault. Requires `data`. Names are
 * relative to that folder.
 *
 * @category Context
 */
export interface PluginDataApi {
	/** Read a file as text, or null when it does not exist. */
	read(filename: string): Promise<string | null>
	/** Replace the whole text of a file, or create it. */
	write(filename: string, content: string): Promise<void>
	/** Delete a file. Does nothing when it does not exist. */
	delete(filename: string): Promise<void>
	/** Return the folder of these files. On desktop the path starts at the root of the vault. */
	getDataPath(): string
}

/**
 * The active theme. Every function requires `theme:read`.
 *
 * @category Context
 */
export interface PluginThemeApi {
	/** Return the name of the active theme. */
	getActiveThemeName(): string
	/** Run a callback with the name of the theme when it changes. */
	onThemeChange(callback: (name: string) => void): Disposable
}

/**
 * Bookmarks, which the app shows as pinned notes. Only Markdown files can have one.
 *
 * @category Context
 */
export interface PluginBookmarksApi {
	/** Return all bookmarks. Requires `bookmarks:read`. */
	list(): BookmarkEntry[]
	/** Bookmark a note. Requires `bookmarks:write`. Rejects when the note does not exist. */
	add(path: string): Promise<BookmarkEntry | null>
	/** Remove the bookmark of a note. Requires `bookmarks:write`. */
	remove(path: string): Promise<void>
	/**
	 * Add the bookmark of a note, or remove the one it has. Requires `bookmarks:write`.
	 *
	 * @param force - True only adds and false only removes.
	 */
	toggle(path: string, force?: boolean): Promise<BookmarkToggleResult>
	/** Tell whether a note has a bookmark. Requires `bookmarks:read`. */
	isBookmarked(path: string): boolean
	/** Run a callback with all bookmarks when they change. Requires `bookmarks:read`. */
	onChange(callback: (bookmarks: BookmarkEntry[]) => void): Disposable
}

/**
 * Native notifications. Requires `notifications`.
 *
 * @category Context
 */
export interface PluginNotificationsApi {
	/** Tell whether the plugin can send notifications. False without the permission. */
	isSupported(): boolean
	/** Return what the system lets Pitaya show. `unsupported` without the permission. */
	getPermission(): Promise<PluginNotificationPermissionState>
	/**
	 * Send a notification. Up to three in 30 seconds are delivered. The result says why one was not,
	 * also when the plugin lacks the permission.
	 */
	send(notification: PluginNotification): Promise<PluginNotificationResult>
}

/**
 * What a plugin can use of the app. Every handler, view and `activate` call gets it. A call without
 * its permission fails, and everything registered here ends with the plugin.
 *
 * @category Context
 */
export interface PluginContext<
	Schema extends PluginSettingsSchema = PluginSettingsSchema,
	CommandId extends string = string,
	ViewId extends string = string,
> {
	/** The manifest of this plugin. */
	readonly manifest: PluginManifest
	/** Typed values of the settings that the plugin declares. */
	settings: PluginSettingsApi<Schema>
	/** Runs the commands that the plugin declares. */
	commands: PluginCommandsApi<CommandId>
	/** Dialogs and notices. */
	ui: PluginUiApi<ViewId>
	/** Tabs and panes. Requires `workspace:tabs`. */
	workspace: PluginWorkspaceApi<ViewId>
	/** Files of the vault. Reading, writing, deleting and watching have a permission each. */
	vault: PluginVaultApi
	/** The note that the user is editing. Requires `editor:read` or `editor:write`. */
	editor: PluginEditorApi
	/** Properties and tags of notes. Requires `vault:read`. */
	metadata: PluginMetadataApi
	/** Files that belong to the plugin. Requires `data`. */
	data: PluginDataApi
	/** The active theme. Requires `theme:read`. */
	theme: PluginThemeApi
	/** Bookmarks of notes. Requires `bookmarks:read` or `bookmarks:write`. */
	bookmarks: PluginBookmarksApi
	/** Native notifications. Requires `notifications`. */
	notifications: PluginNotificationsApi
}

/**
 * Code of a command. A context menu passes a `ContextMenuActionContext` as `payload`.
 *
 * @category Contributions
 */
export type PluginCommandHandler<Context> = (context: Context, payload: unknown) => unknown

/**
 * State of a view, which the app keeps while the view is open.
 *
 * @category Contributions
 */
export type PluginViewState = Record<string, unknown>

/**
 * Where a view shows.
 *
 * @category Contributions
 */
export type PluginViewLocation = "tab" | "sidebar-left" | "sidebar-right" | "modal"

/**
 * Code of a view. Annotate `state` with your own type alias for typed state.
 *
 * @category Contributions
 */
export interface PluginViewHandlers<Context> {
	/** Return what the view shows for this state. */
	render(state: PluginViewState, context: Context): ViewDescriptor
	/** Return the next state after an action. Must not have side effects. */
	reduce?(state: PluginViewState, action: string, payload: unknown): PluginViewState
	/** Run the side effects of an action, with the state that `reduce` returned. */
	onAction?(context: Context, action: string, payload: unknown, state: PluginViewState): unknown
}

/**
 * A command in the command palette.
 *
 * @category Contributions
 */
export interface PluginCommandContribution<CommandId extends string, Context> {
	/** Id inside the plugin. Keep it stable, because users can change its shortcut. */
	id: CommandId
	/** Name in the palette. */
	label: string
	/** Group of the command. The desktop app groups by plugin instead. */
	category?: string
	/** Other names to find the command by. The desktop app does not use them yet. */
	aliases?: readonly string[]
	/** Name of a Lucide icon. */
	icon?: string
	/**
	 * Shortcut until the user changes it, such as `mod+shift+e`. `mod` is Command on macOS and Ctrl
	 * elsewhere.
	 */
	defaultHotkey?: string
	/** Code of the command. Omit it to use `commands[id]` from `load()`. */
	run?: PluginCommandHandler<Context>
}

/**
 * A view that the app draws from what `render` returns.
 *
 * @category Contributions
 */
export interface PluginViewContribution<ViewId extends string, Context> {
	/** Id inside the plugin. */
	id: ViewId
	/** Title of the tab, panel or dialog. */
	label: string
	/** Name of a Lucide icon. */
	icon: string
	/** Where the view shows. */
	location: PluginViewLocation
	/** State when the view opens, an empty object by default. */
	initialState?: PluginViewState
	/** Return what the view shows. Omit it to use `views[id]` from `load()`. */
	render?(state: PluginViewState, context: Context): ViewDescriptor
	/** Return the next state after an action. Must not have side effects. */
	reduce?(state: PluginViewState, action: string, payload: unknown): PluginViewState
	/** Run the side effects of an action, with the state that `reduce` returned. */
	onAction?(context: Context, action: string, payload: unknown, state: PluginViewState): unknown
}

/**
 * An entry that opens a view. The desktop app adds it to the command palette.
 *
 * @category Contributions
 */
export interface PluginSidebarItemContribution<ViewId extends string> {
	/** Id inside the plugin. */
	id: string
	/** Name of the entry. */
	label: string
	/** Name of a Lucide icon. */
	icon: string
	/** Id of the view that opens. */
	view: ViewId
}

/**
 * An item of the status bar. The app shows the first 10 of a plugin.
 *
 * @category Contributions
 */
export interface PluginStatusBarItemContribution<
	CommandId extends string,
	BooleanKey extends string,
> {
	/** Id inside the plugin. */
	id: string
	/** Side of the status bar. */
	position: "left" | "right"
	/** Text of the item. */
	text?: string
	/** Name of a Lucide icon. */
	icon?: string
	/** Text that shows while the pointer is over the item. */
	tooltip?: string
	/** Command that a click runs. */
	command?: CommandId
	/** Boolean setting that has to be true for the item to show. */
	when?: BooleanKey
}

/**
 * An item of a context menu. The app shows the first 50 of a plugin.
 *
 * @category Contributions
 */
export interface PluginContextMenuItemContribution<CommandId extends string> {
	/** Id inside the plugin. */
	id: string
	/** Name of the item. */
	label: string
	/** Name of a Lucide icon. */
	icon?: string
	/** Menu that has the item. */
	location: ContextMenuLocation
	/** Command that runs, with a `ContextMenuActionContext` as its payload. */
	command: CommandId
}

/**
 * What a plugin changes in how notes look. The files stay as they are.
 *
 * @category Markdown
 */
export interface PluginMarkdownContributions<BooleanKey extends string> {
	/**
	 * Rules that replace or mark text by a pattern. They need `vault:read`. `when` names a boolean
	 * setting that turns a rule on.
	 */
	inline?: readonly (MarkdownInlineRegistration & { when?: BooleanKey })[]
	/** Rules that turn text into other nodes. They need `vault:read`. */
	semantic?: readonly MarkdownSemanticRegistration[]
	/** Types of callouts. The app uses the first 100 of a plugin. */
	callouts?: readonly CalloutTypeRegistration[]
	/** @internal */
	preprocessors?: readonly MarkdownPreprocessorRegistration[]
	/** @internal */
	processors?: readonly MarkdownProcessorRegistration[]
}

/**
 * What a plugin adds to the app. The app reads it without running code of the plugin.
 *
 * @category Contributions
 */
export interface PluginContributions<
	Schema extends PluginSettingsSchema,
	CommandId extends string,
	ViewId extends string,
> {
	/** Commands of the palette. */
	commands?: readonly PluginCommandContribution<
		CommandId,
		PluginContext<Schema, CommandId, ViewId>
	>[]
	/** Views in tabs, sidebars and dialogs. */
	views?: readonly PluginViewContribution<ViewId, PluginContext<Schema, CommandId, ViewId>>[]
	/** Entries that open a view. */
	sidebarItems?: readonly PluginSidebarItemContribution<NoInfer<ViewId>>[]
	/** Items of the status bar. */
	statusBarItems?: readonly PluginStatusBarItemContribution<
		NoInfer<CommandId>,
		BooleanSettingKey<Schema>
	>[]
	/** Items of context menus. */
	contextMenuItems?: readonly PluginContextMenuItemContribution<NoInfer<CommandId>>[]
	/** Rules and callouts for notes. */
	markdown?: PluginMarkdownContributions<BooleanSettingKey<Schema>>
	/** Types of note properties. The app uses the first 50 of a plugin. */
	propertyTypes?: readonly PluginPropertyTypeRegistration[]
	/** Folds for the editor. They need `vault:read`. */
	foldProviders?: readonly PluginFoldProviderRegistration[]
}

/**
 * What `activate` may return: a cleanup for when the plugin is turned off.
 *
 * @category Definition
 */
// biome-ignore lint/suspicious/noConfusingVoidType: activate callbacks commonly return nothing
export type PluginActivationResult = void | Disposable | (() => void)

/**
 * Code that runs once, when the plugin activates.
 *
 * @category Definition
 */
export type PluginActivate<Context> = (
	context: Context,
) => PluginActivationResult | Promise<PluginActivationResult>

/**
 * Code that `load()` brings in when the plugin is first used.
 *
 * @category Definition
 */
export interface PluginImplementation<
	Schema extends PluginSettingsSchema = PluginSettingsSchema,
	CommandId extends string = string,
	ViewId extends string = string,
> {
	/** Runs after the `activate` of the definition. */
	activate?: PluginActivate<PluginContext<Schema, CommandId, ViewId>>
	/** Code of commands by id. It wins over the `run` of the definition. */
	commands?: { [Id in CommandId]?: PluginCommandHandler<PluginContext<Schema, CommandId, ViewId>> }
	/** Code of views by id, for views without a `render` in the definition. */
	views?: { [Id in ViewId]?: PluginViewHandlers<PluginContext<Schema, CommandId, ViewId>> }
}

/**
 * What `definePlugin` takes.
 *
 * @category Definition
 */
export interface PluginDefinitionInput<
	Schema extends PluginSettingsSchema,
	CommandId extends string,
	ViewId extends string,
> {
	/** Identity and permissions of the plugin. */
	manifest: PluginManifest
	/** Settings of the plugin. The app draws their page and stores their values. */
	settings?: Schema
	/**
	 * `lazy` (default) activates on first use. `startup` activates when the plugin is turned on.
	 */
	activation?: "lazy" | "startup"
	/** What the plugin adds to the app. */
	contributes?: PluginContributions<Schema, CommandId, ViewId>
	/** Runs once, when the plugin activates. */
	activate?: PluginActivate<PluginContext<Schema, CommandId, ViewId>>
	/** Imports the code that is only needed on first use. */
	load?: () => Promise<
		| PluginImplementation<Schema, CommandId, ViewId>
		| { default: PluginImplementation<Schema, CommandId, ViewId> }
	>
}

/**
 * A definition without the types of its own ids, as the app reads it.
 *
 * @category Definition
 */
export type PluginDefinition = PluginDefinitionInput<PluginSettingsSchema, string, string>

/**
 * What `definePlugin` returns.
 *
 * @category Definition
 */
export interface DefinedPlugin<
	Schema extends PluginSettingsSchema,
	CommandId extends string,
	ViewId extends string,
> extends PluginDefinition {
	/** Only carries types. It has no value. */
	readonly __types?: { settings: Schema; commands: CommandId; views: ViewId }
}

/**
 * Context of a plugin for helpers outside of `definePlugin`: `PluginContextOf<typeof plugin>`.
 *
 * @category Context
 */
export type PluginContextOf<Plugin> =
	Plugin extends DefinedPlugin<infer Schema, infer CommandId, infer ViewId>
		? PluginContext<Schema, CommandId, ViewId>
		: never

/**
 * Declare a plugin. Hosts register the manifest and contributions without running plugin code;
 * handlers run on first use, and everything is disposed together when the plugin is disabled.
 *
 * @category Definition
 */
export function definePlugin<
	const Schema extends PluginSettingsSchema = Record<never, never>,
	const CommandId extends string = never,
	const ViewId extends string = never,
>(
	definition: PluginDefinitionInput<Schema, CommandId, ViewId>,
): DefinedPlugin<Schema, CommandId, ViewId> {
	return definition as unknown as DefinedPlugin<Schema, CommandId, ViewId>
}
