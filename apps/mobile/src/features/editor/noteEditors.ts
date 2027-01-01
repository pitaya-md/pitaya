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
}

const mounted = new Set<NoteEditorHandle>()
const places = new Map<string, number>()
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
	enter(editor: NoteEditorHandle): void {
		current = editor
	},
	getPath: () => current?.filePath ?? null,
	run: (commandId: string, payload?: unknown) => current?.run(commandId, payload),
	choose: (suggestion: NoteSuggestion) => current?.choose(suggestion),
	async find(query: string, direction?: "next" | "prev"): Promise<FindResult> {
		return current?.find(query, direction) ?? { current: 0, total: 0 }
	},
	async flush(): Promise<void> {
		await Promise.all(Array.from(mounted, (editor) => editor.flush()))
	},
	/** For a note that is about to open. */
	requestLine(filePath: string, line: number): void {
		places.set(filePath, line)
	},
	takeLine(filePath: string): number | null {
		const line = places.get(filePath) ?? null
		places.delete(filePath)
		return line
	},
}
