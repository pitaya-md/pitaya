import { changeDatabaseSettings } from "@/features/database/databaseActions"
import { forgetDatabases, getDatabases, refreshDatabases } from "@/features/database/databasesStore"
import { showToast } from "@/features/feedback/toastStore"
import { useNoteIndexStore } from "@/notes/noteIndex"
import { getPlatform } from "@/platform"
import { isDatabaseText } from "@/platform/databases"
import { getVaultIndex, subscribeRenames, useVaultStore } from "@/stores/vaultStore"
import { getBaseName, getParentPath, isMarkdownPath, joinPath } from "@/utils/paths"

/**
 * The note with the views has the name of its folder. The databases of the store may already be those
 * after the rename, so the note itself tells whether the folder was one.
 */
async function followFolder(oldPath: string, newPath: string): Promise<void> {
	const notePath = joinPath(newPath, `${getBaseName(oldPath)}.md`)
	const name = `${getBaseName(newPath)}.md`
	const index = getVaultIndex()
	if (!index.has(notePath)) return
	if (!isDatabaseText(await getPlatform().fs.readFile(notePath))) return
	if (index.has(joinPath(newPath, name))) {
		showToast(`The views stay in ${getBaseName(oldPath)}, because ${name} exists already`)
		return
	}
	await useVaultStore.getState().renameFile(notePath, name)
}

/** The views name the rows that a person ordered. */
async function followRow(oldPath: string, newPath: string): Promise<void> {
	const folderPath = getParentPath(oldPath)
	const notePath = getDatabases()[folderPath]?.notePath
	if (!notePath || notePath === oldPath || notePath === newPath) return
	await changeDatabaseSettings(folderPath, { renameRow: { from: oldPath, to: newPath } })
}

async function followRename(oldPath: string, newPath: string): Promise<void> {
	if (getVaultIndex().isFolder(newPath)) await followFolder(oldPath, newPath)
	else if (isMarkdownPath(oldPath)) await followRow(oldPath, newPath)
}

export function startDatabases(): () => void {
	const unsubscribes = [
		useVaultStore.subscribe((state, previous) => {
			if (state.vault?.path !== previous.vault?.path) forgetDatabases()
		}),
		useNoteIndexStore.subscribe((state, previous) => {
			if (state.version !== previous.version) void refreshDatabases()
		}),
		subscribeRenames((oldPath, newPath) =>
			followRename(oldPath, newPath).catch((error) =>
				console.error("[databases] a rename was not followed:", error),
			),
		),
	]
	return () => {
		for (const unsubscribe of unsubscribes) unsubscribe()
	}
}
