import { useMemo } from "react"

import { getNoteDetail } from "@/features/collab/collabAdapter"
import { useDatabases } from "@/features/database/databasesStore"
import { type FilesSortOrder, useFilesSortOrder } from "@/features/files/filesSort"
import type { FileEntry } from "@/platform"
import { useVaultStore } from "@/stores/vaultStore"
import { formatLastSyncedAt } from "@/sync/presentation"
import { isMarkdownPath, normalizePath, toVaultRelativePath } from "@/utils/paths"
import { getFileTreeNodeTitle } from "@/vault/fileTree"
import { getFolderNoteCounts } from "@/vault/folders"
import { useFolderEntries } from "@/vault/vaultIndexHooks"

export interface FilesFolderItem {
	kind: "folder"
	entry: FileEntry
	title: string
	noteCount: number
	database?: boolean
}

export interface FilesNoteItem {
	kind: "note"
	entry: FileEntry
	title: string
	detail: string
	/** When it is known without reading the note. */
	excerpt?: string
	pdf: boolean
}

export type FilesItem = FilesFolderItem | FilesNoteItem

export interface FilesSection {
	key: "databases" | "folders" | "notes"
	title: string
	data: FilesItem[]
}

function isHidden(entry: FileEntry): boolean {
	return entry.name.startsWith(".")
}

function compareEntries(order: FilesSortOrder) {
	return (left: FileEntry, right: FileEntry): number => {
		if (order === "edited") {
			const delta = (right.mtime ?? 0) - (left.mtime ?? 0)
			if (delta !== 0) return delta
		}
		return left.name.localeCompare(right.name, undefined, { sensitivity: "base" })
	}
}

/** The page that holds the views of a database is not one of its notes. */
export function databaseNoteCount(notesInFolder: number): number {
	return Math.max(0, notesInFolder - 1)
}

function isPdfPath(path: string): boolean {
	return path.toLowerCase().endsWith(".pdf")
}

export function describeNote(entry: FileEntry, now: number): string {
	const live = getNoteDetail(entry.path)
	if (live) return live
	return entry.mtime ? formatLastSyncedAt(entry.mtime * 1000, () => now) : ""
}

export function useFolderNoteCounts(): (folderPath: string) => number {
	const files = useVaultStore((state) => state.files)
	const vaultPath = useVaultStore((state) => state.vault?.path ?? "")
	return useMemo(() => {
		const counts = new Map(
			getFolderNoteCounts(files, vaultPath).map((folder) => [folder.path, folder.noteCount]),
		)
		return (folderPath) => counts.get(toVaultRelativePath(folderPath, vaultPath) ?? "") ?? 0
	}, [files, vaultPath])
}

export function useFilesScreenModel(folderPath: string | null, now: number) {
	const vault = useVaultStore((state) => state.vault)
	const databases = useDatabases()
	const sortOrder = useFilesSortOrder()
	const noteCounts = useFolderNoteCounts()
	const currentPath = normalizePath(folderPath ?? vault?.path ?? "")
	const isRoot = !folderPath || normalizePath(folderPath) === normalizePath(vault?.path ?? "")
	const folderEntries = useFolderEntries(currentPath)
	const title = isRoot
		? "All files"
		: getFileTreeNodeTitle({ name: currentPath.split("/").at(-1) ?? "", isDir: true })

	const sections = useMemo<FilesSection[]>(() => {
		const compare = compareEntries(sortOrder)
		const children = folderEntries.filter((entry) => !isHidden(entry))
		const databaseItems: FilesFolderItem[] = []
		const folderItems: FilesFolderItem[] = []
		const noteItems: FilesNoteItem[] = []
		for (const entry of [...children].sort(compare)) {
			if (entry.isDir) {
				const database = Boolean(databases[entry.path])
				const target = database ? databaseItems : folderItems
				target.push({
					database,
					entry,
					kind: "folder",
					noteCount: database
						? databaseNoteCount(noteCounts(entry.path))
						: noteCounts(entry.path),
					title: getFileTreeNodeTitle(entry),
				})
				continue
			}
			const pdf = isPdfPath(entry.path)
			if (!pdf && !isMarkdownPath(entry.path)) continue
			noteItems.push({
				kind: "note",
				entry,
				title: getFileTreeNodeTitle(entry),
				detail: describeNote(entry, now),
				pdf,
			})
		}
		const result: FilesSection[] = []
		if (databaseItems.length > 0) {
			result.push({ key: "databases", title: "Databases", data: databaseItems })
		}
		if (folderItems.length > 0) result.push({ key: "folders", title: "Folders", data: folderItems })
		if (noteItems.length > 0) result.push({ key: "notes", title: "Notes", data: noteItems })
		return result
	}, [databases, folderEntries, noteCounts, now, sortOrder])

	return { currentPath, isRoot, sections, sortOrder, title, vault }
}
