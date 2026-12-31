/**
 * Ends a subscription. The app ends all of them when the plugin is turned off.
 *
 * @category Definition
 */
export interface Disposable {
	/** End it earlier. */
	dispose(): void
}

/**
 * Lines that a fold hides. Lines count from 1.
 *
 * @category Contributions
 */
export interface PluginFoldRange {
	/** Last line of the fold. Has to be after the current line. */
	toLine: number
	/** Text in place of the folded lines. The desktop app does not show it yet. */
	placeholder?: string
}

/**
 * The line that the app asks about.
 *
 * @category Contributions
 */
export interface PluginFoldContext {
	/** Path of the note, or null when it has none. */
	filePath: string | null
	/** Number of the line, from 1. */
	lineNumber: number
	/** Text of the line. */
	lineText: string
	/** Number of lines in the note. */
	lineCount: number
	/** Return the text of a line by its number, or null when there is none. */
	getLine(lineNumber: number): string | null
}

/**
 * Finds what can fold in a note. Needs `vault:read`. The app uses the first 20 of a plugin.
 *
 * @category Contributions
 */
export interface PluginFoldProviderRegistration {
	/** Id inside the plugin. */
	id: string
	/** Name of the provider. The desktop app does not show it. */
	label?: string
	/** The provider with the highest number is asked first, 0 by default. */
	priority?: number
	/**
	 * Return the fold that starts at this line, or null. It runs for every line, so keep it fast.
	 */
	getFoldRange(context: PluginFoldContext): PluginFoldRange | null
}

/**
 * What the system lets Pitaya show. `prompt` means that the system has not asked the user yet.
 *
 * @category Notifications
 */
export type PluginNotificationPermissionState = "granted" | "denied" | "prompt" | "unsupported"

/**
 * What a notification is about. The desktop app ignores it.
 *
 * @category Notifications
 */
export type PluginNotificationKind = "info" | "success" | "warning" | "error"

/**
 * How urgent a notification is. The desktop app ignores it.
 *
 * @category Notifications
 */
export type PluginNotificationUrgency = "low" | "normal" | "high"

/**
 * Icon of a notification. The desktop app always shows the one of Pitaya.
 *
 * @category Notifications
 */
export type PluginNotificationIcon =
	| { type: "app" }
	| { type: "lucide"; name: string }
	| { type: "asset"; path: string }

/**
 * Sound of a notification. The desktop app ignores it.
 *
 * @category Notifications
 */
export type PluginNotificationSound =
	| { type: "default" }
	| { type: "system"; name: string }
	| { type: "asset"; path: string }

/**
 * A native notification.
 *
 * @category Notifications
 */
export interface PluginNotification {
	/** A new notification replaces the last one of the plugin with the same id. */
	id?: string
	/** First line. Required, with up to 500 bytes. */
	title: string
	/** Text below the title. */
	body?: string
	/** What it is about. The desktop app ignores it. */
	kind?: PluginNotificationKind
	/** The desktop app always shows the icon of Pitaya. */
	icon?: PluginNotificationIcon
	/** The desktop app ignores it. */
	sound?: PluginNotificationSound
	/** The desktop app ignores it. Use `id` to replace a notification. */
	tag?: string
	/** True takes the sound away on systems that play one. */
	silent?: boolean
	/** The desktop app ignores it. */
	urgency?: PluginNotificationUrgency
	/** Values of your own. The desktop app ignores them. */
	metadata?: Record<string, string | number | boolean | null>
}

/**
 * Why a notification was not delivered. `missing-capability` means that the manifest lacks
 * `notifications`.
 *
 * @category Notifications
 */
export type PluginNotificationFailureReason =
	| "missing-capability"
	| "unsupported"
	| "permission-denied"
	| "rate-limited"
	| "invalid"
	| "failed"

/**
 * Whether a notification was delivered.
 *
 * @category Notifications
 */
export interface PluginNotificationResult {
	/** True when the app handed it to the system, which can still hide it. */
	delivered: boolean
	/** Why it was not delivered. */
	reason?: PluginNotificationFailureReason
}

/**
 * A file or folder of the vault.
 *
 * @category Context
 */
