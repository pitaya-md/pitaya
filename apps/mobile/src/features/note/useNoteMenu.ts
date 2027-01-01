import { executeCommand } from "@pitaya/commands"
import { type EditorMode, useSyncStore, useVaultStore, useWorkspaceStore } from "@pitaya/core"
import { getPlatform } from "@pitaya/platform"
import { selectVisibleStatusBarItems, usePluginStore } from "@pitaya/plugin-host-core"

import type { MenuGroup } from "@/components/ui/menuTypes"
import { useIsBookmarked } from "@/features/bookmarks/bookmarksStore"
import { toggleNoteBookmark } from "@/features/bookmarks/toggleNoteBookmark"
import { toast } from "@/features/feedback/useToast"
import { openSearch, openVersionHistory, presentSheet } from "@/features/navigation/routes"
import { captureNote } from "@/features/note/noteCapture"
import type { NoteDialog } from "@/features/note/NoteDialogs"
import { buildNoteMenuGroups } from "@/features/note/noteMenu"

export function useNoteMenu({
	filePath,
	mode,
	hasIcon,
	hasProperties,
	onChangeMode,
	onDialog,
	onFind,
	onProperties,
	onRename,
	relativePath,
	title,
}: {
	filePath: string | null
	mode: EditorMode
	hasIcon: boolean
	hasProperties: boolean
	onChangeMode: (mode: EditorMode) => void
	onDialog: (dialog: NoteDialog) => void
	onFind: () => void
	onProperties: () => void
	onRename: () => void
	relativePath: string
	title: string
}): MenuGroup[] {
	const bookmarked = useIsBookmarked(filePath)
	const excluded = useSyncStore((state) =>
		state.syncPreferences.excludedPaths.includes(relativePath),
	)
	const toggleExcludedPath = useSyncStore((state) => state.toggleExcludedPath)
	const tabCount = useWorkspaceStore((state) => state.panes[state.activePaneId]?.tabs.length ?? 0)
	const vaultPath = useVaultStore((state) => state.vault?.path)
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
		hasIcon,
		hasProperties,
		tabCount,
		onProperties,
		onIcon: () => presentSheet("note-icon", sheetParams),
		onChangeMode,
		onFind,
		onNewNote: () => {
			if (vaultPath) void captureNote(vaultPath)
		},
		onFindNote: () => openSearch(),
		onTabs: () => presentSheet("tabs"),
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
