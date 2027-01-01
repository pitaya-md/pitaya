import {
	getBaseName,
	getFileTreeNodeTitle,
	useFolderEntries,
	useVaultStore,
} from "@pitaya/core"
import { usePluginStore } from "@pitaya/plugin-host-core"
import { useMemo } from "react"

import { useDatabases } from "@/features/database/databasesStore"
import {
	databaseNoteCount,
	describeNote,
	type FilesFolderItem,
	type FilesNoteItem,
	useFolderNoteCounts,
} from "@/features/files/useFilesScreenModel"
import { useBookmarks } from "@/features/bookmarks/bookmarksStore"
import { noteFolderName, RECENT_NOTES, selectBookmarkedNotes } from "@/features/home/homeModel"
import { type RecentNote, useRecentNotes } from "@/features/home/useRecentNotes"

type PluginSidebarItem = ReturnType<typeof usePluginStore.getState>["sidebarItems"][number]

export interface HomePluginItem {
	kind: "plugin"
	view: PluginSidebarItem
}

export interface HomeAllFilesItem {
	kind: "all-files"
}

export type HomeItem = FilesFolderItem | FilesNoteItem | HomeAllFilesItem | HomePluginItem

export interface HomeSection {
	key: "recent" | "bookmarks" | "databases" | "folders" | "plugins"
	title: string
	data: HomeItem[]
}

const ALL_FILES: HomeAllFilesItem = { kind: "all-files" }

function byTitle(left: FilesFolderItem, right: FilesFolderItem): number {
	return left.title.localeCompare(right.title, undefined, { sensitivity: "base" })
}

function toNoteItem(
	{ entry, firstLine }: RecentNote,
	vaultPath: string,
	now: number,
): FilesNoteItem {
	const folder = noteFolderName(entry.path, vaultPath)
	const edited = describeNote(entry, now)
	const title = getFileTreeNodeTitle(entry)
	return {
		detail: folder && edited ? `${folder} · ${edited}` : (folder ?? edited),
		entry,
		excerpt: firstLine === title ? undefined : firstLine,
		kind: "note",
		pdf: false,
		title,
	}
}

function usePluginItems(): HomePluginItem[] {
	const sidebarItems = usePluginStore((state) => state.sidebarItems)
	const views = usePluginStore((state) => state.views)
	return useMemo(() => {
		const sidebarViewKeys = new Set(
			views.flatMap((view) => (view.location === "sidebar-left" ? [view.key] : [])),
		)
		return sidebarItems
			.filter((item) => sidebarViewKeys.has(item.viewKey))
			.map((view) => ({ kind: "plugin", view }))
	}, [sidebarItems, views])
}

export function useHomeSections(now: number): HomeSection[] {
	const vaultPath = useVaultStore((state) => state.vault?.path ?? "")
	const files = useVaultStore((state) => state.files)
	const bookmarks = useBookmarks()
	const databases = useDatabases()
	const rootEntries = useFolderEntries(vaultPath)
	const noteCounts = useFolderNoteCounts()
	const plugins = usePluginItems()
	const recentNotes = useRecentNotes(vaultPath, files)
	const recent = useMemo(() => {
		const databasePages = new Set(Object.values(databases).map(({ notePath }) => notePath))
		return recentNotes
			.filter(({ entry }) => !databasePages.has(entry.path))
			.slice(0, RECENT_NOTES)
	}, [databases, recentNotes])
	const bookmarked = useMemo(
		() => selectBookmarkedNotes(bookmarks, files, vaultPath),
		[bookmarks, files, vaultPath],
	)
	const databaseItems = useMemo<FilesFolderItem[]>(
		() =>
			Object.values(databases)
				.map<FilesFolderItem>(({ folderPath }) => ({
					database: true,
					entry: { isDir: true, name: getBaseName(folderPath), path: folderPath },
					kind: "folder",
					noteCount: databaseNoteCount(noteCounts(folderPath)),
					title: getBaseName(folderPath),
				}))
				.sort(byTitle),
		[databases, noteCounts],
	)
	const folders = useMemo<FilesFolderItem[]>(
		() =>
			rootEntries
				.filter((entry) => entry.isDir && !entry.name.startsWith(".") && !databases[entry.path])
				.map<FilesFolderItem>((entry) => ({
					entry,
					kind: "folder",
					noteCount: noteCounts(entry.path),
					title: getFileTreeNodeTitle(entry),
				}))
				.sort(byTitle),
		[databases, noteCounts, rootEntries],
	)

	return useMemo(() => {
		const sections: HomeSection[] = [
			{
				data: recent.map((note) => toNoteItem(note, vaultPath, now)),
				key: "recent",
				title: "Recent",
			},
			{
				data: bookmarked.map((entry) => toNoteItem({ entry }, vaultPath, now)),
				key: "bookmarks",
				title: "Bookmarks",
			},
			{ data: databaseItems, key: "databases", title: "Databases" },
			{
				data: rootEntries.length > 0 ? [...folders, ALL_FILES] : [],
				key: "folders",
				title: "Folders",
			},
			{ data: plugins, key: "plugins", title: "Plugins" },
		]
		return sections.filter((section) => section.data.length > 0)
	}, [bookmarked, databaseItems, folders, now, plugins, recent, rootEntries.length, vaultPath])
}