export interface FileEntry {
	/** Path from the root of the vault, with forward slashes. */
	path: string
	/** Name with its extension. */
	name: string
	/** True for a folder. */
	isDir: boolean
	/** Size in bytes. */
	size?: number
	/** Time of the last change, in milliseconds since 1970. */
	mtime?: number
}

/**
 * A bookmark of a note.
 *
 * @category Context
 */
export interface BookmarkEntry {
	/** Path of the note from the root of the vault. */
	path: string
	/** When it was added, in milliseconds since 1970. */
	addedAt: number
}

/**
 * What `toggle` did.
 *
 * @category Context
 */
export interface BookmarkToggleResult {
	/** Whether the note has a bookmark now. */
	bookmarked: boolean
	/** The bookmark, or null without one. */
	bookmark: BookmarkEntry | null
}

/**
 * A change of a file or folder.
 *
 * @category Context
 */
export interface VaultFileEvent {
	/** What happened. */
	type: "create" | "modify" | "delete" | "rename"
	/** Path from the root of the vault. For `rename`, the new one. */
	path: string
	/** The path before a `rename`. */
	oldPath?: string
}

/**
 * Names of all nodes that a view can have.
 *
 * @category View nodes
 */
export type ViewNodeType =
	| "stack"
	| "row"
	| "text"
	| "heading"
	| "button"
	| "icon-button"
	| "input"
	| "textarea"
	| "toggle"
	| "checkbox"
	| "select"
	| "slider"
	| "icon"
	| "separator"
	| "list"
	| "list-item"
	| "scroll-area"
	| "badge"
	| "progress"
	| "empty"
	| "markdown"
	| "setting-row"
	| "item"
	| "alert"
	| "tabs"
	| "table"

/**
 * Size of a text, button or icon.
 *
 * @category View nodes
 */
export type ViewSize = "sm" | "md" | "lg"
/**
 * Color by meaning, taken from the theme.
 *
 * @category View nodes
 */
export type ViewTone = "default" | "muted" | "accent" | "success" | "warning" | "danger"
/**
 * Look of a button.
 *
 * @category View nodes
 */
export type ViewButtonVariant = "primary" | "secondary" | "outline" | "ghost" | "danger"
/**
 * Space between children.
 *
 * @category View nodes
 */
export type ViewGap = "none" | "xs" | "sm" | "md" | "lg"
/**
 * Place of children across the direction of the layout.
 *
 * @category View nodes
 */
export type ViewAlign = "start" | "center" | "end" | "stretch"
/**
 * Place of children along a row.
 *
 * @category View nodes
 */
export type ViewJustify = "start" | "center" | "end" | "between"
/**
 * Height of a scroll area.
 *
 * @category View nodes
 */
export type ViewScrollSize = "sm" | "md" | "lg" | "fill"
/**
 * What an input takes. The desktop app shows `color` as text.
 *
 * @category View nodes
 */
export type ViewInputType = "text" | "search" | "number" | "password" | "color" | "date" | "time"
/**
 * Color of an alert by meaning.
 *
 * @category View nodes
 */
export type ViewAlertTone = "default" | "success" | "warning" | "danger"
/**
 * Alignment of a column.
 *
 * @category View nodes
 */
export type ViewTableAlign = "start" | "center" | "end"
/**
 * Value of a cell. True and false show as Yes and No, and null as nothing.
 *
 * @category View nodes
 */
export type ViewTableCellValue = string | number | boolean | null

/**
 * What nodes with children have.
 *
 * @category View nodes
 */
export interface ViewNodeBase {
	/** Stable key used by React/web hosts and future renderers for child identity. */
	key?: string | number
	/** Nodes inside this one. */
	children?: ViewDescriptor
}

/**
 * Puts its children below each other.
 *
 * @category View nodes
 */
export interface ViewStackNode extends ViewNodeBase {
	type: "stack"
	/** Space between children, `sm` by default. */
	gap?: ViewGap
	/** Horizontal place of the children. */
	align?: ViewAlign
}

/**
 * Puts its children next to each other.
 *
 * @category View nodes
 */
export interface ViewRowNode extends ViewNodeBase {
	type: "row"
	/** Space between children, `sm` by default. */
	gap?: ViewGap
	/** Vertical place of the children, `center` by default. */
	align?: ViewAlign
	/** Horizontal place of the children. */
	justify?: ViewJustify
	/** True lets children go on in another line. */
	wrap?: boolean
}

