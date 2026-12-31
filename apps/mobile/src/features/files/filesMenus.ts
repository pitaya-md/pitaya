import { Platform } from "react-native"

import type { MenuGroup, MenuItem } from "@/components/ui/menuTypes"
import { type FilesSortOrder, filesSortLabels, setFilesSortOrder } from "@/features/files/filesSort"
import { openBookmarks, openSettings, presentSheet } from "@/features/navigation/routes"

const IS_IOS = Platform.OS === "ios"

export interface CreateMenuHandlers {
	onNewFolder: () => void
	onNewNote: () => void
}

export function buildCreateMenuGroups({ onNewFolder, onNewNote }: CreateMenuHandlers): MenuGroup[] {
	return [
		[
			{
				key: "note",
				label: "Note",
				icon: { name: "pencil-line", sf: "square.and.pencil" },
				onPress: onNewNote,
			},
			{
				key: "note-from-template",
				label: IS_IOS ? "Note from Template…" : "Note from template",
				icon: { name: "file-plus", sf: "doc.badge.plus" },
				onPress: () => presentSheet("from-template"),
			},
			{
				key: "database",
				label: "Database",
				icon: { name: "table", sf: "tablecells" },
				onPress: () => presentSheet("db-new"),
			},
			{
				key: "folder",
				label: "Folder",
				icon: { name: "folder-plus", sf: "folder.badge.plus" },
				onPress: onNewFolder,
			},
		],
		[
			{
				key: "folder-to-database",
				label: IS_IOS ? "Turn a Folder into a Database" : "Folder to database",
				icon: { name: "download", sf: "arrow.down.doc" },
				onPress: () => presentSheet("db-new", { source: "folder" }),
			},
			{
				key: "import",
				label: IS_IOS ? "Import…" : "Import",
				icon: { name: "download", sf: "square.and.arrow.down" },
				onPress: () => presentSheet("import"),
			},
		],
	]
}

export function buildFilesMoreMenuGroups(sortOrder: FilesSortOrder, isRoot: boolean): MenuGroup[] {
	const sortItems: MenuItem[] = (["name", "edited"] as const).map((order) => ({
		key: `sort-${order}`,
		label: filesSortLabels[order],
		checked: sortOrder === order,
		icon:
			order === "name"
				? { name: "text", sf: "textformat.abc" }
				: { name: "clock", sf: "clock" },
		onPress: () => setFilesSortOrder(order),
	}))
	const groups: MenuGroup[] = [
		sortItems,
		[
			{
				key: "deleted-notes",
				label: IS_IOS ? "Deleted Notes" : "Deleted notes",
				icon: { name: "trash", sf: "trash" },
				onPress: () => openSettings("deleted-notes"),
			},
		],
	]
	if (!isRoot) return groups
	return [
		...groups,
		[
			{
				key: "bookmarks",
				label: "Bookmarks",
				icon: { name: "bookmark", sf: "bookmark" },
				onPress: openBookmarks,
			},
		],
	]
}
