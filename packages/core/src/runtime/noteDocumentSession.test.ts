import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"

const PATH = "/vault/Note.md"
const HEAD = "---\ntags: []\n---\n"
const disk = vi.hoisted(() => ({ content: "" }))

vi.mock("@pitaya/platform", () => ({
	getPlatform: () => ({
		fs: {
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
	const mergeBodies = vi.fn((_base: string, typed: string, current: string) => typed + current)

	beforeEach(async () => {
		noteCache.clear()
		mergeBodies.mockClear()
		disk.content = `${HEAD}one\n`
		await noteCache.read(PATH)
	})

	afterEach(() => noteCache.clear())

	it("joins the typed text with the new body and shows the result", async () => {
		const onChange = vi.fn()
		const session = openNoteDocumentSession(PATH, { mergeBodies, onChange })
		expect(session.updateBody("one\ntwo\n", { baseRevision: 1 })).toBe(true)
		await noteCache.flush(PATH)
		await changeOutside(`${HEAD}outside\n`)

		expect(session.updateBody("one\ntwo\nthree\n", { baseRevision: 1 })).toBe(true)
		expect(mergeBodies).toHaveBeenCalledWith("one\ntwo\n", "one\ntwo\nthree\n", "outside\n")
		const joined = "one\ntwo\nthree\noutside\n"
		expect(onChange.mock.lastCall?.[0]).toMatchObject({ body: joined, revision: 3 })
		await noteCache.flush(PATH)
		expect(disk.content).toBe(`${HEAD}${joined}`)
	})

	it("uses the same base while the page has not seen the new body", async () => {
		const session = openNoteDocumentSession(PATH, { mergeBodies, onChange: vi.fn() })
		await changeOutside(`${HEAD}outside\n`)
		session.updateBody("one\na", { baseRevision: 1 })
		session.updateBody("one\nab", { baseRevision: 1 })
		expect(mergeBodies.mock.lastCall?.[0]).toBe("one\n")
	})

	it("refuses the text when nothing can join it", async () => {
		const session = openNoteDocumentSession(PATH, { onChange: vi.fn() })
		await changeOutside(`${HEAD}outside\n`)
		expect(session.updateBody("one\ntwo\n", { baseRevision: 1 })).toBe(false)
	})
})