/**
 * A text.
 *
 * @category View nodes
 */
export interface ViewTextNode {
	type: "text"
	/** Keeps the element, and its focus, when nodes before it come or go. */
	key?: string | number
	/** The text. */
	value: string
	/** Color by meaning. */
	tone?: ViewTone
	/** Size of the element. */
	size?: ViewSize
	/** Thickness of the letters. */
	weight?: "regular" | "medium" | "semibold"
}

/**
 * A heading.
 *
 * @category View nodes
 */
export interface ViewHeadingNode {
	type: "heading"
	/** Keeps the element, and its focus, when nodes before it come or go. */
	key?: string | number
	/** Text of the heading. */
	value: string
	/** Level of the heading, 3 by default. */
	level?: 2 | 3 | 4
}

/**
 * A button with a text.
 *
 * @category View nodes
 */
export interface ViewButtonNode extends ViewNodeBase {
	type: "button"
	/** Text of the button. */
	label: string
	/** Name of a Lucide icon. Nothing shows when the app does not have it. */
	icon?: string
	/** Look of the button, `secondary` by default. */
	variant?: ViewButtonVariant
	/** Size of the element. */
	size?: ViewSize
	/** Name that `reduce` and `onAction` get on a click. */
	action?: string
	/** Value that goes with the action. */
	payload?: unknown
	/** True keeps the user from using it. */
	disabled?: boolean
}

/**
 * A button with only an icon.
 *
 * @category View nodes
 */
export interface ViewIconButtonNode {
	type: "icon-button"
	/** Keeps the element, and its focus, when nodes before it come or go. */
	key?: string | number
	/** Name of the button for screen readers. */
	label: string
	/** Name of a Lucide icon. Another icon shows when the app does not have it. */
	icon: string
	/** Look of the button, `ghost` by default. */
	variant?: ViewButtonVariant
	/** Size of the element. */
	size?: ViewSize
	/** Name that `reduce` and `onAction` get on a click. */
	action?: string
	/** Value that goes with the action. */
	payload?: unknown
	/** True keeps the user from using it. */
	disabled?: boolean
}

/**
 * A field for one line.
 *
 * @category View nodes
 */
export interface ViewInputNode {
	type: "input"
	/** Keeps the element, and its focus, when nodes before it come or go. */
	key?: string | number
	/** Name of the control. */
	label?: string
	/** What the field takes, `text` by default. */
	inputType?: ViewInputType
	/** Content of the field. */
	value?: string | number
	/** Hint that shows while the field is empty. */
	placeholder?: string
	/** Smallest number. */
	min?: number
	/** Largest number. */
	max?: number
	/** Distance between two numbers. */
	step?: number
	/**
	 * Name that `reduce` and `onAction` get on each change, with the content as payload. A `number`
	 * field gives a number, or an empty text.
	 */
	action?: string
	/** True keeps the user from using it. */
	disabled?: boolean
}

/**
 * A field for several lines.
 *
 * @category View nodes
 */
export interface ViewTextareaNode {
	type: "textarea"
	/** Keeps the element, and its focus, when nodes before it come or go. */
	key?: string | number
	/** Name of the control. */
	label?: string
	/** Content of the field. */
	value?: string
	/** Hint that shows while the field is empty. */
	placeholder?: string
	/** Name that `reduce` and `onAction` get on each change, with the content as payload. */
	action?: string
	/** True keeps the user from using it. */
	disabled?: boolean
}

/**
 * A switch.
 *
 * @category View nodes
 */
export interface ViewToggleNode {
	type: "toggle"
	/** Keeps the element, and its focus, when nodes before it come or go. */
	key?: string | number
	/** Name of the control. */
	label: string
	/** Whether it is on. */
	checked: boolean
	/** Name that `reduce` and `onAction` get on a click, with the new state as payload. */
	action?: string
	/** True keeps the user from using it. */
	disabled?: boolean
}

/**
 * A checkbox.
 *
 * @category View nodes
 */
export interface ViewCheckboxNode {
	type: "checkbox"
	/** Keeps the element, and its focus, when nodes before it come or go. */
	key?: string | number
	/** Name of the control. */
	label: string
	/** Whether it has a mark. */
	checked: boolean
	/** Name that `reduce` and `onAction` get on a click, with the new state as payload. */
	action?: string
	/** True keeps the user from using it. */
	disabled?: boolean
}

