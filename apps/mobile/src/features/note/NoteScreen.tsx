import {
	type EditorMode,
	getNotePathPresentation,
	useEditorStore,
	useVaultStore,
	useWorkspaceStore,
} from "@pitaya/core"
import { toVaultRelativePath } from "@pitaya/platform/utils"
import { selectContextMenuItems, usePluginStore } from "@pitaya/plugin-host-core"
import { Stack, useLocalSearchParams } from "expo-router"
import { useEffect, useState, useSyncExternalStore } from "react"
import { Keyboard, Platform, View } from "react-native"
import { useSafeAreaInsets } from "react-native-safe-area-context"

import { useCollabNoteSession } from "@/features/collab/collabAdapter"
import { PresenceRow } from "@/features/collab/PresenceRow"
import { NoteConflictBanner } from "@/features/conflict/NoteConflictBanner"
import { NoteEditorScreen } from "@/features/editor/NoteEditorScreen"
import { openSearch, presentSheet, useActiveNoteTab } from "@/features/navigation/routes"
import { useHideTabBar } from "@/features/navigation/tabBarVisibility"
import { FindBar } from "@/features/note/FindBar"
import { KeyboardToolbar } from "@/features/note/KeyboardToolbar"
import { buildKeyboardToolbar } from "@/features/note/keyboardToolbarItems"
import { NoteBottomMenu } from "@/features/note/NoteBottomMenu"
import { type NoteDialog, NoteDialogs } from "@/features/note/NoteDialogs"
import {
	buildNoteScreenOptions,
	type NoteHeaderState,
	NoteToolbarIos,
} from "@/features/note/NoteHeader"
import { NotePropertiesBlock } from "@/features/note/NotePropertiesBlock"
import { NoteTitle } from "@/features/note/NoteTitle"
import { useCanEditNote } from "@/features/note/noteAccess"
import { insertImageFromLibrary } from "@/features/note/noteImages"
import { captureNote } from "@/features/note/noteCapture"
import { buildNoteBottomMenuGroups } from "@/features/note/noteMenu"
import { SuggestionList } from "@/features/note/SuggestionList"
import { type FindInNote, useFindInNote } from "@/features/note/useFindInNote"
import { useNoteMenu } from "@/features/note/useNoteMenu"
import { ViewOnlySign } from "@/features/note/ViewOnlySign"
import { presentPropertyRoute } from "@/features/properties/propertyRoutes"
import { useNoteProperties } from "@/features/properties/useNoteProperties"
import { presentInsertTemplate } from "@/features/templates/insertTemplate"
import { useNoteCollabBridge } from "@/features/workspace/collabBridge"
import { usesNoteField } from "@/features/workspace/NoteEditor"
import { workspaceChannel } from "@/features/workspace/workspaceChannel"
import { useKeyboardVisible } from "@/hooks/useKeyboardVisible"
import { useMobileColors } from "@/hooks/useMobileColors"
import { triggerSelectionHaptic } from "@/utils/haptics"

const IS_IOS = Platform.OS === "ios"

function getParam(value: string | string[] | undefined): string | null {
	if (Array.isArray(value)) return value[0] ?? null
	return value ?? null
}

function captureInVault(): void {
	const { vault } = useVaultStore.getState()
	if (vault) void captureNote(vault.path)
}

function runEditorCommand(commandId: string): void {
	triggerSelectionHaptic()
	workspaceChannel.sendCommand(commandId)
}

function hideKeyboard(): void {
	workspaceChannel.sendCommand("mobile.blur")
	Keyboard.dismiss()
}

