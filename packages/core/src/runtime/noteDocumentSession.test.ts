import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"

const PATH = "/vault/Note.md"
const HEAD = "---\ntags: []\n---\n"
const disk = vi.hoisted(() => ({ content: "" }))
const joinTypedText = vi.hoisted(() =>
	vi.fn(async (_base: string, typed: string, current: string) => typed + current),
)

vi.mock("@pitaya/platform", () => ({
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

const { noteCache } = await import("../noteCache")
const { openNoteDocumentSession } = await import("./noteDocumentSession")

async function changeOutside(content: string): Promise<void> {
	disk.content = content
	await noteCache.handleExternalChange(PATH, content)
}

describe("typing over an outside change", () => {
	beforeEach(async () => {
		noteCache.clear()
		joinTypedText.mockClear()
		disk.content = `${HEAD}one\n`
		await noteCache.read(PATH)
	})

	afterEach(() => noteCache.clear())

	it("joins the typed text with the new body and shows the result", async () => {
		const onChange = vi.fn()
		const session = openNoteDocumentSession(PATH, { onChange })
		expect(session.updateBody("one\ntwo\n", { baseRevision: 1 })).toBe(true)
		await noteCache.flush(PATH)
		await changeOutside(`${HEAD}outside\n`)

		expect(session.updateBody("one\ntwo\nthree\n", { baseRevision: 1 })).toBe(false)
		expect(await session.joinBody("one\ntwo\nthree\n", 1)).toBe(true)
		expect(joinTypedText).toHaveBeenCalledWith("one\ntwo\n", "one\ntwo\nthree\n", "outside\n")
		const joined = "one\ntwo\nthree\noutside\n"
		expect(onChange.mock.lastCall?.[0]).toMatchObject({ body: joined, revision: 3 })
		await noteCache.flush(PATH)
		expect(disk.content).toBe(`${HEAD}${joined}`)
	})

	it("uses what was already typed as the base of the next text", async () => {
		const session = openNoteDocumentSession(PATH, { onChange: vi.fn() })
		await changeOutside(`${HEAD}outside\n`)
		await Promise.all([session.joinBody("one\na", 1), session.joinBody("one\nab", 1)])
		expect(joinTypedText.mock.calls[0]?.[0]).toBe("one\n")
		expect(joinTypedText.mock.calls[1]?.[0]).toBe("one\na")
	})

	it("joins again when the note changes meanwhile", async () => {
		const session = openNoteDocumentSession(PATH, { onChange: vi.fn() })
		await changeOutside(`${HEAD}outside\n`)
		joinTypedText.mockImplementationOnce(async (_base, typed, current) => {
			await changeOutside(`${HEAD}later\n`)
			return typed + current
		})
		expect(await session.joinBody("one\ntwo\n", 1)).toBe(true)
		await noteCache.flush(PATH)
		expect(disk.content).toBe(`${HEAD}one\ntwo\nlater\n`)
	})

	it("writes the text of a note that was left meanwhile", async () => {
		const session = openNoteDocumentSession(PATH, { onChange: vi.fn() })
		await changeOutside(`${HEAD}outside\n`)
		const joined = session.joinBody("one\ntwo\n", 1)
		session.dispose()
		expect(await joined).toBe(true)
		await noteCache.flush(PATH)
		expect(disk.content).toBe(`${HEAD}one\ntwo\noutside\n`)
	})

	it("joins a change of the file with text that waits to be saved", async () => {
		const onChange = vi.fn()
		const session = openNoteDocumentSession(PATH, { onChange })
		session.updateBody("one\ntwo\n", { baseRevision: 1 })
		await changeOutside(`outside\n`)
		expect(joinTypedText).toHaveBeenCalledWith(`${HEAD}one\n`, `${HEAD}one\ntwo\n`, "outside\n")
		expect(onChange.mock.lastCall?.[0]).toMatchObject({ body: "one\ntwo\noutside\n", revision: 2 })
		await noteCache.flush(PATH)
		expect(disk.content).toBe(`${HEAD}one\ntwo\noutside\n`)
	})

	it("does not save over a change that nobody told it about", async () => {
		const session = openNoteDocumentSession(PATH, { onChange: vi.fn() })
		session.updateBody("one\ntwo\n", { baseRevision: 1 })
		disk.content = "outside\n"
		await noteCache.flush(PATH)
		expect(disk.content).toBe(`${HEAD}one\ntwo\noutside\n`)
	})
})
