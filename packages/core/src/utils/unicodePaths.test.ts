import { getPlatform, type Platform } from "@pitaya/platform"
import { VAULT_FILES } from "@pitaya/platform/utils"
import { describe, expect, it, vi } from "vitest"
import { listLocalVersions } from "../history/localHistory"
import { normalizeBookmarksDocument } from "../stores/bookmarksStore"
import { setVaultRuntimeState } from "../stores/vaultRuntime"
import { createAccessEvaluator } from "../sync/access"

const NFC = "coleção/ação.md"
const NFD = NFC.normalize("NFD")

describe("text that names a note in decomposed Unicode", () => {
	it("reads saved bookmarks as one NFC entry", () => {
		const bookmarks = normalizeBookmarksDocument("/vault", { items: [NFD, NFC] })

		expect(bookmarks.map((bookmark) => bookmark.path)).toEqual([NFC])
	})

	it("applies access rules", () => {
		const access = createAccessEvaluator({
			all: false,
			base: "edit",
			rules: [{ path: "coleção/".normalize("NFD"), level: "none" }],
		})

		expect(access.canRead(NFC)).toBe(false)
		expect(access.canRead(NFD)).toBe(false)
	})

	it("keeps the local history saved under the old key", async () => {
		const history = `/vault/${VAULT_FILES.history}`
		setVaultRuntimeState("/vault", async () => undefined)
		vi.mocked(getPlatform).mockReturnValue({
			fs: {
				readFile: async () => JSON.stringify({ version: 1, notes: { [NFD]: "note-id" } }),
				listDir: async (path: string) =>
					path === `${history}/note-id`
						? [{ name: "1000-edit-abc.txt", path: "", isDir: false, size: 3 }]
						: [],
			},
		} as unknown as Platform)

		expect(await listLocalVersions(`/vault/${NFC}`)).toHaveLength(1)
	})
})
