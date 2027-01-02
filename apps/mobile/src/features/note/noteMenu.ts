import { Platform } from "react-native"

import type { MenuGroup } from "@/components/ui/menuTypes"
import type { SymbolName } from "@/components/ui/Symbol"
import type { EditorMode } from "@/stores/editorStore"

export interface NoteMenuHandlers {
	bookmarked: boolean
	excluded: boolean
	mode: EditorMode
	pluginItems: { key: string; label: string; onPress?: () => void }[]
	onFind: () => void
	hasProperties: boolean
	tabCount: number
	onProperties: () => void
	hasIcon: boolean
	onIcon: () => void
	onNewNote: () => void
	onFindNote: () => void
	onTabs: () => void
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
			{
				key: "properties",
				label: handlers.hasProperties ? "Properties" : "Add property",
				icon: { name: "clipboard-list", sf: "list.bullet.rectangle" },
				onPress: handlers.onProperties,
			},
			{
				key: "icon",
				label: handlers.hasIcon ? "Change icon" : "Add icon",
				icon: { name: "face-smile", sf: "face.smiling" },
				onPress: handlers.onIcon,
			},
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
	groups.push([
		{
			key: "new",
			label: "New note",
			icon: { name: "pencil-line", sf: "square.and.pencil" },
			onPress: handlers.onNewNote,
		},
		{
			key: "find-note",
			label: "Find or create a note",
			icon: { name: "file-text", sf: "doc.text.magnifyingglass" },
			onPress: handlers.onFindNote,
		},
		{
			key: "tabs",
			label: `Open tabs (${handlers.tabCount})`,
			icon: { name: "layers", sf: "square.on.square" },
			onPress: handlers.onTabs,
		},
	])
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
