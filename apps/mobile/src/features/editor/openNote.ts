import type { NoteCursor } from "@/features/editor/noteEditors"
import { createNoteFieldText } from "@/features/editor/noteFieldText"
import { canEditNote } from "@/features/note/noteAccess"
import { keepText } from "@/features/sync/keepText"
import { noteCache } from "@/notes/noteCache"
import {
	type NoteDocumentSession,
	type NoteDocumentSnapshot,
	type NoteTextUpdate,
	openNoteDocumentSession,
} from "@/notes/noteDocumentSession"
import { toCorePath } from "@/platform/coreVaults"
import { useAuthStore } from "@/stores/authStore"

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
	const { location, path } = await toCorePath(filePath)
	await note.showPlugins(location, path)
	const user = useAuthStore.getState().user
	if (!user) return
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
	/** The note that the screen asked for last. */
	let wanted: NoteDocumentSession | null = null
	/** Notes that got this path while they were open, and that the screen does not know by it yet. */
	const renamed = new Set<string>()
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

	/** The note as it is now, also with what another screen wrote. */
	function latest(filePath: string): NoteDocumentSnapshot | null {
		const session = sessions.get(filePath)
		session?.catchUp()
		return session?.getSnapshot() ?? null
	}

	const text = createNoteFieldText<FieldNote>({
		field: () => (isShown ? fieldNote : null),
		share,
		canEdit: canEditNote,
		commit,
		latest,
		save: (filePath) => noteCache.flush(filePath),
		onClosed: (filePath) => noteCache.restoreDiskContent(filePath),
		onCursor(filePath, cursor) {
			place = { filePath, offset: cursor.offset }
			onCursor(filePath, cursor)
		},
		onSettled,
	})

	async function show(): Promise<void> {
		const session = wanted
		if (!session?.getSnapshot() || !isShown) return
		const { filePath } = session
		const holder = holders.get(filePath)
		if (holder !== note) {
			if (holder && !isInFront) return
			holders.set(filePath, note)
			await holder?.letGo(filePath)
		}
		const shown = latest(session.filePath)
		if (!shown || wanted !== session || holders.get(shown.filePath) !== note) return
		await text.show(shown)
		onOpen(session.filePath)
	}

	const stopFollowing = noteCache.onPathChange((oldPath, newPath) => {
		const session = sessions.get(oldPath)
		if (!session || !newPath) return
		sessions.delete(oldPath)
		sessions.set(newPath, session)
		renamed.add(newPath)
		if (place?.filePath === oldPath) place = { ...place, filePath: newPath }
		const isHeld = holders.get(oldPath) === note
		if (isHeld) {
			holders.delete(oldPath)
			holders.set(newPath, note)
		}
		text.rename(oldPath, newPath).catch(onSettled)
		if (isHeld) onOpen(newPath)
	})

	function close(filePath: string, session: NoteDocumentSession): Promise<boolean> {
		if (wanted === session) wanted = null
		const closed = text
			.close(filePath)
			.then(() => true)
			.catch(() => false)
			.then((isSaved) => {
				const path = session.filePath
				if (sessions.get(path) === session) sessions.delete(path)
				session.dispose()
				const isLast = holders.get(path) === note
				if (isLast) holders.delete(path)
				if (isLast && isInFront) lastPlace = place
				return isSaved && isLast
			})
		closing = Promise.all([closing, closed])
		return closed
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
		/**
		 * Returns what closes the note, and answers whether no other screen has it and the file took its
		 * text. A note that only got another path stays open, for the `open` with that path.
		 */
		open(filePath: string): () => Promise<boolean> {
			const isRenamed = renamed.delete(filePath)
			const session =
				(isRenamed && sessions.get(filePath)) ||
				openNoteDocumentSession(filePath, {
					onChange(snapshot) {
						onChange(snapshot)
						show().catch(onSettled)
					},
					onError,
				})
			sessions.set(filePath, session)
			wanted = session
			show().catch(onSettled)
			return async () => (session.filePath === filePath ? close(filePath, session) : false)
		},
		/** The screen went away. */
		release(): void {
			stopFollowing()
			for (const filePath of renamed) {
				const session = sessions.get(filePath)
				if (session) void close(filePath, session)
			}
			void closing.then(() => fieldNote.release())
		},
	}
	return note
}

export type OpenNote = ReturnType<typeof createOpenNote>
