import {
	type NoteDocumentSession,
	type NoteDocumentSnapshot,
	type NoteTextUpdate,
	noteCache,
	openNoteDocumentSession,
	useAuthStore,
} from "@pitaya/core"

import { createNoteFieldText } from "@/features/editor/noteFieldText"
import type { NoteCursor } from "@/features/editor/noteEditors"
import { canEditNote } from "@/features/note/noteAccess"
import { keepText } from "@/features/sync/keepText"
import { toCorePath } from "@/platform/coreVaults"
import { createFieldNote, type FieldNote } from "../../../modules/pitaya-core/noteField"

const STALE_COMMIT_ERROR = "The note changed before this edit could be applied."

interface OpenNoteOptions {
	onChange: (snapshot: NoteDocumentSnapshot) => void
	onCursor: (filePath: string, cursor: NoteCursor) => void
	/** The note could not be read. */
	onError: (error: unknown) => void
	/** The field shows a note. */
	onOpen: (filePath: string) => void
	/** What was written was accepted, or why it was not. */
	onSettled: (error: unknown) => void
}

/** Only one screen has a note open, also when two show the same one. */
const holders = new Map<string, OpenNote>()

interface Place {
	filePath: string
	offset: number
}

/** Where the cursor was in the note that the person left last. */
let lastPlace: Place | null = null

export const lastCursor = (filePath: string): number | null =>
	lastPlace?.filePath === filePath ? lastPlace.offset : null

async function share(note: FieldNote, filePath: string): Promise<void> {
	const user = useAuthStore.getState().user
	if (!user) return
	const { location, path } = await toCorePath(filePath)
	await note.share(location, path, user.userId, user.displayName?.trim() || user.email)
}

/** The note of one screen: its session with the file, and its text in the native field. */
export function createOpenNote({
	onChange,
	onCursor,
	onError,
	onOpen,
	onSettled,
}: OpenNoteOptions) {
	const fieldNote = createFieldNote()
	const sessions = new Map<string, NoteDocumentSession>()
	let isShown = false
	let isInFront = false
	let latest: NoteDocumentSnapshot | null = null
	let closing: Promise<unknown> = Promise.resolve()
	let place: Place | null = null

	/** Returns the first revision of the note that has the text. */
	async function commit(filePath: string, text: string, update: NoteTextUpdate): Promise<number> {
		const session = sessions.get(filePath)
		if (!session?.getSnapshot()) throw new Error("No note is open")
		if (!session.updateText(text, update)) {
			if (!(await session.joinText(text, update.baseRevision))) throw new Error(STALE_COMMIT_ERROR)
		}
		return session.getSnapshot()?.textRevision ?? update.baseRevision
	}

	const text = createNoteFieldText<FieldNote>({
		field: () => (isShown ? fieldNote : null),
		share,
		canEdit: canEditNote,
		commit,
		latest(filePath) {
			const session = sessions.get(filePath)
			session?.catchUp()
			return session?.getSnapshot() ?? null
		},
		save: (filePath) => noteCache.flush(sessions.get(filePath)?.filePath ?? filePath),
		onClosed: (filePath) => noteCache.restoreDiskContent(filePath),
		onCursor(filePath, cursor) {
			place = { filePath, offset: cursor.offset }
			onCursor(filePath, cursor)
		},
		onSettled,
	})

	async function show(): Promise<void> {
		if (!latest || !isShown) return
		const { filePath } = latest
		const holder = holders.get(filePath)
		if (holder !== note) {
			if (holder && !isInFront) return
			holders.set(filePath, note)
			await holder?.letGo(filePath)
		}
		const shown = latest
		if (!shown) return
		await text.show(shown)
		onOpen(shown.filePath)
	}

	fieldNote.addListener("saveWanted", ({ number }) => {
		text.saveFor(number).catch(onSettled)
	})
	fieldNote.addListener("textSetAside", (event) => noteCache.tellTextSetAside(event.note))
	fieldNote.addListener("textUnkept", (event) => keepText(event.note, event.text))

	const note = {
		fieldNote,
		markEdited: text.markEdited,
		flush: text.flush,
		catchUp: text.catchUp,
		shareAgain: text.shareAgain,
		/** The field is on the screen, and can take the text. */
		async start(): Promise<void> {
			await fieldNote.isShown()
			isShown = true
			await show()
		},
		async setInFront(next: boolean): Promise<void> {
			const isLeft = isInFront && !next
			isInFront = next
			if (next) return show()
			await text.catchUp()
			if (isLeft) lastPlace = place
		},
		/** Another screen shows the note from now on. */
		letGo: (filePath: string) => text.close(filePath).catch(onSettled),
		/** Returns what closes the note, and answers whether no other screen has it and the file took its text. */
		open(filePath: string): () => Promise<boolean> {
			const session = openNoteDocumentSession(filePath, {
				onChange(snapshot) {
					latest = snapshot
					onChange(snapshot)
					show().catch(onSettled)
				},
				onError,
			})
			sessions.set(filePath, session)
			return () => {
				if (latest?.filePath === filePath) latest = null
				const closed = text
					.close(filePath)
					.then(() => true)
					.catch(() => false)
					.then((isSaved) => {
						sessions.delete(filePath)
						session.dispose()
						const isLast = holders.get(filePath) === note
						if (isLast) holders.delete(filePath)
						if (isLast && isInFront) lastPlace = place
						return isSaved && isLast
					})
				closing = closed
				return closed
			}
		},
		/** The screen went away. */
		release(): void {
			void closing.then(() => fieldNote.release())
		},
	}
	return note
}

export type OpenNote = ReturnType<typeof createOpenNote>
