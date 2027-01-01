import { executeCommand } from "@pitaya/commands"
import { type EditorMode, useSyncStore } from "@pitaya/core"
import { getPlatform } from "@pitaya/platform"
import { selectVisibleStatusBarItems, usePluginStore } from "@pitaya/plugin-host-core"

import type { MenuGroup } from "@/components/ui/menuTypes"
import { useIsBookmarked } from "@/features/bookmarks/bookmarksStore"
import { toggleNoteBookmark } from "@/features/bookmarks/toggleNoteBookmark"
import { toast } from "@/features/feedback/useToast"
import { openVersionHistory, presentSheet } from "@/features/navigation/routes"
import type { NoteDialog } from "@/features/note/NoteDialogs"
import { buildNoteMenuGroups } from "@/features/note/noteMenu"

export function useNoteMenu({
	filePath,
	mode,
	onAddProperty,
	onChangeMode,
	onDialog,
	onFind,
	onRename,
	relativePath,
	title,
}: {
	filePath: string | null
	mode: EditorMode
	onAddProperty?: () => void
	onChangeMode: (mode: EditorMode) => void
	onDialog: (dialog: NoteDialog) => void
	onFind: () => void
	onRename: () => void
	relativePath: string
	title: string
}): MenuGroup[] {
	const bookmarked = useIsBookmarked(filePath)
	const excluded = useSyncStore((state) =>
		state.syncPreferences.excludedPaths.includes(relativePath),
	)
	const toggleExcludedPath = useSyncStore((state) => state.toggleExcludedPath)
	const statusBarItems = usePluginStore((state) => state.statusBarItems)
	const settingsValues = usePluginStore((state) => state.settingsValues)
	const sheetParams = filePath ? { filePath } : undefined

	return buildNoteMenuGroups({
		bookmarked,
		excluded,
		mode,
		pluginItems: selectVisibleStatusBarItems({ settingsValues, statusBarItems }).map((item) => ({
			key: item.key,
			label: item.text ?? item.tooltip ?? item.id,
			onPress: item.onClick,
		})),
		onAddProperty,
		onChangeMode,
		onFind,
		onToggleBookmark: () => {
			if (filePath) void toggleNoteBookmark(filePath)
		},
		onShare: () => presentSheet("people", sheetParams),
		onComments: () => presentSheet("comments", sheetParams),
		onOutline: () => presentSheet("outline", sheetParams),
		onMakeCopy: () => {
			if (!filePath) return
			executeCommand("file.duplicate", { payload: { filePath }, source: "menu" })
			toast(`Made a copy of ${title}`)
		},
		onRename,
		onExport: () => presentSheet("export", sheetParams),
		onCopyPath: () => {
			void getPlatform()
				.clipboard.writeText(relativePath || filePath || "")
				.then(() => toast("Copied path"))
		},
		onVersionHistory: () => openVersionHistory(filePath ?? undefined),
		onSyncStatus: () => presentSheet("sync"),
		onToggleExcluded: () => {
			if (!relativePath) return
			void toggleExcludedPath(relativePath, !excluded).then(() =>
				toast(excluded ? "Included in sync" : "Excluded from sync"),
			)
		},
		onDelete: () => onDialog("delete"),
	})
}
