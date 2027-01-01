import {
	getBaseName,
	getParentPath,
	getVaultIndex,
	isMarkdownPath,
	joinPath,
	subscribeRenames,
	useNoteIndexStore,
	useVaultStore,
} from "@pitaya/core"

import { changeDatabaseSettings } from "@/features/database/databaseActions"
import { forgetDatabases, getDatabases, refreshDatabases } from "@/features/database/databasesStore"

/** The note with the views has the name of its folder, and the views name the rows that a person ordered. */
async function followRename(oldPath: string, newPath: string): Promise<void> {
	const databases = getDatabases()
	if (databases[oldPath]) {
		const notePath = joinPath(newPath, `${getBaseName(oldPath)}.md`)
		const name = `${getBaseName(newPath)}.md`
		if (getVaultIndex().has(joinPath(newPath, name))) return
		await useVaultStore.getState().renameFile(notePath, name)
		return
	}
	const folderPath = getParentPath(oldPath)
	const database = databases[folderPath]
	if (!database || database.notePath === oldPath || !isMarkdownPath(oldPath)) return
	await changeDatabaseSettings(folderPath, { renameRow: { from: oldPath, to: newPath } })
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
