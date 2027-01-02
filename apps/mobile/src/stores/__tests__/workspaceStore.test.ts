import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"

import { noteCache } from "@/notes/noteCache"
import {
	getActiveTab,
	getRecentFilePaths,
	type Tab,
	useWorkspaceStore,
} from "@/stores/workspaceStore"

vi.mock("@/platform", () => import("@/stores/__tests__/mockPlatform"))

const workspace = () => useWorkspaceStore.getState()
const openPaths = () => workspace().tabs.map((tab) => tab.filePath)
const activePath = () => getActiveTab(workspace())?.filePath

function openAndGetTab(filePath: string): Tab {
	workspace().openTab(filePath)
	return getActiveTab(workspace())!
}

beforeEach(() => {
	workspace().reset()
	vi.spyOn(noteCache, "openTab").mockImplementation(() => {})
	vi.spyOn(noteCache, "closeTab").mockResolvedValue()
})

afterEach(() => {
	vi.restoreAllMocks()
})

describe("openTab()", () => {
	it("opens a note once and shows it", () => {
		workspace().openTab("/vault/first.md")
		workspace().openTab("/vault/second.md")
		workspace().openTab("/vault/first.md")

		expect(openPaths()).toEqual(["/vault/first.md", "/vault/second.md"])
		expect(activePath()).toBe("/vault/first.md")
		expect(workspace().tabs[0].title).toBe("first")
		expect(noteCache.openTab).toHaveBeenCalledTimes(2)
	})

	it("reuses the active tab when asked", () => {
		const firstTab = openAndGetTab("/vault/first.md")

		workspace().openTab("/vault/second.md", { reuseActive: true })

		expect(openPaths()).toEqual(["/vault/second.md"])
		expect(workspace().activeTabId).toBe(firstTab.id)
		expect(noteCache.closeTab).toHaveBeenCalledWith("/vault/first.md")
	})

	it("activates an open note before reusing the active tab", () => {
		workspace().openTab("/vault/first.md")
		workspace().openTab("/vault/second.md")

		workspace().openTab("/vault/first.md", { reuseActive: true })

		expect(openPaths()).toEqual(["/vault/first.md", "/vault/second.md"])
		expect(activePath()).toBe("/vault/first.md")
	})

	it("does not reuse a pinned tab", () => {
		workspace().pinTab(openAndGetTab("/vault/pinned.md").id)

		workspace().openTab("/vault/second.md", { reuseActive: true })

		expect(openPaths()).toEqual(["/vault/pinned.md", "/vault/second.md"])
	})

	it("keeps PDFs out of the note cache", () => {
		workspace().openTab("/vault/note.md")
		vi.mocked(noteCache.openTab).mockClear()

		const tab = openAndGetTab("/vault/source.pdf")
		expect(tab.title).toBe("source.pdf")
		workspace().closeTab(tab.id)
		expect(noteCache.openTab).not.toHaveBeenCalled()
		expect(noteCache.closeTab).not.toHaveBeenCalled()

		workspace().openTab("/vault/source.pdf", { reuseActive: true })
		expect(noteCache.openTab).not.toHaveBeenCalled()
		expect(noteCache.closeTab).toHaveBeenCalledWith("/vault/note.md")
	})
})

describe("closeTab()", () => {
	it("shows the tab used before, and can open the closed one again", () => {
		workspace().openTab("/vault/a.md")
		workspace().openTab("/vault/b.md")
		workspace().openTab("/vault/c.md")
		workspace().openTab("/vault/a.md")

		workspace().closeTab(workspace().activeTabId!)
		expect(openPaths()).toEqual(["/vault/b.md", "/vault/c.md"])
		expect(activePath()).toBe("/vault/c.md")

		workspace().reopenLastClosed()
		expect(activePath()).toBe("/vault/a.md")
		expect(workspace().recentlyClosed).toEqual([])
	})

	it("does not close pinned tabs", () => {
		const tab = openAndGetTab("/vault/pinned.md")
		workspace().pinTab(tab.id)
		workspace().closeTab(tab.id)
		expect(openPaths()).toEqual(["/vault/pinned.md"])
	})

	it("closes the notes of a folder", () => {
		workspace().openTab("/vault/folder/one.md")
		workspace().openTab("/vault/folder/two.md")
		workspace().openTab("/vault/other.md")

		workspace().closeTabsByPath("/vault/folder")

		expect(openPaths()).toEqual(["/vault/other.md"])
	})

	it("closes the other tabs, or only those to the right", () => {
		workspace().openTab("/vault/a.md")
		const middle = openAndGetTab("/vault/b.md")
		workspace().openTab("/vault/c.md")

		workspace().closeOtherTabs(middle.id, "right")
		expect(openPaths()).toEqual(["/vault/a.md", "/vault/b.md"])
		workspace().closeOtherTabs(middle.id)
		expect(openPaths()).toEqual(["/vault/b.md"])
	})
})

describe("navigateHistory()", () => {
	it("goes back and forward through the notes, also after a rename", () => {
		workspace().openTab("/vault/a.md")
		workspace().openTab("/vault/b.md", { reuseActive: true })
		workspace().updateTabPath("/vault/a.md", "/vault/renamed.md")

		workspace().navigateHistory(-1)
		expect(activePath()).toBe("/vault/renamed.md")
		workspace().navigateHistory(-1)
		expect(activePath()).toBe("/vault/renamed.md")
		workspace().navigateHistory(1)
		expect(activePath()).toBe("/vault/b.md")
	})
})

describe("updateTabPath()", () => {
	it("follows a renamed note and a moved folder", () => {
		workspace().openTab("/vault/folder/old.md")

		workspace().updateTabPath("/vault/folder/old.md", "/vault/folder/new.md")
		workspace().updateTabPath("/vault/folder", "/vault/archive")

		expect(workspace().tabs[0]).toMatchObject({ filePath: "/vault/archive/new.md", title: "new" })
	})
})

describe("getRecentFilePaths()", () => {
	it("orders open tabs by last access, then recently closed, without duplicates", () => {
		const tab = (filePath: string, lastAccessed: number): Tab => ({
			id: filePath,
			filePath,
			title: filePath,
			isPinned: false,
			isDirty: false,
			lastAccessed,
		})
		const tabs = [tab("/v/a.md", 10), tab("/v/b.md", 40), tab("/v/c.md", 30)]
		const recentlyClosed = [
			{ filePath: "/v/d.md", title: "d" },
			{ filePath: "/v/c.md", title: "c" },
		]

		expect(getRecentFilePaths(tabs, recentlyClosed)).toEqual([
			"/v/b.md",
			"/v/c.md",
			"/v/a.md",
			"/v/d.md",
		])
		expect(getRecentFilePaths(tabs, recentlyClosed, 2)).toEqual(["/v/b.md", "/v/c.md"])
	})
})
