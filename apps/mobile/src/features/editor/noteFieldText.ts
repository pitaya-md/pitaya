import type { NoteCursor } from "@/features/editor/noteEditors"
import type { NoteDocumentSnapshot, NoteTextUpdate } from "@/notes/noteDocumentSession"

import type { FieldNote, FieldText } from "../../../modules/pitaya-core/noteField"

type Field = Pick<FieldNote, "open" | "rename" | "close" | "read" | "reload" | "catchUp" | "noteIsSaved">

interface ShownNote {
	filePath: string
	/** The last text that the field and the note had in common. */
	text: string
	revision: number
	/** The version of the field that the note has. */
	version: number
}

interface NoteFieldTextOptions<F extends Field> {
	field: () => F | null
	/** Lets others write in the note that the field just opened. */
	share: (field: F, filePath: string) => Promise<void>
	canEdit: (filePath: string) => boolean
	/** Returns the first revision of the note that has the text. */
	commit: (filePath: string, text: string, update: NoteTextUpdate) => Promise<number>
	/** The note as it is now. Another screen or a closing note can have written in it. */
	latest: (filePath: string) => NoteDocumentSnapshot | null
	/** Writes what was committed into the file. */
	save: (filePath: string) => Promise<void>
	onClosed: (filePath: string) => void
	onCursor: (filePath: string, cursor: NoteCursor) => void
	onSettled: (error: unknown) => void
}

/** How often to try again when others write in a note that closes. */
const CLOSE_ATTEMPTS = 5

function cursorAt(text: string, offset: number): NoteCursor {
	const before = text.slice(0, offset)
	const lineStart = before.lastIndexOf("\n") + 1
	return { line: before.split("\n").length, column: offset - lineStart + 1, offset }
}

/**
 * Keeps the text of the native field and that of the open note the same. What was written in the
 * field goes to the note first. Only then does the field take a newer text, which has both.
 */
export function createNoteFieldText<F extends Field>({
	canEdit,
	commit,
	field,
	latest,
	onClosed,
	onCursor,
	onSettled,
	save,
	share,
}: NoteFieldTextOptions<F>) {
	/** Notes whose last text was refused. */
	const lost = new Set<string>()
	let note: ShownNote | null = null
	let waiting: NoteDocumentSnapshot | null = null
	/** Whether the note may not have all that was written. */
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
		if (waiting) waiting = latest(waiting.filePath) ?? waiting
		if (!note || waiting?.filePath !== note.filePath || waiting.text !== note.text) return
		note = { ...note, revision: waiting.textRevision }
		waiting = null
	}

	/** What the person wrote goes to the file also without the right to, which refuses and keeps it. */
	function updateOf({ filePath, revision, version }: ShownNote, read: FieldText): NoteTextUpdate {
		const isTypedHere = read.typedVersion > version
		return {
			baseRevision: revision,
			persist: isTypedHere || (read.mayWrite && canEdit(filePath)),
			prepare: isTypedHere && !read.leavesStamps,
		}
	}

	/**
	 * Returns whether the note has all that was written. It asks the field, because the event of the
	 * last key can arrive after the person left the note.
	 */
	async function deliver(target: F): Promise<boolean> {
		while (note) {
			const wasEdited = isEdited
			isEdited = false
			const read = await target.read()
			if (!read) {
				if (wasEdited) lost.add(note.filePath)
				note = null
				return true
			}
			onCursor(note.filePath, cursorAt(read.text.slice(read.start), read.cursor))
			if (read.version === note.version) {
				if (isEdited) continue
				return true
			}
			if (read.text !== note.text) {
				try {
					accepted = await commit(note.filePath, read.text, updateOf(note, read))
				} catch (error) {
					isEdited = true
					onSettled(error)
					return false
				}
				onSettled(null)
			}
			note = { ...note, text: read.text, version: read.version }
			skipSameText()
		}
		return true
	}

	/** The others hear that this device left only after the file has the text. */
	async function leave(target: F): Promise<void> {
		for (let attempt = 0; note && attempt < CLOSE_ATTEMPTS; attempt++) {
			await target.catchUp()
			if (!(await deliver(target)) || !note) break
			await save(note.filePath).catch(onSettled)
			if (await target.close(note.version)) break
		}
		await target.close(null)
		if (!note) return
		if (isEdited) lost.add(note.filePath)
		onClosed(note.filePath)
		note = null
		isEdited = false
	}

	async function open(target: F, next: NoteDocumentSnapshot) {
		await leave(target)
		const { filePath, text, textRevision } = latest(next.filePath) ?? next
		accepted = 0
		await target.open(filePath, text)
		note = { filePath, text, revision: textRevision, version: 0 }
		await share(target, filePath).catch(onSettled)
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
			} else if (next.textRevision >= accepted) {
				const version = await target.reload(next.text, note.version)
				if (version === null) {
					waiting ??= next
				} else {
					note = { ...note, text: next.text, revision: next.textRevision, version }
				}
			}
		}
	}

	return {
		show(next: NoteDocumentSnapshot): Promise<void> {
			waiting = next
			const waitsForPause = isTyping && note?.filePath === next.filePath
			return waitsForPause ? Promise.resolve() : inTurn(settle)
		},
		/** The open note has another path now. */
		rename(oldPath: string, newPath: string): Promise<void> {
			const isOpen = note?.filePath === oldPath
			if (note && isOpen) note = { ...note, filePath: newPath }
			if (waiting?.filePath === oldPath) waiting = { ...waiting, filePath: newPath }
			if (lost.delete(oldPath)) lost.add(newPath)
			return inTurn(async () => {
				const target = field()
				if (!target || !isOpen || note?.filePath !== newPath) return
				await target.rename(newPath)
				await share(target, newPath)
			})
		},
		markEdited(isTyped: boolean): void {
			isEdited = true
			isTyping ||= isTyped
		},
		/** The person stopped typing. */
		flush(): Promise<void> {
			isTyping = false
			return inTurn(settle)
		},
		/** The note has to have the text now, with what others wrote a moment ago. */
		catchUp(): Promise<void> {
			isTyping = false
			return inTurn(async () => {
				if (note) await field()?.catchUp()
				await settle()
			})
		},
		/** Another device looks after the file once it has the text of now. */
		saveFor(number: number): Promise<void> {
			return inTurn(async () => {
				const target = field()
				if (!target) return
				try {
					if ((await deliver(target)) && note) await save(note.filePath)
				} finally {
					await target.noteIsSaved(number)
				}
			})
		},
		/** For another account. */
		shareAgain(): Promise<void> {
			return inTurn(async () => {
				const target = field()
				if (target && note) await share(target, note.filePath)
			})
		},
		/** Fails when the last text of the note was not accepted. */
		close(filePath: string): Promise<void> {
			isTyping = false
			return inTurn(async () => {
				await settle()
				const target = field()
				if (target && note?.filePath === filePath) await leave(target)
				if (lost.delete(filePath)) throw new Error("The last text of the note was not saved.")
			})
		},
	}
}
