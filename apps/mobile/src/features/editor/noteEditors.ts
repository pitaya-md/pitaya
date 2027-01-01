import type { NoteSuggestion } from "../../../modules/pitaya-core"

export interface FindResult {
	current: number
	total: number
}

/** The cursor of the open note, with lines and columns from one. */
export interface NoteCursor {
	line: number
	column: number
	offset: number
}

/** What the cursor is in, which decides the actions above the keyboard. */
export type WritingContext = "text" | "list" | "selection"

/** The editor of one screen. */
export interface NoteEditorHandle {
	readonly filePath: string
	/** Gives the note all that was written, with what others wrote a moment ago. */
	flush(): Promise<void>
	run(commandId: string, payload?: unknown): void
	find(query: string, direction?: "next" | "prev"): Promise<FindResult>
	choose(suggestion: NoteSuggestion): void
	/** Puts the cursor where it was when the person left the note. */
	returnToCursor(): Promise<void>
}

const mounted = new Set<NoteEditorHandle>()
/** What to do once the note is in front. Only the last request counts. */
let waiting: { filePath: string; work: () => void } | null = null
let current: NoteEditorHandle | null = null

/** The editors of the screens that are open. The last one that was in front takes the commands. */
export const noteEditors = {
	add(editor: NoteEditorHandle): () => void {
		mounted.add(editor)
		return () => {
			mounted.delete(editor)
			if (current === editor) current = null
		}
	},
	/** The screen is in front, and shows its note. */
	enter(editor: NoteEditorHandle): void {
		current = editor
		const request = waiting
		waiting = null
		if (request?.filePath === editor.filePath) request.work()
	},
	/** The person left the screen of the note, maybe before it could show. */
	leave(filePath: string): void {
		if (waiting?.filePath === filePath) waiting = null
	},
	/** Also for a note whose screen is about to open. */
	whenInFront(filePath: string, work: () => void): void {
		if (current?.filePath === filePath) return work()
		waiting = { filePath, work }
	},
	getPath: () => current?.filePath ?? null,
	run: (commandId: string, payload?: unknown) => current?.run(commandId, payload),
	choose: (suggestion: NoteSuggestion) => current?.choose(suggestion),
	returnToCursor: async () => current?.returnToCursor(),
	async find(query: string, direction?: "next" | "prev"): Promise<FindResult> {
		return current?.find(query, direction) ?? { current: 0, total: 0 }
	},
	async flush(): Promise<void> {
		await Promise.all(Array.from(mounted, (editor) => editor.flush()))
	},
	showLine(filePath: string, line: number): void {
		noteEditors.whenInFront(filePath, () => noteEditors.run("mobile.reveal-line", line))
	},
}
