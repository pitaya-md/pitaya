import { Stack, useLocalSearchParams } from "expo-router"
import { useEffect, useState } from "react"
import { Keyboard, Platform, View } from "react-native"
import { useSafeAreaInsets } from "react-native-safe-area-context"

import { useCollabNoteSession } from "@/features/collab/collabAdapter"
import { PresenceRow } from "@/features/collab/PresenceRow"
import { NoteConflictBanner } from "@/features/conflict/NoteConflictBanner"
import { noteEditors, type WritingContext } from "@/features/editor/noteEditors"
import { NoteEditorScreen } from "@/features/editor/NoteEditorScreen"
import { presentSheet, useActiveNoteTab } from "@/features/navigation/routes"
import { useHideTabBar } from "@/features/navigation/tabBarVisibility"
import { FindBar } from "@/features/note/FindBar"
import { FormatMenu } from "@/features/note/FormatMenu"
import { KeyboardToolbar } from "@/features/note/KeyboardToolbar"
import { buildKeyboardToolbar } from "@/features/note/keyboardToolbarItems"
import { useCanEditNote } from "@/features/note/noteAccess"
import { NoteBottomButton } from "@/features/note/NoteBottomButton"
import { type NoteDialog, NoteDialogs } from "@/features/note/NoteDialogs"
import {
	buildNoteScreenOptions,
	type NoteHeaderState,
	NoteToolbarIos,
	NoteTopBar,
	TOP_BAR_HEIGHT,
} from "@/features/note/NoteHeader"
import { NoteIcon } from "@/features/note/NoteIcon"
import { insertImageFromLibrary } from "@/features/note/noteImages"
import { NotePropertiesBlock } from "@/features/note/NotePropertiesBlock"
import { NoteTitle } from "@/features/note/NoteTitle"
import { SuggestionList } from "@/features/note/SuggestionList"
import { type FindInNote, useFindInNote } from "@/features/note/useFindInNote"
import { useNoteMenu } from "@/features/note/useNoteMenu"
import { useQuietControls } from "@/features/note/useQuietControls"
import { ViewOnlySign } from "@/features/note/ViewOnlySign"
import { pluginActions } from "@/features/plugins/pluginMenus"
import { usePlugins } from "@/features/plugins/pluginsStore"
import { presentPropertyRoute } from "@/features/properties/propertyRoutes"
import { useNoteProperties } from "@/features/properties/useNoteProperties"
import { presentInsertTemplate } from "@/features/templates/insertTemplate"
import { useKeyboardVisible } from "@/hooks/useKeyboardVisible"
import { useMobileColors } from "@/hooks/useMobileColors"
import { type EditorMode, useEditorStore } from "@/stores/editorStore"
import { useVaultStore } from "@/stores/vaultStore"
import { triggerSelectionHaptic } from "@/utils/haptics"
import { toVaultRelativePath } from "@/utils/paths"
import { getNotePathPresentation } from "@/vault/fileName"

const IS_IOS = Platform.OS === "ios"

function getParam(value: string | string[] | undefined): string | null {
	if (Array.isArray(value)) return value[0] ?? null
	return value ?? null
}

function runEditorCommand(commandId: string): void {
	triggerSelectionHaptic()
	noteEditors.run(commandId)
}

function hideKeyboard(): void {
	noteEditors.run("mobile.blur")
	Keyboard.dismiss()
}

function useKeyboardToolbar(filePath: string | null, writingContext: WritingContext) {
	const plugins = usePlugins((store) => store.plugins)
	return buildKeyboardToolbar(
		writingContext,
		(commandId) => {
			if (commandId === "format.image" && filePath) void insertImageFromLibrary(filePath)
			else runEditorCommand(commandId)
		},
		() => {
			if (filePath) presentInsertTemplate(filePath)
		},
		pluginActions(plugins, "editor", filePath).map(({ key, label, run }) => ({
			key,
			label,
			onPress: run,
		})),
	)
}

function NoteFindBar({ find, keyboardVisible }: { find: FindInNote; keyboardVisible: boolean }) {
	const insets = useSafeAreaInsets()
	if (!IS_IOS) return null
	return (
		<View style={{ paddingBottom: keyboardVisible ? 0 : insets.bottom }}>
			<FindBar find={find} />
		</View>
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
	const [writingContext, setWritingContext] = useState<WritingContext>("text")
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
	const toolbar = useKeyboardToolbar(filePath, writingContext)
	const [isFormatMenuOpen, setFormatMenuOpen] = useState(false)
	if (isFormatMenuOpen && !editing) setFormatMenuOpen(false)
	const controls = useQuietControls({
		isHeld: find.open,
		isWriting: keyboardVisible && !find.open,
	})
	const changeMode = (next: EditorMode) => {
		triggerSelectionHaptic()
		setMode(next)
	}
	const menuGroups = useNoteMenu({
		filePath,
		mode,
		hasIcon: properties.icon !== null,
		hasProperties: properties.shown.length > 0,
		onChangeMode: changeMode,
		onDialog: setDialog,
		onFind: find.show,
		onProperties: () => {
			if (!filePath) return
			if (properties.shown.length > 0) presentPropertyRoute(filePath)
			else presentPropertyRoute(filePath, "add")
		},
		onRename: () => {
			noteEditors.run("mobile.show-top")
			setTitleEditing(true)
		},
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
			<Stack.Screen options={buildNoteScreenOptions(headerState, controls.areShown)} />
			{IS_IOS ? <NoteToolbarIos state={headerState} /> : null}
			<NoteEditorScreen
				above={
					<>
						{properties.icon ? (
							<NoteIcon
								icon={properties.icon}
								onPress={
									mode !== "reading" && canEdit && filePath
										? () => presentSheet("note-icon", { filePath })
										: undefined
								}
							/>
						) : null}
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
				bar={{
					content: IS_IOS ? null : (
						<NoteTopBar isShown={controls.areShown} state={headerState} />
					),
					height: TOP_BAR_HEIGHT,
				}}
				bottom={
					find.open ? (
						<NoteFindBar find={find} keyboardVisible={keyboardVisible} />
					) : editing ? (
						<>
							<SuggestionList />
							<KeyboardToolbar
								{...toolbar}
								isMenuOpen={isFormatMenuOpen}
								onHideKeyboard={hideKeyboard}
								onToggleMenu={() => setFormatMenuOpen(!isFormatMenuOpen)}
							/>
						</>
					) : (
						<NoteBottomButton
							isShown={controls.areShown}
							onPress={() => presentSheet("outline", filePath ? { filePath } : undefined)}
						/>
					)
				}
				filePath={filePath}
				onScrolled={controls.onScrolled}
				onWritingContext={setWritingContext}
				overlay={
					isFormatMenuOpen ? (
						<FormatMenu groups={toolbar.more} onClose={() => setFormatMenuOpen(false)} />
					) : null
				}
			/>
			<NoteDialogs dialog={dialog} filePath={filePath} onClose={() => setDialog("none")} />
		</>
	)
}
