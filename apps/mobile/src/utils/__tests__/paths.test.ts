import { describe, expect, it } from "vitest"

import { createDefaultSyncPreferences, shouldIgnoreSyncPath } from "@/sync/syncRules"
import { getBaseName, joinPath, normalizePath, toVaultRelativePath } from "@/utils/paths"
import { toFileEntry } from "@/vault/vaultFiles"

const NFC = "ação.md"
const NFD = NFC.normalize("NFD")

describe("Unicode paths", () => {
	it("gives every spelling of a name the same path", () => {
		expect(NFD).not.toBe(NFC)
		expect(normalizePath(`/vault/${NFD}`)).toBe(`/vault/${NFC}`)
		expect(joinPath("/vault", NFD)).toBe(`/vault/${NFC}`)
		expect(getBaseName(`/vault/${NFD}`)).toBe(NFC)
		expect(toVaultRelativePath(`/cofre-não/${NFD}`, "/cofre-não".normalize("NFD"))).toBe(NFC)
	})

	it("composes Hangul and leaves other scripts and percent-encoded URIs alone", () => {
		expect(normalizePath("한글.md".normalize("NFD"))).toBe("한글.md")
		expect(normalizePath("日本語/é.md")).toBe("日本語/é.md")
		expect(normalizePath("file:///a/a%CC%83.md")).toBe("file:///a/a%CC%83.md")
	})

	it("normalizes the name and the path of a file entry", () => {
		const entry = toFileEntry({ isDir: false, mtimeMs: 0, name: NFD, path: `/v/${NFD}`, size: 0 })
		expect([entry.name, entry.path]).toEqual([NFC, `/v/${NFC}`])
	})

	it("applies an ignored folder whichever way either side spells it", () => {
		const defaults = createDefaultSyncPreferences()
		const ignoring = (folder: string) => ({ ...defaults, excludedPaths: [folder] })
		for (const folder of ["coleção/", "coleção/".normalize("NFD")]) {
			expect(shouldIgnoreSyncPath("coleção/a.md", ignoring(folder))).toBe(true)
			expect(shouldIgnoreSyncPath("coleção/a.md".normalize("NFD"), ignoring(folder))).toBe(true)
		}
	})
})
