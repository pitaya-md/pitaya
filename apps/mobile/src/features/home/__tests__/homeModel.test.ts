import type { FileEntry } from "@pitaya/platform"
import { describe, expect, it } from "vitest"

import { noteFolderName, selectBookmarkedNotes, selectRecentNotes } from "@/features/home/homeModel"

const VAULT = "/mobile-vaults/one"

function note(path: string, mtime: number, isDir = false): FileEntry {
	return { isDir, mtime, name: path.split("/").at(-1) ?? "", path: `${VAULT}/${path}` } as FileEntry
}

function names(entries: FileEntry[]): string[] {
	return entries.map((entry) => entry.name)
}

describe("start screen", () => {
	it("shows the last edited notes, without folders, hidden files and other files", () => {
		const files = [
			note("old.md", 1),
			note("Classes", 99, true),
			note(".pitaya/inbox.md", 98),
			note("photo.png", 97),
			note("Classes/new.md", 9),
			note("middle.md", 5),
			note("newest.md", 12),
		]
		expect(names(selectRecentNotes(files, VAULT, 3))).toEqual(["newest.md", "new.md", "middle.md"])
	})

	it("keeps the order of the bookmarks and leaves out notes that are gone", () => {
		const files = [note("a.md", 1), note("b.md", 2), note("c.md", 3)]
		const bookmarks = ["c.md", "gone.md", "a.md"].map((path) => ({ addedAt: 0, path }))
		expect(names(selectBookmarkedNotes(bookmarks, files, VAULT))).toEqual(["c.md", "a.md"])
	})

	it("names the folder of a note, but not the vault", () => {
		expect(noteFolderName(`${VAULT}/Classes/2027/a.md`, VAULT)).toBe("2027")
		expect(noteFolderName(`${VAULT}/a.md`, VAULT)).toBeNull()
	})
})
