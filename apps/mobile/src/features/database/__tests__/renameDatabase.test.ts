import { expect, it, vi } from "vitest"

import { getDatabases, refreshDatabases } from "@/features/database/databasesStore"
import { startDatabases } from "@/features/database/startDatabases"
import { useNoteIndexStore } from "@/notes/noteIndex"
import { type FileEntry, initPlatform, type Platform } from "@/platform"
import { useVaultStore } from "@/stores/vaultStore"

const vault = "/mobile-vaults/v1"
const files = new Map([
	[`${vault}/Projects/Projects.md`, "database"],
	[`${vault}/Projects/Launch.md`, "row"],
])

vi.mock("@/features/feedback/toastStore", () => ({ showToast: vi.fn() }))
vi.mock("@/features/database/databaseActions", () => ({ changeDatabaseSettings: vi.fn() }))
vi.mock("@/platform/databases", () => ({
	isDatabaseText: (text: string) => text === "database",
	readDatabases: async () =>
		[...files].flatMap(([notePath, text]) => {
			const folderPath = notePath.slice(0, notePath.lastIndexOf("/"))
			const isFolderNote = notePath.endsWith(`/${folderPath.split("/").pop()}.md`)
			return isFolderNote && text === "database" ? [{ folderPath, notePath, name: "" }] : []
		}),
}))

function entry(path: string, isDir = false): FileEntry {
	return { path, name: path.split("/").pop() ?? "", isDir }
}

it("a renamed folder stays a database when the list was read again before", async () => {
	const fs = {
		readFile: async (path: string) => files.get(path) ?? "",
		async renameFile(from: string, to: string) {
			for (const [path, text] of [...files]) {
				if (path !== from && !path.startsWith(`${from}/`)) continue
				files.delete(path)
				files.set(to + path.slice(from.length), text)
			}
			await refreshDatabases()
		},
	}
	initPlatform({ fs } as unknown as Platform)
	useVaultStore.setState({
		vault: { uuid: "v1", name: "Vault", path: vault } as never,
		files: [entry(`${vault}/Projects`, true), ...[...files.keys()].map((path) => entry(path))],
	})
	const stop = startDatabases()
	await refreshDatabases()
	expect(Object.keys(getDatabases())).toEqual([`${vault}/Projects`])

	await useVaultStore.getState().renameFile(`${vault}/Projects`, "Plans")
	useNoteIndexStore.setState({ version: useNoteIndexStore.getState().version + 1 } as never)
	await refreshDatabases()
	stop()

	expect([...files.keys()].sort()).toEqual([`${vault}/Plans/Launch.md`, `${vault}/Plans/Plans.md`])
	expect(Object.keys(getDatabases())).toEqual([`${vault}/Plans`])
})
