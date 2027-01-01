import type { WorkspaceCursor, WorkspaceDocument } from "@/features/workspace/workspaceProtocol"
import type { NoteFieldHandle } from "../../../modules/pitaya-core/noteField"

type Field = Pick<NoteFieldHandle, "open" | "close" | "read" | "reload">

interface FieldNote {
	filePath: string
	/** The last text that the field and the note had in common. */
	body: string
	revision: number
	/** The version of the field that the note has. */
	version: number
}

interface NoteFieldTextOptions {
	field: () => Field | null
	/** Returns the first revision of the note that has the text. */
	commit: (filePath: string, body: string, revision: number) => Promise<number>
	onCursor: (cursor: WorkspaceCursor) => void
	onSettled: (error: unknown) => void
}

function cursorAt(text: string, offset: number): WorkspaceCursor {
	const before = text.slice(0, offset)
	const lineStart = before.lastIndexOf("\n") + 1
	return { line: before.split("\n").length, column: offset - lineStart + 1, offset }
}

/**
 * Keeps the text of the native field and that of the open note the same. What the person typed goes
 * to the note first. Only then does the field take a newer text, which has both.
 */
export function createNoteFieldText({ commit, field, onCursor, onSettled }: NoteFieldTextOptions) {
	/** Notes whose last text was refused. */
	const lost = new Set<string>()
	let note: FieldNote | null = null
	let waiting: WorkspaceDocument | null = null
	/** Whether the note may not have all that was typed. */
	let isEdited = false
	/** The next key of a phone keyboard is lost when the text changes under it. */
	let isTyping = false
	let accepted = 0
	let underWay: Promise<unknown> = Promise.resolve()

	function inTurn<T>(work: () => Promise<T>): Promise<T> {
		const result = underWay.then(work)
		underWay = result.catch(() => undefined)
		return result
	}

	/** The note can have the text of the field already, with a newer revision. */
	function skipSameText(): void {
		if (!note || waiting?.filePath !== note.filePath || waiting.body !== note.body) return
		note = { ...note, revision: waiting.revision }
		waiting = null
	}

	/**
	 * Returns whether the note has all that was typed. It asks the field, because the event of the
	 * last key can arrive after the person left the note.
	 */
	async function deliver(target: Field): Promise<boolean> {
		while (note) {
			const wasEdited = isEdited
			isEdited = false
			const typed = await target.read()
			if (!typed) {
				if (wasEdited) lost.add(note.filePath)
				note = null
				return true
			}
			if (typed.version === note.version) {
				if (isEdited) continue
				return true
			}
			onCursor(cursorAt(typed.text, typed.cursor))
			if (typed.text !== note.body) {
				try {
					accepted = await commit(note.filePath, typed.text, note.revision)
				} catch (error) {
					isEdited = true
					onSettled(error)
					return false
				}
				onSettled(null)
			}
			note = { ...note, body: typed.text, version: typed.version }
			skipSameText()
		}
		return true
	}

	async function open(target: Field, { body, filePath, revision }: WorkspaceDocument) {
		if (note && isEdited) lost.add(note.filePath)
		isEdited = false
		accepted = 0
		await target.open(filePath, body)
		note = { filePath, body, revision, version: 0 }
	}

	async function settle(): Promise<void> {
		const target = field()
		while (target) {
			const isDelivered = await deliver(target)
			skipSameText()
			const next = waiting
			const isOther = next !== null && next.filePath !== note?.filePath
			if (!next || (!isDelivered && !isOther)) return
			waiting = null
			if (!note || isOther) {
				await open(target, next)
			} else if (next.revision >= accepted) {
				const version = await target.reload(next.body, note.version)
				if (version === null) {
					waiting ??= next
				} else {
					note = { ...note, body: next.body, revision: next.revision, version }
				}
			}
		}
	}

	return {
		show(document: WorkspaceDocument): Promise<void> {
			waiting = document
			const waitsForPause = isTyping && note?.filePath === document.filePath
			return waitsForPause ? Promise.resolve() : inTurn(settle)
		},
		markEdited(): void {
			isEdited = true
			isTyping = true
		},
		/** The person stopped typing, or the note has to have the text now. */
		flush(): Promise<void> {
			isTyping = false
			return inTurn(settle)
		},
		/** Fails when the last text of the note was not accepted. */
		close(filePath: string): Promise<void> {
			isTyping = false
			return inTurn(async () => {
				await settle()
				if (note?.filePath === filePath) {
					if (isEdited) lost.add(filePath)
					note = null
					isEdited = false
					await field()?.close()
				}
				if (lost.delete(filePath)) throw new Error("The last text of the note was not saved.")
			})
		},
	}
}

export type NoteFieldText = ReturnType<typeof createNoteFieldText>
