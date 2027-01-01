import { CollabNoteDocument, type CollabRegistryEntry } from "@pitaya/collab"
import { afterEach, beforeEach, expect, it, vi } from "vitest"

vi.mock("@pitaya/platform", () => ({
	getPlatform: () => ({
		fs: {
			readFileSnapshot: async () => ({
				content: "one",
				hash: "hash",
				metadata: { createdAt: 1, modifiedAt: 2 },
			}),
		},
	}),
}))

import { noteCache } from "../noteCache"
import { attachCollabPersistence } from "./collabPersistence"

const NOTE = "/vault/note.md"
const TYPING = "typing"

beforeEach(async () => {
	noteCache.clear()
	await noteCache.read(NOTE)
})

afterEach(() => noteCache.clear())

it("holds what was typed while the right to write went away, and not what others wrote", async () => {
	const noteDocument = new CollabNoteDocument()
	noteDocument.undoManager.trackedOrigins.add(TYPING)
	noteDocument.seed({ frontmatter: "", body: "one" })
	const snapshot = { ready: true, status: "live", canWrite: false }
	const session = { getSnapshot: () => snapshot, subscribe: () => () => {} }
	const entry = { filePath: NOTE, noteDocument, session } as unknown as CollabRegistryEntry
	const detach = attachCollabPersistence(entry)

	noteDocument.applyParts({ frontmatter: "", body: "one two" }, "others")
	await Promise.resolve()
	expect(noteCache.getEntry(NOTE)).toMatchObject({ content: "one two", dirty: false })

	noteDocument.doc.transact((transaction) => {
		transaction.local = false
		noteDocument.body.insert(7, " three")
	}, TYPING)
	await Promise.resolve()
	expect(noteCache.getEntry(NOTE)).toMatchObject({ content: "one two three", dirty: true })
	detach()
})