/**
 * A choice of a `select` node.
 *
 * @category View nodes
 */
export interface ViewSelectOption {
	/** Payload of the action. */
	value: string
	/** What the user sees. */
	label: string
}

/**
 * A list with one choice.
 *
 * @category View nodes
 */
export interface ViewSelectNode {
	type: "select"
	/** Keeps the element, and its focus, when nodes before it come or go. */
	key?: string | number
	/** Name of the control. */
	label?: string
	/** The `value` of the chosen option, the first one by default. */
	value?: string
	/** The choices. */
	options: ViewSelectOption[]
	/** Name that `reduce` and `onAction` get on a new choice, with its `value` as payload. */
	action?: string
	/** True keeps the user from using it. */
	disabled?: boolean
}

/**
 * A slider for a number.
 *
 * @category View nodes
 */
export interface ViewSliderNode {
	type: "slider"
	/** Keeps the element, and its focus, when nodes before it come or go. */
	key?: string | number
	/** Name of the control. */
	label?: string
	/** The number. */
	value: number
	/** Smallest number, 0 by default. */
	min?: number
	/** Largest number, 100 by default. */
	max?: number
	/** Distance between two numbers, 1 by default. */
	step?: number
	/** Name that `reduce` and `onAction` get on a new number, with it as payload. */
	action?: string
	/** True keeps the user from using it. */
	disabled?: boolean
}

/**
 * An icon.
 *
 * @category View nodes
 */
export interface ViewIconNode {
	type: "icon"
	/** Keeps the element, and its focus, when nodes before it come or go. */
	key?: string | number
	/** Name of a Lucide icon. Another icon shows when the app does not have it. */
	name: string
	/** Meaning of the icon for screen readers. Omit it for decoration. */
	label?: string
	/** Color by meaning. */
	tone?: ViewTone
	/** Size of the element. */
	size?: ViewSize
}

/**
 * A line between nodes.
 *
 * @category View nodes
 */
export interface ViewSeparatorNode {
	type: "separator"
	/** Keeps the element, and its focus, when nodes before it come or go. */
	key?: string | number
}

/**
 * A list. Its children are `list-item` nodes.
 *
 * @category View nodes
 */
export interface ViewListNode extends ViewNodeBase {
	type: "list"
}

/**
 * An item of a list.
 *
 * @category View nodes
 */
export interface ViewListItemNode extends ViewNodeBase {
	type: "list-item"
	/** Name that `reduce` and `onAction` get on a click. Without it, the item is no button. */
	action?: string
	/** Value that goes with the action. */
	payload?: unknown
	/** True keeps the user from using it. */
	disabled?: boolean
}

/**
 * An area that scrolls when its children need more height.
 *
 * @category View nodes
 */
export interface ViewScrollAreaNode extends ViewNodeBase {
	type: "scroll-area"
	/** Height of the area, `md` by default. */
	size?: ViewScrollSize
}

/**
 * A small label.
 *
 * @category View nodes
 */
export interface ViewBadgeNode {
	type: "badge"
	/** Keeps the element, and its focus, when nodes before it come or go. */
	key?: string | number
	/** Text of the label. */
	value: string
	/** Color by meaning. */
	tone?: ViewTone
}

/**
 * A progress bar.
 *
 * @category View nodes
 */
export interface ViewProgressNode {
	type: "progress"
	/** Keeps the element, and its focus, when nodes before it come or go. */
	key?: string | number
	/** Progress from 0 to 100. Omit it when it is not known, and only the label shows. */
	value?: number
	/** Text beside the progress. */
	label?: string
}

/**
 * What shows when there is no content.
 *
 * @category View nodes
 */
export interface ViewEmptyNode {
	type: "empty"
	/** Keeps the element, and its focus, when nodes before it come or go. */
	key?: string | number
	/** Text to show. */
	message: string
	/** Name of a Lucide icon. Nothing shows when the app does not have it. */
	icon?: string
}

/**
 * Markdown that the app renders and sanitizes.
 *
 * @category View nodes
 */
export interface ViewMarkdownNode {
	type: "markdown"
	/** Keeps the element, and its focus, when nodes before it come or go. */
	key?: string | number
	/** The Markdown. */
	content: string
}

