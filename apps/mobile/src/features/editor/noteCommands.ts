import { parseHotkey } from "@/commands/hotkeyParser"
import type { HotkeyBinding } from "@/commands/hotkeyTypes"
import type { CommandEntry } from "@/commands/types"

import type { NoteShortcut } from "../../../modules/pitaya-core/noteField"

type CommandRow = readonly [id: string, label: string, aliases: readonly string[], keys?: string]

const FORMAT: readonly CommandRow[] = [
	["format.bold", "Bold", ["bold"], "mod+b"],
	["format.italic", "Italic", ["italic"], "mod+i"],
	["format.strikethrough", "Strikethrough", ["strikethrough"], "mod+shift+x"],
	["format.inline-code", "Inline Code", ["inline-code"], "mod+`"],
	[
		"format.inline-math",
		"Inline Formula",
		["math", "formula", "equation", "latex", "inline-math"],
	],
	["format.link", "Insert Link", ["insert-link", "link"], "mod+k"],
	["format.image", "Insert Image", ["insert-image", "image"], "mod+shift+k"],
	["format.heading-1", "Heading 1", ["heading-1"], "mod+alt+1"],
	["format.heading-2", "Heading 2", ["heading-2"], "mod+alt+2"],
	["format.heading-3", "Heading 3", ["heading-3"], "mod+alt+3"],
	["format.blockquote", "Blockquote", ["blockquote"], "mod+shift+."],
	["format.code-block", "Code Block", ["code-block"], "mod+shift+`"],
	["format.math-block", "Formula Block", ["math block", "block math", "display math"]],
	["format.callout", "Callout", ["callout", "note-callout"]],
	["format.task-list", "Task List / Toggle Done", ["task-list", "toggle-task"], "mod+l"],
	["format.unordered-list", "Unordered List", ["unordered-list"], "mod+shift+l"],
	["format.ordered-list", "Ordered List", ["ordered-list"], "mod+shift+o"],
	["format.table", "Insert Table", ["insert-table", "table"], "mod+shift+y"],
]

const EDITOR: readonly CommandRow[] = [
	["editor.find", "Find in File", ["find"], "mod+f"],
	["editor.toggle-fold", "Toggle Fold", ["fold", "toggle-fold"], "mod+alt+["],
	["editor.unfold-current", "Unfold Current Fold", ["unfold", "unfold-current"], "mod+alt+]"],
	["editor.fold-all", "Fold All", ["fold-all"]],
	["editor.unfold-all", "Unfold All", ["unfold-all"]],
	["editor.copy-line", "Copy Line", ["copy-line"]],
	["editor.duplicate-line", "Duplicate Line", ["duplicate-line"]],
	["editor.turn-into-text", "Turn into Text", ["turn-text", "remove-formatting"]],
]

const TABLE: readonly CommandRow[] = [
	["table.add-row-above", "Add Row Above", ["table-row-above"]],
	["table.add-row-below", "Add Row Below", ["table-row-below"], "mod+enter"],
	["table.add-row-end", "Add Row at End", ["table-row-end"]],
	["table.add-column-left", "Add Column Left", ["table-column-left"]],
	["table.add-column-right", "Add Column Right", ["table-column-right"]],
	["table.add-column-end", "Add Column at End", ["table-column-end"]],
	["table.align-left", "Align Column Left", ["table-align-left"]],
	["table.align-center", "Align Column Center", ["table-align-center"]],
	["table.align-right", "Align Column Right", ["table-align-right"]],
	["table.duplicate-row", "Duplicate Row", ["table-duplicate-row"]],
	["table.duplicate-column", "Duplicate Column", ["table-duplicate-column"]],
	["table.move-row-up", "Move Row Up", ["table-move-row-up"]],
	["table.move-row-down", "Move Row Down", ["table-move-row-down"]],
	["table.move-column-left", "Move Column Left", ["table-move-column-left"]],
	["table.move-column-right", "Move Column Right", ["table-move-column-right"]],
	["table.copy-markdown", "Copy Table as Markdown", ["table-copy-markdown"]],
	["table.copy-tsv", "Copy Table as TSV", ["table-copy-tsv"]],
	["table.copy-row-tsv", "Copy Row as TSV", ["table-copy-row-tsv"]],
	["table.copy-column-tsv", "Copy Column as TSV", ["table-copy-column-tsv"]],
	["table.copy-selection-tsv", "Copy Selection as TSV", ["table-copy-selection-tsv"]],
	["table.delete-row", "Delete Row", ["table-delete-row"]],
	["table.delete-column", "Delete Column", ["table-delete-column"]],
	["table.clear-cell", "Clear Cell", ["table-clear-cell"]],
	["table.clear-selection", "Clear Selection", ["table-clear-selection"]],
	["table.delete", "Delete Table", ["delete-table"]],
]

const CATEGORIES = { Format: FORMAT, Editor: EDITOR, Table: TABLE }

const FOLDS: ReadonlySet<string> = new Set([
	"editor.toggle-fold",
	"editor.unfold-current",
	"editor.fold-all",
	"editor.unfold-all",
])

/** What the native editor does, for the palette and the keys of a keyboard. */
export function createNoteCommands(run: (commandId: string) => void): CommandEntry[] {
	return Object.entries(CATEGORIES).flatMap(([category, rows]) =>
		rows.map(([id, label, aliases, keys]) => ({
			id,
			label,
			category,
			aliases: [...aliases],
			hotkey: keys ? ({ defaultKeys: keys, scope: "editor" } as const) : undefined,
			execute: () => run(id),
		})),
	)
}

export function noteShortcuts(
	bindings: readonly HotkeyBinding[],
	isOfEditor: (commandId: string) => boolean,
): NoteShortcut[] {
	return bindings.flatMap(({ enabled, id, keys, label }) => {
		const { alt, key, mod, shift } = parseHotkey(keys)
		if (!enabled || !mod || !key || !isOfEditor(id)) return []
		return [{ command: id, label, key, withAlt: alt, withShift: shift }]
	})
}

const IDS = new Set(Object.values(CATEGORIES).flatMap((rows) => rows.map(([id]) => id)))

export const isNoteCommand = (commandId: string): boolean => IDS.has(commandId)

export const foldsLines = (commandId: string): boolean => FOLDS.has(commandId)

export const copiesText = (commandId: string): boolean =>
	commandId === "editor.copy-line" || commandId.startsWith("table.copy-")
