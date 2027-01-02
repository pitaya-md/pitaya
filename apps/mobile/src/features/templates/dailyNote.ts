import { getSettings } from "@/platform/settingsState"
import { findDailyNote, makeDailyNote } from "@/platform/templates"
import { assertVaultPathWritable } from "@/stores/accessStore"
import { getVaultIndex, trackCreatedFiles, useVaultStore } from "@/stores/vaultStore"
import { getParentPath } from "@/utils/paths"

/** The index adds a note without the folders that came with it, so a new folder asks for a scan. */
export async function trackNewNote(filePath: string): Promise<void> {
	trackCreatedFiles([filePath])
	const folder = getParentPath(filePath)
	const { refreshFiles, vault } = useVaultStore.getState()
	if (folder !== vault?.path && !getVaultIndex().isFolder(folder)) await refreshFiles()
}

/** The note of today, which it makes when there is none. `null` without a vault. */
export async function getDailyNote(): Promise<string | null> {
	const vaultPath = useVaultStore.getState().vault?.path
	if (!vaultPath) return null
	const settings = getSettings().dailyNotes
	const expected = await findDailyNote(vaultPath, settings)
	if (getVaultIndex().has(expected)) return expected
	const folder = getParentPath(expected)
	assertVaultPathWritable(getVaultIndex().isFolder(folder) ? folder : vaultPath, true)
	const { isNew, path } = await makeDailyNote(vaultPath, settings)
	if (isNew) await trackNewNote(path)
	return path
}
