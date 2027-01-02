import { noteCache } from "@/notes/noteCache"
import { type ConflictResolution, getPlatform } from "@/platform"
import { useSyncStore } from "@/stores/syncStore"
import { toVaultRelativePath } from "@/utils/paths"
import { getNotePathPresentation } from "@/vault/fileName"

export interface NoteConflict {
	filePath: string
	title: string
	crumb: string[]
	relativePath: string
	localContent: string
	remoteContent: string | null
}

async function readLocalContent(filePath: string): Promise<string> {
	const entry = noteCache.getEntry(filePath) ?? (await noteCache.readEntry(filePath))
	return entry.content
}

export async function loadConflict(
	filePath: string,
	vaultPath: string | undefined,
): Promise<NoteConflict> {
	const relativePath = (vaultPath ? toVaultRelativePath(filePath, vaultPath) : null) ?? filePath
	const texts = await getPlatform()
		.sync.getConflict(relativePath)
		.catch(() => null)
	const presentation = getNotePathPresentation(filePath, vaultPath)
	return {
		crumb: presentation.segments.slice(0, -1).map((segment) => segment.label),
		filePath,
		localContent: texts?.local ?? (await readLocalContent(filePath)),
		relativePath,
		remoteContent: texts?.remote ?? null,
		title: presentation.title,
	}
}

function resolve(relativePath: string, resolution: ConflictResolution): Promise<void> {
	return useSyncStore.getState().resolveConflict(relativePath, resolution)
}

export async function keepLocalVersion(conflict: NoteConflict): Promise<void> {
	await noteCache.flush(conflict.filePath)
	await resolve(conflict.relativePath, { type: "keep_local" })
}

export async function keepRemoteVersion(conflict: NoteConflict): Promise<void> {
	await resolve(conflict.relativePath, { type: "keep_remote" })
}

export async function keepBothVersions(conflict: NoteConflict): Promise<void> {
	const content = [
		"<<<<<<< This device",
		conflict.localContent,
		"=======",
		conflict.remoteContent ?? "",
		">>>>>>> Other device",
		"",
	].join("\n")
	await resolve(conflict.relativePath, { content, type: "merged" })
}

export async function resolveConflictByPath(
	filePath: string,
	vaultPath: string | undefined,
	choice: "local" | "remote",
): Promise<void> {
	const conflict = await loadConflict(filePath, vaultPath)
	if (choice === "local") await keepLocalVersion(conflict)
	else await keepRemoteVersion(conflict)
}
