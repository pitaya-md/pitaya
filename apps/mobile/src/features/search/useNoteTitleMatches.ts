import {
	getNoteTitle,
	getParentPath,
	getRecentFilePaths,
	joinPath,
	toVaultRelativePath,
	useTagsStore,
	useVaultModifiedTimes,
	useVaultStore,
	useWorkspaceStore,
} from "@pitaya/core"
import { type SearchResult, useSearchStore } from "@pitaya/search"
import { useEffect, useMemo, useState } from "react"

import { buildRawQuery, type SearchFilter } from "@/features/search/searchQuery"

export interface NoteMatch {
	filePath: string
	folder: string
	id: string
	modifiedAt: number | null
	title: string
}

interface TitleBatch {
	request: string
	results: SearchResult[]
}

const EMPTY_BATCH: TitleBatch = { request: "", results: [] }
const NO_FILTERS: readonly SearchFilter[] = []

function filterValues(filters: readonly SearchFilter[], key: SearchFilter["key"]): string[] {
	return filters.filter((filter) => filter.key === key).map(({ value }) => value)
}

function isInFolder(folder: string, scope: string): boolean {
	return folder === scope || folder.startsWith(`${scope}/`)
}

function hasTag(tagIndex: Record<string, readonly string[]>, tag: string, filePath: string) {
	return Object.entries(tagIndex).some(
		([candidate, paths]) =>
			(candidate === tag || candidate.startsWith(`${tag}/`)) && paths.includes(filePath),
	)
}

/** Notes whose title matches `query`, or the notes opened last when it is empty. */
export function useNoteTitleMatches(
	query: string,
	limit: number,
	filters: readonly SearchFilter[] = NO_FILTERS,
): { notes: NoteMatch[]; pending: boolean } {
	const vaultPath = useVaultStore((state) => state.vault?.path ?? "")
	const modifiedTimes = useVaultModifiedTimes()
	const panes = useWorkspaceStore((state) => state.panes)
	const recentlyClosed = useWorkspaceStore((state) => state.recentlyClosed)
	const tagIndex = useTagsStore((state) => state.tagIndex)
	const indexing = useSearchStore((state) => state.indexing)
	const [batch, setBatch] = useState(EMPTY_BATCH)
	const trimmed = query.trim()
	const request = buildRawQuery({ filters, text: trimmed })

	useEffect(() => {
		if (!trimmed || indexing) return
		let cancelled = false
		void useSearchStore
			.getState()
			.searchTitles(trimmed, {
				files: filterValues(filters, "file"),
				folders: filterValues(filters, "path"),
				tags: filterValues(filters, "tag"),
			})
			.then((results) => {
				if (!cancelled) setBatch({ request, results })
			})
		return () => {
			cancelled = true
		}
	}, [filters, indexing, request, trimmed])

	const notes = useMemo(() => {
		const candidates = trimmed
			? batch.request === request
				? batch.results.map(({ folder, id, title }) => ({
						filePath: joinPath(vaultPath, id),
						folder,
						id,
						title,
					}))
				: []
			: getRecentFilePaths(panes, recentlyClosed)
					.filter((filePath) => modifiedTimes.has(filePath))
					.map((filePath) => {
						const id = toVaultRelativePath(filePath, vaultPath) ?? filePath
						return { filePath, folder: getParentPath(id), id, title: getNoteTitle(filePath) }
					})
		return candidates
			.filter((note) =>
				filters.every(({ key, value }) => {
					if (key === "path") return isInFolder(note.folder, value)
					if (key === "tag") return hasTag(tagIndex, value, note.filePath)
					return note.title.toLowerCase().includes(value.toLowerCase())
				}),
			)
			.slice(0, limit)
			.map((note) => ({ ...note, modifiedAt: modifiedTimes.get(note.filePath) ?? null }))
	}, [batch, filters, limit, modifiedTimes, panes, recentlyClosed, request, tagIndex, trimmed, vaultPath])

	return { notes, pending: Boolean(trimmed) && batch.request !== request }
}
