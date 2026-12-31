import type { EditorView } from "@codemirror/view"
import { type HostClient, HostError } from "../client"
import type { EditorCommand, EditorEdit, EditorState } from "../host"
import { missingApi } from "../missing"
import {
	indentLines,
	toggleInline,
	toggleList,
	toggleQuote,
	toggleTask,
	unindentLines,
} from "./formatting"
import { viewOfNote } from "./hidden-view"
import { type Change, difference, mapOffset } from "./text-change"

export interface EditorPosition {
	line: number
	ch: number
}

interface EditorChange {
	text: string
	from: EditorPosition
	to?: EditorPosition
}

interface EditorRangeOrCaret {
	from: EditorPosition
	to?: EditorPosition
}

interface EditorTransaction {
	replaceSelection?: string
	changes?: EditorChange[]
	selections?: EditorRangeOrCaret[]
	selection?: EditorRangeOrCaret
}

interface OffsetRange {
	anchor: number
	head: number
}

const wordPattern = /[\p{L}\p{N}_]/u

/** Works on the host's document. Every edit names the version it was computed from. */
export class Editor {
	readonly $client: HostClient
	$state: EditorState | null = null
	$lineStarts: number[] | null = null
	$view: EditorView | null = null

	constructor(client: HostClient) {
		this.$client = client
	}

	/** Undocumented. */
	get cm(): EditorView {
		this.$view ??= viewOfNote(this)
		return this.$view
	}

	getDoc(): this {
		return this
	}

	refresh(): void {}

	getValue(): string {
		return this.$read().text
	}

	setValue(content: string): void {
		this.$edit([{ from: 0, to: this.$read().text.length, insert: content }], null)
	}

	getLine(line: number): string {
		const starts = this.$starts()
		const start = starts[line]
		if (start === undefined) return ""
		const next = starts[line + 1]
		return this.$read().text.slice(start, next === undefined ? undefined : next - 1)
	}

	setLine(line: number, text: string): void {
		this.replaceRange(text, { line, ch: 0 }, { line, ch: this.getLine(line).length })
	}

	lineCount(): number {
		return this.$starts().length
	}

	lastLine(): number {
		return this.lineCount() - 1
	}

	getSelection(): string {
		const { text } = this.$read()
		return this.$ranges()
			.map(({ anchor, head }) => text.slice(Math.min(anchor, head), Math.max(anchor, head)))
			.join("\n")
	}

	somethingSelected(): boolean {
		return this.$ranges().some(({ anchor, head }) => anchor !== head)
	}

	getRange(from: EditorPosition, to: EditorPosition): string {
		return this.$read().text.slice(this.posToOffset(from), this.posToOffset(to))
	}

	replaceSelection(replacement: string): void {
		const changes = this.$ranges()
			.map(({ anchor, head }) => ({
				from: Math.min(anchor, head),
				to: Math.max(anchor, head),
				insert: replacement,
			}))
			.sort((left, right) => left.from - right.from)
		const carets = changes.map(({ to }) => mapOffset(to, changes))
		this.$edit(
			changes,
			carets.map((caret) => ({ anchor: caret, head: caret })),
		)
	}

	replaceRange(replacement: string, from: EditorPosition, to: EditorPosition = from): void {
		this.$edit(
			[{ from: this.posToOffset(from), to: this.posToOffset(to), insert: replacement }],
			null,
		)
	}

	getCursor(side: "from" | "to" | "head" | "anchor" = "head"): EditorPosition {
		const { anchor, head } = this.$ranges()[0] as OffsetRange
		const offsets = {
			anchor,
			head,
			from: Math.min(anchor, head),
			to: Math.max(anchor, head),
		}
		return this.offsetToPos(offsets[side])
	}

	listSelections(): { anchor: EditorPosition; head: EditorPosition }[] {
		return this.$ranges().map(({ anchor, head }) => ({
			anchor: this.offsetToPos(anchor),
			head: this.offsetToPos(head),
		}))
	}

	setCursor(position: EditorPosition | number, ch = 0): void {
		this.setSelection(typeof position === "number" ? { line: position, ch } : position)
	}

	setSelection(anchor: EditorPosition, head: EditorPosition = anchor): void {
		this.setSelections([{ anchor, head }])
	}

	setSelections(ranges: { anchor: EditorPosition; head?: EditorPosition }[]): void {
		this.$edit(
			[],
			ranges.map(({ anchor, head = anchor }) => ({
				anchor: this.posToOffset(anchor),
				head: this.posToOffset(head),
			})),
		)
	}

	focus(): void {
		this.$run("focus")
	}

	blur(): void {
		this.$run("blur")
	}

	hasFocus(): boolean {
		return this.$read().focused
	}

	getScrollInfo(): never {
		throw missingApi("Editor.getScrollInfo")
	}

	scrollTo(): void {
		throw missingApi("Editor.scrollTo")
	}

	scrollIntoView({ from, to = from }: EditorRangeOrCaret, center = false): void {
		this.$client.query({
			type: "editor.reveal",
			from: this.posToOffset(from),
			to: this.posToOffset(to),
			center,
		})
	}

	undo(): void {
		this.$run("undo")
	}

	redo(): void {
		this.$run("redo")
	}

	/** This method and the next six are undocumented. */
	toggleMarkdownFormatting(kind: string): void {
		toggleInline(this, kind)
	}

	toggleBulletList(): void {
		toggleList(this, "bullet")
	}

	toggleNumberList(): void {
		toggleList(this, "number")
	}

