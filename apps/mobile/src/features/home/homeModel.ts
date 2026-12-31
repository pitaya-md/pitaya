import type { BookmarkEntry } from "@pitaya/core"
import { getParentPath, joinPath } from "@pitaya/core"
import type { FileEntry } from "@pitaya/platform"
import { isMarkdownPath, toVaultRelativePath } from "@pitaya/platform/utils"

export const RECENT_NOTES = 4
/** More than are shown, because the pages of databases are left out. */
export const RECENT_NOTES_READ = 8
export const HOME_BOOKMARKS = 4

function isVisibleNote(entry: FileEntry, vaultPath: string): boolean {
	if (entry.isDir || !entry.mtime || !isMarkdownPath(entry.path)) return false
	const relativePath = toVaultRelativePath(entry.path, vaultPath)
	return Boolean(relativePath) && !relativePath?.split("/").some((part) => part.startsWith("."))
}

export function selectRecentNotes(
	files: readonly FileEntry[],
	vaultPath: string,
	limit = RECENT_NOTES_READ,
): FileEntry[] {
	const recent: FileEntry[] = []
	for (const entry of files) {
		const oldest = recent.at(-1)
		if (recent.length === limit && (entry.mtime ?? 0) <= (oldest?.mtime ?? 0)) continue
		if (!isVisibleNote(entry, vaultPath)) continue
		const index = recent.findIndex((other) => (other.mtime ?? 0) < (entry.mtime ?? 0))
		recent.splice(index === -1 ? recent.length : index, 0, entry)
		if (recent.length > limit) recent.pop()
	}
	return recent
}

export function selectBookmarkedNotes(
	bookmarks: readonly BookmarkEntry[],
	files: readonly FileEntry[],
	vaultPath: string,
	limit = HOME_BOOKMARKS,
): FileEntry[] {
	if (bookmarks.length === 0) return []
	const wanted = new Set(bookmarks.map((bookmark) => joinPath(vaultPath, bookmark.path)))
	const found = new Map<string, FileEntry>()
	for (const entry of files) if (wanted.has(entry.path)) found.set(entry.path, entry)
	return [...wanted].flatMap((path) => found.get(path) ?? []).slice(0, limit)
}

export function noteFolderName(filePath: string, vaultPath: string): string | null {
	const folder = getParentPath(toVaultRelativePath(filePath, vaultPath) ?? "")
	return folder ? folder.slice(folder.lastIndexOf("/") + 1) : null
}
