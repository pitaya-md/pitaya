import { joinPath } from "@pitaya/platform/utils"

import type { NoteSummary } from "../../modules/pitaya-core"
import { askVault, toCorePath } from "./coreVaults"

/** The notes of a vault that changed last, the newest first, with paths that the app opens. */
export async function readRecentNotes(
	vaultPath: string,
	limit: number,
): Promise<NoteSummary[]> {
	const vault = await toCorePath(vaultPath)
	const notes = await askVault(vault, (core, location) => core.recentNotes(location, limit))
	return notes.map((note) => ({ ...note, path: joinPath(vault.root.logicalPath, note.path) }))
}
