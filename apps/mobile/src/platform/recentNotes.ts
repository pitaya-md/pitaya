import { joinPath } from "@pitaya/platform/utils"

import { type NoteSummary, PitayaCore } from "../../modules/pitaya-core"
import { findMobileVaultRootByPath } from "./vaultRoots"

const fileScheme = "file://"

/**
 * The notes of a vault that changed last, the newest first, with paths that the app opens. `null`
 * where the core cannot read the vault: in Expo Go, and in folders of Android that only a provider
 * reaches.
 */
export async function readRecentNotes(
	vaultPath: string,
	limit: number,
): Promise<NoteSummary[] | null> {
	const { directoryUri, logicalPath } = await findMobileVaultRootByPath(vaultPath)
	if (!PitayaCore || !directoryUri.startsWith(fileScheme)) return null
	const location = decodeURIComponent(directoryUri.slice(fileScheme.length))
	const notes = await PitayaCore.recentNotes(location, limit)
	return notes.map((note) => ({ ...note, path: joinPath(logicalPath, note.path) }))
}