function NoteBottomBar({
	editing,
	filePath,
	find,
	keyboardVisible,
}: {
	editing: boolean
	filePath: string | null
	find: FindInNote
	keyboardVisible: boolean
}) {
	const tabCount = useWorkspaceStore((state) => state.panes[state.activePaneId]?.tabs.length ?? 0)
	const editorContextMenuItems = usePluginStore((state) => state.contextMenuItems)
	const insets = useSafeAreaInsets()
	const [isMenuOpen, setMenuOpen] = useState(false)
	const writingContext = useSyncExternalStore(
		workspaceChannel.subscribeWritingContext,
		workspaceChannel.getWritingContext,
	)
	if (find.open) {
		if (!IS_IOS) return null
		return (
			<View style={{ paddingBottom: keyboardVisible ? 0 : insets.bottom }}>
				<FindBar find={find} />
			</View>
		)
	}
	if (editing || isMenuOpen) {
		const toolbar = buildKeyboardToolbar(
			writingContext,
			(commandId) => {
				if (commandId === "format.image" && filePath) void insertImageFromLibrary(filePath)
				else runEditorCommand(commandId)
			},
			() => {
				if (filePath) presentInsertTemplate(filePath)
			},
			selectContextMenuItems({ contextMenuItems: editorContextMenuItems }, "editor", {
				filePath,
				location: "editor",
			}).map((item) => ({ key: item.key, label: item.label, onPress: () => void item.run() })),
		)
		return (
			<>
				<SuggestionList />
				<KeyboardToolbar
					{...toolbar}
					onHideKeyboard={hideKeyboard}
					onMenuOpenChange={(isOpen) => {
						setMenuOpen(isOpen)
						// The menu of Android closes the keyboard.
						if (!isOpen && !IS_IOS) runEditorCommand("mobile.focus")
					}}
				/>
			</>
		)
	}
	return (
		<NoteBottomMenu
			groups={buildNoteBottomMenuGroups({
				onFind: () => openSearch(),
				onNewNote: () => captureInVault(),
				onTabs: () => presentSheet("tabs"),
				tabCount,
			})}
		/>
	)
}

export function NoteScreen() {
	useHideTabBar()
	const params = useLocalSearchParams<{ filePath?: string | string[] }>()
	const filePath = getParam(params.filePath)
	useActiveNoteTab(filePath)
	const { colors } = useMobileColors()
	const vaultPath = useVaultStore((state) => state.vault?.path)
	const mode = useEditorStore((state) => state.mode)
	const canEdit = useCanEditNote(filePath)
	const setMode = useEditorStore((state) => state.setMode)
	const keyboardVisible = useKeyboardVisible()
	const find = useFindInNote()
	const session = useCollabNoteSession(filePath)
	useNoteCollabBridge(filePath, !usesNoteField, workspaceChannel.sendCollab)
	const properties = useNoteProperties(filePath, { trackUsage: false })
	const [dialog, setDialog] = useState<NoteDialog>("none")
	const [titleEditing, setTitleEditing] = useState(false)
	const [propertyEditing, setPropertyEditing] = useState(false)
	const title = (filePath && getNotePathPresentation(filePath, vaultPath).title) || "Note"
	const relativePath = filePath && vaultPath ? (toVaultRelativePath(filePath, vaultPath) ?? "") : ""
	const writingAbove = titleEditing || propertyEditing
	const editing =
		keyboardVisible && !find.open && !writingAbove && mode !== "reading" && canEdit
	useEffect(() => {
		if (!canEdit) hideKeyboard()
	}, [canEdit])
	const changeMode = (next: EditorMode) => {
		triggerSelectionHaptic()
		setMode(next)
	}
	const menuGroups = useNoteMenu({
		filePath,
		mode,
		onAddProperty:
			filePath && properties.shown.length === 0
				? () => presentPropertyRoute(filePath, "add")
				: undefined,
		onChangeMode: changeMode,
		onDialog: setDialog,
		onFind: find.show,
		onRename: () => setTitleEditing(true),
		relativePath,
		title,
	})
	const headerState: NoteHeaderState = {
		colors,
		find,
		menuGroups,
		onEdit: mode === "reading" ? () => changeMode("live-preview") : undefined,
		title,
	}

	return (
		<>
			<Stack.Screen options={buildNoteScreenOptions(headerState, IS_IOS)} />
			{IS_IOS ? <NoteToolbarIos state={headerState} /> : null}
			<NoteEditorScreen
				bottom={
					<NoteBottomBar
						editing={editing}
						filePath={filePath}
						find={find}
						keyboardVisible={keyboardVisible}
					/>
				}
				filePath={filePath}
				top={
					<>
						<NoteTitle
							editable={mode !== "reading" && canEdit}
							editing={titleEditing}
							filePath={filePath}
							onEditingChange={setTitleEditing}
							title={title}
						/>
						{canEdit ? null : <ViewOnlySign />}
						<NoteConflictBanner filePath={filePath} vaultPath={vaultPath} />
						{session.live ? <PresenceRow session={session} /> : null}
						<NotePropertiesBlock
							onEditingChange={setPropertyEditing}
							properties={properties}
						/>
					</>
				}
			/>
			<NoteDialogs dialog={dialog} filePath={filePath} onClose={() => setDialog("none")} />
		</>
	)
}
