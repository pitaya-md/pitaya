import { beforeEach, describe, expect, it, vi } from "vitest"

const disk = vi.hoisted(() => ({
	addFails: false,
	deleted: [] as string[],
	files: new Map<string, string>(),
	forgotten: [] as string[],
	noteTakesText: true,
}))

vi.mock("@pitaya/core", async () => {
	const utils = await import("@pitaya/platform/utils")
	return {
		canWriteVaultPath: () => true,
		getBaseName: utils.getBaseName,
		getParentPath: utils.getParentPath,
		getRelativePath: utils.getRelativePath,
		mutateNote: async (path: string, change: (content: string) => string) => {
			if (disk.noteTakesText) disk.files.set(path, change(disk.files.get(path) ?? ""))
		},
		noteCache: { flush: async () => undefined },
		useVaultStore: {
			getState: () => ({
				createFile: async (folder: string, name: string) => {
					disk.files.set(`${folder}/${name}.md`, "---\ncreated: today\n---\n")
					return `${folder}/${name}.md`
				},
				deleteFile: async (path: string) => {
					disk.deleted.push(path)
				},
				vault: { path: "/vault" },
			}),
		},
	}
})
vi.mock("@pitaya/platform", () => ({
	getPlatform: () => ({ fs: { readFile: async (path: string) => disk.files.get(path) ?? "" } }),
}))
vi.mock("@/features/capture/sharedItems", () => ({
	forgetSharedItem: async (id: string) => {
		disk.forgotten.push(id)
	},
}))
vi.mock("@/features/note/noteImageFiles", () => ({ attachmentDirectory: () => "/vault/My files" }))
vi.mock("@/features/note/noteAccess", () => ({ canEditNote: () => true }))
vi.mock("@/features/templates/dailyNote", () => ({
	getDailyNote: async () => "/vault/Daily.md",
	trackNewNote: async () => undefined,
}))
vi.mock("@/platform/imports", () => ({
	addFile: async (folder: string, name: string) => {
		if (disk.addFails) throw new Error("no room")
		return `${folder}/${name}`
	},
	portableName: (name: string) => name,
}))
vi.mock("@/platform/settingsState", () => ({ getSettings: () => ({}) }))
vi.mock("@/platform/templates", () => ({ findDailyNote: async () => "/vault/Daily.md" }))

const { saveShared } = await import("@/features/capture/saveShared")
const { sharedText, sharedTitle } = await import("@/features/capture/sharedContent")

const empty = { files: [], id: "1", text: "", title: "" }
const photo = { location: "/inbox/0", name: "Sea (1).png", type: "image/png" }

describe("what is shared", () => {
	it("becomes a link only when it is one address", () => {
		const link = { ...empty, text: "https://a.com/b_(c)\n", title: "A [new] page" }
		expect(sharedText(link)).toBe("[A \\[new\\] page](https://a.com/b_%28c%29)")
		expect(sharedText({ ...empty, text: "see https://a.com" })).toBe("see https://a.com")
		expect(sharedText({ ...empty, text: "javascript:alert(1)" })).toBe("javascript:alert(1)")
	})

	it("is named after its title, its first line or its file", () => {
		expect(sharedTitle({ ...empty, text: "# Milk\nand bread" })).toBe("Milk")
		expect(sharedTitle({ ...empty, files: [photo] })).toBe("Sea (1)")
		expect(sharedTitle({ ...empty, text: "word ".repeat(40) }).length).toBeLessThanOrEqual(80)
	})
})

describe("saveShared", () => {
	beforeEach(() => {
		disk.addFails = false
		disk.deleted = []
		disk.files.clear()
		disk.forgotten = []
		disk.noteTakesText = true
	})

	it("adds text and pictures to the end of the daily note", async () => {
		disk.files.set("/vault/Daily.md", "Morning\n")
		await saveShared({ ...empty, files: [photo], text: "Look" }, "daily-note")
		expect(disk.files.get("/vault/Daily.md")).toBe(
			"Morning\n\nLook\n\n![Sea (1).png](./My%20files/Sea%20%281%29.png)\n",
		)
		expect(disk.forgotten).toEqual(["1"])
	})

	it("keeps the item and leaves nothing behind when a file does not come", async () => {
		disk.addFails = true
		await expect(saveShared({ ...empty, files: [photo] }, "new-note")).rejects.toThrow("no room")
		expect(disk.deleted).toEqual(["/vault/Sea (1).md"])
		expect(disk.forgotten).toEqual([])
	})

	it("keeps the item when the note did not take it", async () => {
		disk.noteTakesText = false
		await expect(saveShared({ ...empty, text: "Milk" }, "daily-note")).rejects.toThrow()
		expect(disk.deleted).toEqual([])
		expect(disk.forgotten).toEqual([])
	})
})
