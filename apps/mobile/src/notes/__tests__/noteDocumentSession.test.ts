import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"

const PATH = "/vault/Note.md"
const BY_HAND = { persist: true, prepare: true }
const disk = vi.hoisted(() => ({ content: "" }))
const joinTypedText = vi.hoisted(() =>
	vi.fn(async (_base: string, typed: string, current: string) => typed + current),
)

vi.mock("@/platform", () => ({
	getPlatform: () => ({
		fs: {
			joinTypedText,
			getFileMetadata: async () => ({ createdAt: 1, modifiedAt: 2 }),
			hashFile: async () => disk.content,
			readFile: async () => disk.content,
			readFileSnapshot: async () => ({
				content: disk.content,
				hash: disk.content,
				metadata: { createdAt: 1, modifiedAt: 2 },
			}),
			writeFile: async (_path: string, content: string) => {
				disk.content = content
			},
		},
	}),
	initPlatform: vi.fn(),
}))

const { noteCache } = await import("@/notes/noteCache")
const { openNoteDocumentSession } = await import("@/notes/noteDocumentSession")

async function changeOutside(content: string): Promise<void> {
	disk.content = content
	await noteCache.handleExternalChange(PATH, content)
}

describe("typing over an outside change", () => {
	beforeEach(async () => {
		noteCache.clear()
		joinTypedText.mockClear()
		disk.content = "one\n"
		await noteCache.read(PATH)
	})

	afterEach(() => noteCache.clear())

	it("joins the typed text with the new one and shows the result", async () => {
		const onChange = vi.fn()
		const session = openNoteDocumentSession(PATH, { onChange })
		expect(session.updateText("one\ntwo\n", { baseRevision: 1, ...BY_HAND })).toBe(true)
		await noteCache.flush(PATH)
		await changeOutside("outside\n")

		expect(session.updateText("one\ntwo\nthree\n", { baseRevision: 1, ...BY_HAND })).toBe(false)
		expect(await session.joinText("one\ntwo\nthree\n", 1)).toBe(true)
		expect(joinTypedText).toHaveBeenCalledWith("one\ntwo\n", "one\ntwo\nthree\n", "outside\n")
		const joined = "one\ntwo\nthree\noutside\n"
		expect(onChange.mock.lastCall?.[0]).toMatchObject({ text: joined, textRevision: 3 })
		await noteCache.flush(PATH)
		expect(disk.content).toBe(joined)
	})

	it("uses what was already typed as the base of the next text", async () => {
		const session = openNoteDocumentSession(PATH, { onChange: vi.fn() })
		await changeOutside("outside\n")
		await Promise.all([session.joinText("one\na", 1), session.joinText("one\nab", 1)])
		expect(joinTypedText.mock.calls[0]?.[0]).toBe("one\n")
		expect(joinTypedText.mock.calls[1]?.[0]).toBe("one\na")
	})

	it("joins again when the note changes meanwhile", async () => {
		const session = openNoteDocumentSession(PATH, { onChange: vi.fn() })
		await changeOutside("outside\n")
		joinTypedText.mockImplementationOnce(async (_base, typed, current) => {
			await changeOutside("later\n")
			return typed + current
		})
		expect(await session.joinText("one\ntwo\n", 1)).toBe(true)
		await noteCache.flush(PATH)
		expect(disk.content).toBe("one\ntwo\nlater\n")
	})

	it("writes the text of a note that was left meanwhile", async () => {
		const session = openNoteDocumentSession(PATH, { onChange: vi.fn() })
		await changeOutside("outside\n")
		const joined = session.joinText("one\ntwo\n", 1)
		session.dispose()
		expect(await joined).toBe(true)
		await noteCache.flush(PATH)
		expect(disk.content).toBe("one\ntwo\noutside\n")
	})

	it("joins a change of the file with text that waits to be saved", async () => {
		const onChange = vi.fn()
		const session = openNoteDocumentSession(PATH, { onChange })
		session.updateText("one\ntwo\n", { baseRevision: 1, ...BY_HAND })
		await changeOutside("outside\n")
		expect(joinTypedText).toHaveBeenCalledWith("one\n", "one\ntwo\n", "outside\n")
		expect(onChange.mock.lastCall?.[0]).toMatchObject({
			text: "one\ntwo\noutside\n",
			textRevision: 2,
		})
		await noteCache.flush(PATH)
		expect(disk.content).toBe("one\ntwo\noutside\n")
	})

	it("does not save over a change that nobody told it about", async () => {
		const session = openNoteDocumentSession(PATH, { onChange: vi.fn() })
		session.updateText("one\ntwo\n", { baseRevision: 1, ...BY_HAND })
		disk.content = "outside\n"
		await noteCache.flush(PATH)
		expect(disk.content).toBe("one\ntwo\noutside\n")
	})

	it("writes the last letters under the new path of a renamed note", async () => {
		const session = openNoteDocumentSession(PATH, { onChange: vi.fn() })
		const renamed = "/vault/Renamed.md"
		noteCache.renamePath(PATH, renamed)
		expect(session.updateText("one\ntwo\n", { baseRevision: 1, ...BY_HAND })).toBe(true)
		expect(noteCache.getEntry(PATH)).toBeUndefined()
		expect(noteCache.getEntry(renamed)).toMatchObject({ content: "one\ntwo\n", dirty: true })
	})

	it("catches up with what another session of the note wrote", () => {
		const behind = openNoteDocumentSession(PATH, { onChange: vi.fn() })
		const ahead = openNoteDocumentSession(PATH, { onChange: vi.fn() })
		ahead.updateText("one\ntwo\n", { baseRevision: 1, ...BY_HAND })
		behind.catchUp()
		expect(behind.getSnapshot()).toMatchObject({ text: "one\ntwo\n", textRevision: 2 })
	})
})