/**
 * A row in the style of the settings, with its children as controls.
 *
 * @category Settings
 */
export interface ViewSettingRowNode extends ViewNodeBase {
	type: "setting-row"
	/** Name of the row. */
	label: string
	/** Text below the name. */
	description?: string
	/** True keeps the user from using it. */
	disabled?: boolean
}

/**
 * A row with a title, for lists of results or files.
 *
 * @category View nodes
 */
export interface ViewItemNode extends ViewNodeBase {
	type: "item"
	/** First line. */
	title: string
	/** Text below the title. */
	description?: string
	/** Name of a Lucide icon. Nothing shows when the app does not have it. */
	icon?: string
	/** Small label at the end. */
	badge?: string
	/** Name that `reduce` and `onAction` get on a click. Without it, the row is no button. */
	action?: string
	/** Value that goes with the action. */
	payload?: unknown
	/** True keeps the user from using it. */
	disabled?: boolean
}

/**
 * A message that stands out.
 *
 * @category View nodes
 */
export interface ViewAlertNode extends ViewNodeBase {
	type: "alert"
	/** First line. */
	title?: string
	/** Text below the title. */
	message?: string
	/** Name of a Lucide icon. Nothing shows when the app does not have it. */
	icon?: string
	/** Color by meaning. */
	tone?: ViewAlertTone
}

/**
 * A tab of a `tabs` node.
 *
 * @category View nodes
 */
export interface ViewTabItem {
	/** Id of the tab. */
	value: string
	/** Name of the tab. */
	label: string
	/** Name of a Lucide icon. Nothing shows when the app does not have it. */
	icon?: string
	/** What shows while the tab is active. */
	children: ViewDescriptor
	/** True keeps the user from using it. */
	disabled?: boolean
}

/**
 * Tabs inside a view.
 *
 * @category View nodes
 */
export interface ViewTabsNode {
	type: "tabs"
	/** Keeps the element, and its focus, when nodes before it come or go. */
	key?: string | number
	/** The `value` of the active tab. */
	value: string
	/** The tabs. */
	tabs: ViewTabItem[]
	/** Name that `reduce` and `onAction` get on a click on a tab, with its `value` as payload. */
	action?: string
}

/**
 * A column of a table.
 *
 * @category View nodes
 */
export interface ViewTableColumn {
	/** Key of its cells in `cells` of each row. */
	key: string
	/** Title of the column. */
	label: string
	/** Alignment, `start` by default. */
	align?: ViewTableAlign
}

/**
 * A row of a table.
 *
 * @category View nodes
 */
export interface ViewTableRow {
	/** Keeps the element, and its focus, when nodes before it come or go. */
	key?: string | number
	/** Values by the `key` of their column. */
	cells: Record<string, ViewTableCellValue>
	/** Name that `reduce` and `onAction` get on a click on the row. */
	action?: string
	/** Value that goes with the action. */
	payload?: unknown
	/** True keeps the user from using it. */
	disabled?: boolean
}

/**
 * A table.
 *
 * @category View nodes
 */
export interface ViewTableNode {
	type: "table"
	/** Keeps the element, and its focus, when nodes before it come or go. */
	key?: string | number
	/** The columns, from the start to the end. */
	columns: ViewTableColumn[]
	/** The rows. */
	rows: ViewTableRow[]
	/** Text without rows, `No rows` by default. */
	emptyMessage?: string
}

/**
 * Any node that a view can have.
 *
 * @category View nodes
 */
export type ViewNode =
	| ViewStackNode
	| ViewRowNode
	| ViewTextNode
	| ViewHeadingNode
	| ViewButtonNode
	| ViewIconButtonNode
	| ViewInputNode
	| ViewTextareaNode
	| ViewToggleNode
	| ViewCheckboxNode
	| ViewSelectNode
	| ViewSliderNode
	| ViewIconNode
	| ViewSeparatorNode
	| ViewListNode
	| ViewListItemNode
	| ViewScrollAreaNode
	| ViewBadgeNode
	| ViewProgressNode
	| ViewEmptyNode
	| ViewMarkdownNode
	| ViewSettingRowNode
	| ViewItemNode
	| ViewAlertNode
	| ViewTabsNode
	| ViewTableNode

