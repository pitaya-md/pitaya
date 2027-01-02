import { useMemo } from "react"

import { type SearchFilter, toCoreQuery } from "@/features/search/searchQuery"
import { useFoundNotes } from "@/features/search/useFoundNotes"
import { searchNoteNames } from "@/platform/search"
import { useVaultStore } from "@/stores/vaultStore"
import { getRecentFilePaths, useWorkspaceStore } from "@/stores/workspaceStore"
import { getNoteTitle, getParentPath, joinPath, toVaultRelativePath } from "@/utils/paths"
import { useVaultModifiedTimes } from "@/vault/vaultIndexHooks"

export interface NoteMatch {
	filePath: string
	folder: string
	id: string
	modifiedAt: number | null
	title: string
}

const NO_FILTERS: readonly SearchFilter[] = []

/** Notes whose name matches `query`, or the notes opened last when it is empty. */
export function useNoteTitleMatches(
	query: string,
	limit: number,
	filters: readonly SearchFilter[] = NO_FILTERS,
): { error: string | null; notes: NoteMatch[]; pending: boolean } {
	const vaultPath = useVaultStore((state) => state.vault?.path ?? "")
	const modifiedTimes = useVaultModifiedTimes()
	const panes = useWorkspaceStore((state) => state.panes)
	const recentlyClosed = useWorkspaceStore((state) => state.recentlyClosed)
	const text = query.trim()
	const named = useFoundNotes(searchNoteNames, text && toCoreQuery({ filters, text }), limit)

	const notes = useMemo(() => {
		const matches = text
			? named.notes.map(({ folder, path, title }) => ({
					filePath: joinPath(vaultPath, path),
					folder,
					id: path,
					title,
				}))
			: getRecentFilePaths(panes, recentlyClosed)
					.filter((filePath) => modifiedTimes.has(filePath))
					.slice(0, limit)
					.map((filePath) => {
						const id = toVaultRelativePath(filePath, vaultPath) ?? filePath
						return { filePath, folder: getParentPath(id), id, title: getNoteTitle(filePath) }
					})
		return matches.map((note) => ({
			...note,
			modifiedAt: modifiedTimes.get(note.filePath) ?? null,
		}))
	}, [limit, modifiedTimes, named.notes, panes, recentlyClosed, text, vaultPath])

	return { error: named.error, notes, pending: named.pending }
}
