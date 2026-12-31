import type { EditorEdit } from "../host"
import { reportMissing } from "../missing"
import type { Editor } from "./editor"

type Change = EditorEdit["changes"][number]

interface OffsetRange {
	anchor: number
	head: number
}

const markers: Record<string, string> = {
	bold: "**",
	italic: "*",
	strikethrough: "~~",
	highlight: "==",
	code: "`",
	math: "$",
	comment: "%%",
}

type ListKind = "bullet" | "number" | "check"

const LIST_ITEM = /^(\s*)(?:([-*+])|(\d+)[.)])\s(?:\[(.)\]\s)?/

/** Whether `marker` stands at `offset` and is not part of a longer run of the same character. */
function hasMarker(text: string, offset: number, marker: string): boolean {
	if (!text.startsWith(marker, offset)) return false
	const character = marker.charAt(0)
	let start = offset
	let end = offset + marker.length
	while (text.charAt(start - 1) === character) start--
	while (text.charAt(end) === character) end++
	const length = end - start
	return length === marker.length || (character === "*" && length === 3)
}

/** Puts the marker around each selection, or around the word at the cursor, or takes it away. */
export function toggleInline(editor: Editor, kind: string): void {
	const marker = markers[kind]
	if (!marker) {
		reportMissing(`Editor.toggleMarkdownFormatting("${kind}")`)
		return
	}
	const text = editor.getValue()
	const size = marker.length
	const changes: Change[] = []
	const selections: OffsetRange[] = []
	let shift = 0
	const ranges = [...editor.$ranges()].sort(
		(left, right) => Math.min(left.anchor, left.head) - Math.min(right.anchor, right.head),
	)
	for (const { anchor, head } of ranges) {
		let from = Math.min(anchor, head)
		let to = Math.max(anchor, head)
		if (from === to) {
			const word = editor.wordAt(editor.offsetToPos(from))
			if (word) [from, to] = [editor.posToOffset(word.from), editor.posToOffset(word.to)]
		}
		const isInside =
			to - from >= size * 2 && hasMarker(text, from, marker) && hasMarker(text, to - size, marker)
		const isAround = hasMarker(text, from - size, marker) && hasMarker(text, to, marker)
		let moved = size
		if (isInside) {
			changes.push({ from, to: from + size, insert: "" }, { from: to - size, to, insert: "" })
			moved = 0
		} else if (isAround) {
			changes.push({ from: from - size, to: from, insert: "" })
			changes.push({ from: to, to: to + size, insert: "" })
			moved = -size
		} else {
			changes.push({ from, to: from, insert: marker }, { from: to, to, insert: marker })
		}
		const inner = isInside ? to - from - size * 2 : to - from
		const place = (offset: number) => shift + from + moved + Math.min(offset - from, inner)
		selections.push({ anchor: place(anchor), head: place(head) })
		shift += isInside || isAround ? -size * 2 : size * 2
	}
	editor.$edit(changes, selections)
}

/** Changes the lines of the selections. The text after a line's start keeps its selection. */
function rewriteLines(editor: Editor, rewrite: (line: string, index: number) => string): void {
	const from = editor.getCursor("from").line
	const to = editor.getCursor("to").line
	const { anchor, head } = editor.$ranges()[0] as OffsetRange
	const changes: Change[] = []
	const moves: { end: number; by: number }[] = []
	for (let line = from; line <= to; line++) {
		const before = editor.getLine(line)
		const after = rewrite(before, line - from)
		if (before === after) continue
		let kept = 0
		while (kept < before.length && kept < after.length) {
			if (before.charAt(before.length - 1 - kept) !== after.charAt(after.length - 1 - kept)) break
			kept++
		}
		const start = editor.posToOffset({ line, ch: 0 })
		const end = start + before.length - kept
		changes.push({ from: start, to: end, insert: after.slice(0, after.length - kept) })
		moves.push({ end, by: after.length - before.length })
	}
	if (changes.length === 0) return
	const place = (offset: number) =>
		moves.reduce((moved, { end, by }) => (offset >= end ? moved + by : moved), offset)
	editor.$edit(changes, [{ anchor: place(anchor), head: place(head) }])
}

function listKind(line: string): ListKind | null {
	const item = LIST_ITEM.exec(line)
	if (!item) return null
	if (item[4] !== undefined) return "check"
	return item[2] === undefined ? "number" : "bullet"
}

export function toggleList(editor: Editor, kind: ListKind): void {
	const lines = editor.getRange(
		{ line: editor.getCursor("from").line, ch: 0 },
		{ line: editor.getCursor("to").line, ch: Number.MAX_SAFE_INTEGER },
	)
	const isOn = lines.split("\n").every((line) => listKind(line) === kind)
	rewriteLines(editor, (line, index) => {
		const item = LIST_ITEM.exec(line)
		const indent = item?.[1] ?? /^\s*/.exec(line)?.[0] ?? ""
		const content = line.slice(item?.[0].length ?? indent.length)
		if (isOn) return indent + content
		if (kind === "number") return `${indent}${index + 1}. ${content}`
		return `${indent}- ${kind === "check" ? "[ ] " : ""}${content}`
	})
}

/** Marks an open task as done and the other way round. Other lines become open tasks. */
export function toggleTask(editor: Editor): void {
	rewriteLines(editor, (line) => {
		const item = LIST_ITEM.exec(line)
		if (item?.[4] === undefined) {
			const start = item?.[0] ?? `${/^\s*/.exec(line)?.[0] ?? ""}- `
			return `${start}[ ] ${line.slice(item?.[0].length ?? start.length - 2)}`
		}
		const box = item[0].lastIndexOf("[")
		return `${line.slice(0, box + 1)}${item[4] === " " ? "x" : " "}${line.slice(box + 2)}`
	})
}

export function toggleQuote(editor: Editor): void {
	const from = editor.getCursor("from").line
	const isOn = editor.getLine(from).startsWith(">")
	rewriteLines(editor, (line) => (isOn ? line.replace(/^> ?/, "") : `> ${line}`))
}

export function indentLines(editor: Editor): void {
	rewriteLines(editor, (line) => `\t${line}`)
}

export function unindentLines(editor: Editor): void {
	rewriteLines(editor, (line) => line.replace(/^(?:\t| {1,4})/, ""))
}

/** The commands of Obsidian's editor that plugins run by their ids. */
export const editorCommands = new Map<string, (editor: Editor) => void>([
	["editor:focus", (editor) => editor.focus()],
	["editor:toggle-bold", (editor) => toggleInline(editor, "bold")],
	["editor:toggle-italics", (editor) => toggleInline(editor, "italic")],
	["editor:toggle-strikethrough", (editor) => toggleInline(editor, "strikethrough")],
	["editor:toggle-highlight", (editor) => toggleInline(editor, "highlight")],
	["editor:toggle-code", (editor) => toggleInline(editor, "code")],
	["editor:toggle-inline-math", (editor) => toggleInline(editor, "math")],
	["editor:toggle-comments", (editor) => toggleInline(editor, "comment")],
	["editor:toggle-blockquote", toggleQuote],
	["editor:toggle-bullet-list", (editor) => toggleList(editor, "bullet")],
	["editor:toggle-numbered-list", (editor) => toggleList(editor, "number")],
	["editor:toggle-checklist-status", toggleTask],
	["editor:indent-list", indentLines],
	["editor:unindent-list", unindentLines],
])
