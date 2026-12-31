import type { MarkdownToolbarCommandId } from "@pitaya/editor/markdown-format-commands"

import type { MenuGroup } from "@/components/ui/menuTypes"
import type { SymbolName } from "@/components/ui/Symbol"
import type { KeyboardToolbarAction } from "@/features/note/noteChromeTypes"
import type { WritingContext } from "@/features/workspace/workspaceProtocol"

type MobileEditorCommandId =
	| "mobile.slash"
	| "mobile.insert-divider"
	| "mobile.insert-tag"
	| "mobile.insert-wikilink"
	| "mobile.indent"
	| "mobile.outdent"
	| "mobile.undo"
	| "mobile.redo"

type EditorCommandId = MarkdownToolbarCommandId | MobileEditorCommandId

interface CommandSpec {
	commandId: EditorCommandId
	label: string
	icon: SymbolName
}

const HEADING: CommandSpec = {
	commandId: "format.heading-1",
	label: "Heading",
	icon: { name: "heading", sf: "textformat.size" },
}
const BOLD: CommandSpec = {
	commandId: "format.bold",
	label: "Bold",
	icon: { name: "bold", sf: "bold" },
}
const ITALIC: CommandSpec = {
	commandId: "format.italic",
	label: "Italic",
	icon: { name: "italic", sf: "italic" },
}
const TASK: CommandSpec = {
	commandId: "format.task-list",
	label: "Task",
	icon: { name: "list-checklist", sf: "checklist" },
}
const LIST: CommandSpec = {
	commandId: "format.unordered-list",
	label: "List",
	icon: { name: "list-unordered", sf: "list.bullet" },
}
const LINK: CommandSpec = {
	commandId: "format.link",
	label: "Link",
	icon: { name: "link", sf: "link" },
}
const STRIKETHROUGH: CommandSpec = {
	commandId: "format.strikethrough",
	label: "Strikethrough",
	icon: { name: "strikethrough", sf: "strikethrough" },
}
const INLINE_CODE: CommandSpec = {
	commandId: "format.inline-code",
	label: "Inline code",
	icon: { name: "code", sf: "chevron.left.forwardslash.chevron.right" },
}
const OUTDENT: CommandSpec = {
	commandId: "mobile.outdent",
	label: "Outdent",
	icon: { name: "arrow-left", sf: "decrease.indent" },
}
const INDENT: CommandSpec = {
	commandId: "mobile.indent",
	label: "Indent",
	icon: { name: "arrow-right", sf: "increase.indent" },
}

/** Six of each, so the bar keeps its size and the buttons fit the narrowest phone. */
const barCommands: Record<WritingContext, CommandSpec[]> = {
	list: [OUTDENT, INDENT, TASK, BOLD, ITALIC, LINK],
	selection: [BOLD, ITALIC, STRIKETHROUGH, INLINE_CODE, HEADING, LINK],
	text: [HEADING, BOLD, ITALIC, TASK, LIST, LINK],
}

const historyCommands: CommandSpec[] = [
	{
		commandId: "mobile.undo",
		label: "Undo",
		icon: { name: "undo", sf: "arrow.uturn.backward" },
	},
	{
		commandId: "mobile.redo",
		label: "Redo",
		icon: { name: "redo", sf: "arrow.uturn.forward" },
	},
]

const formatCommands: CommandSpec[] = [HEADING, STRIKETHROUGH, INLINE_CODE]

const blockCommands: CommandSpec[] = [
	TASK,
	LIST,
	{
		commandId: "format.ordered-list",
		label: "Numbered list",
		icon: { name: "list-ordered", sf: "list.number" },
	},
	{
		commandId: "format.blockquote",
		label: "Quote",
		icon: { name: "quote-right", sf: "text.quote" },
	},
	{
		commandId: "format.code-block",
		label: "Code block",
		icon: { name: "braces", sf: "curlybraces" },
	},
	{
		commandId: "mobile.insert-divider",
		label: "Divider",
		icon: { name: "minus", sf: "minus" },
	},
]

const insertCommands: CommandSpec[] = [
	{
		commandId: "mobile.slash",
		label: "Slash command",
		icon: { name: "command", sf: "command" },
	},
	{ commandId: "mobile.insert-tag", label: "Tag", icon: { name: "hash", sf: "number" } },
	{
		commandId: "mobile.insert-wikilink",
		label: "Wikilink",
		icon: { name: "link", sf: "link.badge.plus" },
	},
	{ commandId: "format.image", label: "Image", icon: { name: "image", sf: "photo" } },
]

export const HIDE_KEYBOARD_ICON: SymbolName = {
	name: "chevron-down",
	sf: "keyboard.chevron.compact.down",
}

export const MORE_ICON: SymbolName = { name: "more-horizontal", sf: "ellipsis" }

function toMenuItem(spec: CommandSpec, run: (commandId: string) => void) {
	return {
		key: spec.commandId,
		label: spec.label,
		icon: spec.icon,
		onPress: () => run(spec.commandId),
	}
}

export interface KeyboardToolbarPluginItem {
	key: string
	label: string
	onPress: () => void
}

export function buildKeyboardToolbar(
	context: WritingContext,
	run: (commandId: string) => void,
	onInsertTemplate: () => void,
	pluginItems: KeyboardToolbarPluginItem[] = [],
): { actions: KeyboardToolbarAction[]; more: MenuGroup[] } {
	const bar = barCommands[context]
	const outsideBar = (commands: CommandSpec[]) =>
		commands.filter((spec) => !bar.includes(spec)).map((spec) => toMenuItem(spec, run))
	const [slash, ...inserts] = insertCommands.map((spec) => toMenuItem(spec, run))
	return {
		actions: bar.map((spec) => toMenuItem(spec, run)),
		more: [
			outsideBar(historyCommands),
			outsideBar(formatCommands),
			outsideBar(blockCommands),
			[
				...(slash ? [slash] : []),
				{
					key: "insert-template",
					label: "Insert template",
					icon: { name: "file-plus", sf: "doc.badge.plus" },
					onPress: onInsertTemplate,
				},
				...inserts,
			],
			...(pluginItems.length > 0
				? [
						pluginItems.map((item) => ({
							key: `plugin-${item.key}`,
							label: item.label,
							icon: { name: "puzzle", sf: "puzzlepiece.extension" } as const,
							onPress: item.onPress,
						})),
					]
				: []),
		],
	}
}
