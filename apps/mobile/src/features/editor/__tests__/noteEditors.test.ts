import { expect, it, vi } from "vitest"

import { type NoteEditorHandle, noteEditors } from "@/features/editor/noteEditors"

const editor = (filePath: string) => ({ filePath }) as NoteEditorHandle

it("runs a command that waits for a note only if that note shows next", () => {
	const work = vi.fn()
	const [note, other] = [editor("/vault/Note.md"), editor("/vault/Other.md")]

	noteEditors.whenInFront(note.filePath, work)
	noteEditors.leave(note.filePath)
	noteEditors.enter(note)
	expect(work).not.toHaveBeenCalled()

	noteEditors.whenInFront(other.filePath, work)
	noteEditors.enter(note)
	noteEditors.enter(other)
	expect(work).not.toHaveBeenCalled()

	noteEditors.whenInFront(note.filePath, work)
	noteEditors.enter(note)
	expect(work).toHaveBeenCalledOnce()
})