/**
 * What `render` returns: a node or a list of them.
 *
 * @category View nodes
 */
export type ViewDescriptor = ViewNode | ViewNode[]

/**
 * Context menu of a file, of the text of a note or of a tab.
 *
 * @category Contributions
 */
export type ContextMenuLocation = "file" | "editor" | "tab"

/**
 * Payload of a command that runs from a context menu. The desktop app does not send `selection`.
 *
 * @category Contributions
 */
export type ContextMenuActionContext =
	| { location: "file"; filePath: string }
	| { location: "editor"; filePath: string | null; selection?: { from: number; to: number } }
	| { location: "tab"; tabId: string; filePath?: string; viewId?: string }

/**
 * What an inline rule does with a match: show another text, or give it classes of `styles.css`.
 *
 * @category Markdown
 */
export type MarkdownInlineReplacement =
	| { type: "text"; content: string | ((match: RegExpExecArray) => string) }
	| { type: "mark"; className: string }

/**
 * A rule that replaces or marks text by a pattern. Needs `vault:read`. The app uses the first 100
 * of a plugin.
 *
 * @category Markdown
 */
export interface MarkdownInlineRegistration {
	/** Id inside the plugin. */
	id: string
	/** Regular expression without its slashes. */
	pattern: string
	/** Flags of the expression, `gi` by default. `g` is always on. */
	flags?: string
	/** Of two matches that start together, the one with the highest number shows. 0 by default. */
	priority?: number
	/** What shows for a match. */
	replacement: MarkdownInlineReplacement
}

/**
 * Where a rendered note shows.
 *
 * @category Markdown
 */
export type MarkdownSurface = "reading-view" | "export"

/**
 * Where a semantic rule runs. A public page counts as `export`.
 *
 * @category Markdown
 */
export type MarkdownSemanticSurface = MarkdownSurface | "live-preview"

/**
 * Unified pipeline phase for advanced markdown processors.
 *
 * @internal
 */
export type MarkdownProcessorPhase = "remark" | "rehype"

/**
 * Minimal Unified-compatible node shape exposed without depending on Unified packages.
 *
 * @internal
 */
export interface MarkdownUnifiedNode {
	type: string
	children?: MarkdownUnifiedNode[]
	[property: string]: unknown
}

/**
 * Minimal VFile-compatible shape exposed without depending on VFile packages.
 *
 * @internal
 */
export interface MarkdownUnifiedFile {
	data: Record<string, unknown>
	path?: string
	value: unknown
	[property: string]: unknown
}

/**
 * Advanced Unified transformer shape for reading/export processors.
 *
 * @internal
 */
export type MarkdownUnifiedTransformer = (
	tree: MarkdownUnifiedNode,
	file: MarkdownUnifiedFile,
) => unknown

/**
 * Advanced Unified plugin factory. Keep dependencies bundled in your plugin.
 *
 * @internal
 */
export type MarkdownUnifiedPlugin = () => MarkdownUnifiedTransformer | undefined

/**
 * A node that a semantic rule returns. The desktop app shows the `alt` of an image and ignores
 * `language`.
 *
 * @category Markdown
 */
export type MarkdownPortableNode =
	| { type: "text"; value: string }
	| { type: "container"; children: readonly MarkdownPortableNode[] }
	| { type: "span"; className?: string; children: readonly MarkdownPortableNode[] }
	| { type: "link"; href: string; children: readonly MarkdownPortableNode[] }
	| { type: "image"; src: string; alt: string }
	| { type: "code"; value: string; language?: string }

/**
 * Which nodes a semantic rule gets.
 *
 * @category Markdown
 */
export interface MarkdownNodeSelector {
	/** Only texts for now. */
	type: "text"
}

/**
 * The text that a semantic rule gets.
 *
 * @category Markdown
 */
export interface MarkdownSemanticContext {
	/** Where the text shows. */
	surface: MarkdownSemanticSurface
	/** The text as a node. */
	node: MarkdownPortableNode
	/** The text itself. */
	source: string
}

/**
 * A rule that turns text into other nodes. Needs `vault:read`. The app uses the first 100 of a
 * plugin.
 *
 * @category Markdown
 */
