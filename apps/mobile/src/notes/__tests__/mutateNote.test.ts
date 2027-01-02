import { expect, it, vi } from "vitest"

import { mutateNote } from "@/notes/mutateNote"
import { getPlatform, type Platform } from "@/platform"

vi.mock("@/platform", () => import("@/stores/__tests__/mockPlatform"))

it("a sync that writes a closed note during a change is not overwritten", async () => {
	const path = "/vault/Note.md"
	let disk = "mine"
	const fs = {
		readFile: async () => disk,
		async editFile(_path: string, base: string, text: string) {
			if (disk !== base) return false
			disk = text
			return true
		},
	}
	vi.mocked(getPlatform).mockReturnValue({ fs } as unknown as Platform)
	let isFirst = true
	const mutation = await mutateNote(path, async (text) => {
		if (isFirst) disk = "mine and from a sync"
		isFirst = false
		return `${text}, changed`
	})
	expect(disk).toBe("mine and from a sync, changed")
	expect(mutation?.previous).toBe("mine and from a sync")
})
