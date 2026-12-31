import type { EditorMode } from "@pitaya/core"
import { Platform } from "react-native"

import type { MenuGroup } from "@/components/ui/menuTypes"
import type { SymbolName } from "@/components/ui/Symbol"

export interface NoteMenuHandlers {
	bookmarked: boolean
	excluded: boolean
	mode: EditorMode
	pluginItems: { key: string; label: string; onPress?: () => void }[]
	onFind: () => void
	onAddProperty?: () => void
	onChangeMode: (mode: EditorMode) => void
	onToggleBookmark: () => void
	onShare: () => void
	onComments: () => void
	onOutline: () => void
	onMakeCopy: () => void
	onRename: () => void
	onExport: () => void
	onCopyPath: () => void
	onVersionHistory: () => void
	onSyncStatus: () => void
	onToggleExcluded: () => void
	onDelete: () => void
}

export function buildNoteMenuGroups(handlers: NoteMenuHandlers): MenuGroup[] {
	const toggleMode = (mode: EditorMode) =>
		handlers.onChangeMode(handlers.mode === mode ? "live-preview" : mode)
	const groups: MenuGroup[] = [
		[
			{
				key: "find",
				label: "Find in note",
				icon: { name: "search", sf: "magnifyingglass" },
				onPress: handlers.onFind,
			},
			{
				key: "bookmark",
				label: handlers.bookmarked ? "Remove bookmark" : "Add bookmark",
				icon: handlers.bookmarked
					? { name: "bookmark-fill", sf: "bookmark.slash" }
					: { name: "bookmark", sf: "bookmark" },
				onPress: handlers.onToggleBookmark,
			},
			{
				key: "outline",
				label: "Outline and backlinks",
				icon: { name: "list-tree", sf: "list.bullet.indent" },
				onPress: handlers.onOutline,
			},
			...(handlers.onAddProperty
				? [
						{
							key: "add-property",
							label: "Add property",
							icon: { name: "clipboard-list", sf: "list.bullet.rectangle" } satisfies SymbolName,
							onPress: handlers.onAddProperty,
						},
					]
				: []),
		],
		[
			{
				key: "reading",
				label: "Reading view",
				icon: { name: "book-open", sf: "book" },
				checked: handlers.mode === "reading",
				onPress: () => toggleMode("reading"),
			},
			{
				key: "source",
				label: "Markdown source",
				icon: { name: "code", sf: "chevron.left.forwardslash.chevron.right" },
				checked: handlers.mode === "source",
				onPress: () => toggleMode("source"),
			},
		],
		[
			{
				key: "version-history",
				label: "Version history",
				icon: { name: "history", sf: "clock.arrow.circlepath" },
				onPress: handlers.onVersionHistory,
			},
			{
				key: "sync-status",
				label: "Sync status and logs",
				icon: { name: "reload", sf: "arrow.triangle.2.circlepath.icloud" },
				onPress: handlers.onSyncStatus,
			},
			{
				key: "exclude",
				label: handlers.excluded ? "Include in sync" : "Exclude from sync",
				icon: handlers.excluded
					? { name: "cloud", sf: "icloud" }
					: { name: "cloud-off", sf: "icloud.slash" },
				onPress: handlers.onToggleExcluded,
			},
		],
		[
			{
				key: "share",
				label: "Share",
				icon: { name: "user-plus-corner", sf: "person.badge.plus" },
				onPress: handlers.onShare,
			},
			{
				key: "comments",
				label: "Comments",
				icon: { name: "chat", sf: "text.bubble" },
				onPress: handlers.onComments,
			},
			{
				key: "export",
				label: "Export",
				icon: { name: "external-link", sf: "square.and.arrow.up" },
				onPress: handlers.onExport,
			},
		],
		[
			{
				key: "rename",
				label: "Rename",
				icon: { name: "pencil", sf: "pencil" },
				onPress: handlers.onRename,
			},
			{
				key: "copy",
				label: "Make a copy",
				icon: { name: "copy", sf: "doc.on.doc" },
				onPress: handlers.onMakeCopy,
			},
			{
				key: "copy-path",
				label: "Copy path",
				icon: { name: "link", sf: "link" },
				onPress: handlers.onCopyPath,
			},
		],
	]
	if (handlers.pluginItems.length > 0) {
		groups.push(
			handlers.pluginItems.map((item) => ({
				key: `plugin-${item.key}`,
				label: item.label,
				disabled: !item.onPress,
				icon: { name: "puzzle", sf: "puzzlepiece.extension" },
				onPress: () => item.onPress?.(),
			})),
		)
	}
	groups.push([
		{
			key: "delete",
			label: "Delete",
			destructive: true,
			icon: { name: "trash", sf: "trash" },
			onPress: handlers.onDelete,
		},
	])
	return groups
}

export const NOTE_MENU_LABEL = Platform.OS === "ios" ? "Note actions" : "More options"

export const NOTE_MENU_ICON: SymbolName = { name: "more-horizontal", sf: "ellipsis" }

export const NOTE_BOTTOM_MENU_LABEL = "Notes"

export const NOTE_BOTTOM_MENU_ICON: SymbolName = { name: "pencil-line", sf: "square.and.pencil" }

export function buildNoteBottomMenuGroups({
	onFind,
	onNewNote,
	onTabs,
	tabCount,
}: {
	onFind: () => void
	onNewNote: () => void
	onTabs: () => void
	tabCount: number
}): MenuGroup[] {
	return [
		[
			{
				key: "find",
				label: "Find or create a note",
				icon: { name: "search", sf: "magnifyingglass" },
				onPress: onFind,
			},
			{
				key: "new",
				label: "New note",
				icon: { name: "pencil-line", sf: "square.and.pencil" },
				onPress: onNewNote,
			},
		],
		[
			{
				key: "tabs",
				label: `Open tabs (${tabCount})`,
				icon: { name: "layers", sf: "square.on.square" },
				onPress: onTabs,
			},
		],
	]
}
