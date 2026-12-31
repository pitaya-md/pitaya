import { joinPath } from "@pitaya/platform/utils"

import type { NoteSummary } from "../../modules/pitaya-core"
import { askVault, findCorePath } from "./coreVaults"

/**
 * The notes of a vault that changed last, the newest first, with paths that the app opens. `null`
 * where the core cannot read the vault: in Expo Go, and in folders of Android that only a provider
 * reaches.
 */
export async function readRecentNotes(
	vaultPath: string,
	limit: number,
): Promise<NoteSummary[] | null> {
	const vault = await findCorePath(vaultPath)
	if (!vault) return null
	const notes = await askVault(vault, (core, location) => core.recentNotes(location, limit))
	return notes.map((note) => ({ ...note, path: joinPath(vault.root.logicalPath, note.path) }))
}