	toggleCheckList(cycle = false): void {
		if (cycle) toggleTask(this)
		else toggleList(this, "check")
	}

	toggleBlockquote(): void {
		toggleQuote(this)
	}

	indentList(): void {
		indentLines(this)
	}

	unindentList(): void {
		unindentLines(this)
	}

	exec(command: string): void {
		throw missingApi(`Editor.exec("${command}")`)
	}

	transaction(transaction: EditorTransaction): void {
		if (transaction.replaceSelection !== undefined) {
			this.replaceSelection(transaction.replaceSelection)
		}
		const changes = (transaction.changes ?? [])
			.map(({ from, to = from, text }) => ({
				from: this.posToOffset(from),
				to: this.posToOffset(to),
				insert: text,
			}))
			.sort((left, right) => left.from - right.from)
		const selections =
			transaction.selections ?? (transaction.selection ? [transaction.selection] : null)
		if (changes.length > 0) this.$edit(changes, null)
		if (selections) {
			this.setSelections(selections.map(({ from, to = from }) => ({ anchor: from, head: to })))
		}
	}

	wordAt(position: EditorPosition): { from: EditorPosition; to: EditorPosition } | null {
		const text = this.getLine(position.line)
		let start = position.ch
		let end = position.ch
		while (start > 0 && wordPattern.test(text.charAt(start - 1))) start--
		while (end < text.length && wordPattern.test(text.charAt(end))) end++
		if (start === end) return null
		return { from: { line: position.line, ch: start }, to: { line: position.line, ch: end } }
	}

	posToOffset({ line, ch }: EditorPosition): number {
		const starts = this.$starts()
		const { text } = this.$read()
		if (line < 0) return 0
		const start = starts[line]
		if (start === undefined) return text.length
		const end = starts[line + 1] === undefined ? text.length : (starts[line + 1] as number) - 1
		return Math.min(start + Math.max(0, ch), end)
	}

	offsetToPos(offset: number): EditorPosition {
		const starts = this.$starts()
		let low = 0
		let high = starts.length - 1
		while (low < high) {
			const middle = (low + high + 1) >> 1
			if ((starts[middle] as number) <= offset) low = middle
			else high = middle - 1
		}
		return { line: low, ch: offset - (starts[low] as number) }
	}

	processLines<Value>(
		read: (line: number, text: string) => Value | null,
		write: (line: number, text: string, value: Value | null) => EditorChange | undefined,
		ignoreEmpty = true,
	): void {
		const changes: EditorChange[] = []
		const from = this.getCursor("from").line
		const to = this.getCursor("to").line
		const lines: { line: number; text: string; value: Value | null }[] = []
		for (let line = from; line <= to; line++) {
			const text = this.getLine(line)
			if (ignoreEmpty && text.trim() === "" && from !== to) continue
			lines.push({ line, text, value: read(line, text) })
		}
		for (const { line, text, value } of lines) {
			const change = write(line, text, value)
			if (change) changes.push(change)
		}
		this.transaction({ changes })
	}

	$run(command: EditorCommand): void {
		this.$client.query({ type: "editor.command", command })
		this.$refresh()
	}

	$refresh(): void {
		this.$state = null
		this.$lineStarts = null
	}

	/** The note stays open behind the tab of another plugin, where nobody can edit it. */
	get $isShown(): boolean {
		this.$state ??= this.$client.query<EditorState | null>({ type: "editor.state" })
		return this.$state !== null
	}

	$read(): EditorState {
		if (!this.$isShown || !this.$state) throw new Error("No editor is active")
		return this.$state
	}

	$ranges(): OffsetRange[] {
		return this.$read().selections
	}

	$starts(): number[] {
		if (!this.$lineStarts) {
			const { text } = this.$read()
			this.$lineStarts = [0]
			for (let index = text.indexOf("\n"); index !== -1; index = text.indexOf("\n", index + 1)) {
				this.$lineStarts.push(index + 1)
			}
		}
		return this.$lineStarts
	}

	$edit(changes: Change[], selections: OffsetRange[] | null): void {
		const { version } = this.$read()
		const edit: EditorEdit = { version, changes, selections }
		try {
			this.$state = this.$client.query<EditorState>({ type: "editor.edit", edit })
		} catch (error) {
			if (!(error instanceof HostError) || error.code !== "conflict") throw error
			const moved = this.$moveToLatest(edit)
			if (!moved) throw error
			this.$state = this.$client.query<EditorState>({ type: "editor.edit", edit: moved })
		}
		this.$lineStarts = null
	}

	/** The text can change elsewhere after the plugin read it, which is no harm to other places. */
	$moveToLatest({ changes, selections }: EditorEdit): EditorEdit | null {
		const { path, text } = this.$read()
		this.$refresh()
		const latest = this.$read()
		if (latest.path !== path) return null
		const other = difference(text, latest.text)
		if (changes.some(({ from, to }) => from <= other.to && to >= other.from)) return null
		// Selections are places in the text that the edit makes.
		const start = mapOffset(other.from, changes)
		const shift = other.insert.length - (other.to - other.from)
		const move = (offset: number) => (offset < start ? offset : offset + shift)
		return {
			version: latest.version,
			changes: changes.map(({ from, to, insert }) => ({
				from: mapOffset(from, [other]),
				to: mapOffset(to, [other]),
				insert,
			})),
			selections:
				selections?.map(({ anchor, head }) => ({ anchor: move(anchor), head: move(head) })) ?? null,
		}
	}
}