export interface MarkdownSemanticRegistration {
	/** Id inside the plugin. */
	id: string
	/** Which nodes the rule gets. */
	selector: MarkdownNodeSelector
	/** The rule with the highest number runs first, 0 by default. */
	priority?: number
	/**
	 * Return what shows for the whole text, or null to leave it. Must not be async. Up to 1000
	 * nodes, 20 levels deep.
	 */
	transform: (
		context: MarkdownSemanticContext,
	) => MarkdownPortableNode | readonly MarkdownPortableNode[] | null
}

/**
 * A type of callout. One with a known name changes that type.
 *
 * @category Markdown
 */
export interface CalloutTypeRegistration {
	/** Name between the brackets, such as `tip`. */
	type: string
	/** Other names of the type, up to 20. */
	aliases?: string[]
	/** Title of a callout that has none. */
	label?: string
	/** CSS color, or a variable of the theme such as `var(--accent)`. */
	color?: string
	/** CSS color of the background, or a variable of the theme. */
	backgroundColor?: string
}

/**
 * Context supplied to markdown preprocessors.
 *
 * @internal
 */
export interface MarkdownPreprocessorContext {
	surface: MarkdownSurface
}

/**
 * String preprocessor for markdown before rendering/export.
 *
 * @internal
 */
export interface MarkdownPreprocessorRegistration {
	id: string
	surfaces: readonly MarkdownSurface[]
	priority?: number
	preprocess: (markdown: string, context: MarkdownPreprocessorContext) => string | Promise<string>
}

/**
 * Advanced Unified processor registration for reading/export only.
 *
 * @internal
 */
export interface MarkdownProcessorRegistration {
	id: string
	phase: MarkdownProcessorPhase
	surfaces: readonly MarkdownSurface[]
	priority?: number
	processor: MarkdownUnifiedPlugin
}

/**
 * A tag of the vault.
 *
 * @category Context
 */
export interface TagEntry {
	/** The tag without `#`. */
	tag: string
	/** Number of notes that have it. */
	count: number
}

/**
 * Built-in type that stores the value of a property type of a plugin.
 *
 * @category Contributions
 */
export type PluginPropertyBaseType =
	| "text"
	| "number"
	| "select"
	| "person"
	| "date"
	| "checkbox"
	| "url"
	| "email"
	| "phone"

/**
 * Whether a property can have a value.
 *
 * @category Contributions
 */
export interface PluginPropertyValidationResult {
	/** False keeps the old value. */
	valid: boolean
	/** Why the value is not valid. It shows next to the properties. */
	message?: string
}

/**
 * A type of note property.
 *
 * @category Contributions
 */
export interface PluginPropertyTypeRegistration {
	/** Name of the type. Notes know it as `<plugin-id>:<type>`. */
	type: string
	/** Built-in type that stores the value. */
	baseType: PluginPropertyBaseType
	/** Name that people see. */
	displayName: string
	/** Name of a Lucide icon. */
	icon: string
	/** Turn the stored value into the one to show. The desktop app does not call it yet. */
	deserialize(value: unknown): unknown
	/** Turn a valid value into what the note stores, in the form of `baseType`. */
	serialize(value: unknown): unknown
	/** Check a value before `serialize` gets it. */
	validate(value: unknown): PluginPropertyValidationResult
}

/**
 * The active pane, or a new one at that side of it.
 *
 * @category Context
 */
export type WorkspaceOpenTarget = "active" | "left" | "right" | "top" | "bottom"

/**
 * Where a tab opens.
 *
 * @category Context
 */
export interface WorkspaceOpenOptions {
	/** Pane for the tab, `active` by default. Only views in tabs follow it. */
	target?: WorkspaceOpenTarget
	/** True opens a file again even when it has a tab. Needs a `target` other than `active`. */
	newTab?: boolean
}

/**
 * Markdown for `openMarkdownTab`.
 *
 * @category Context
 */
export interface WorkspaceMarkdownTab {
	/** Id of the tab. */
	id?: string
	/** Title of the tab. */
	title: string
	/** The Markdown. */
	content: string
}

/**
 * How a dialog opens.
 *
 * @category Context
 */
export interface ModalOpenOptions {
	/** Title in place of the `label` of the view. */
	title?: string
	/** State in place of the `initialState` of the view. */
	initialState?: Record<string, unknown>
}
