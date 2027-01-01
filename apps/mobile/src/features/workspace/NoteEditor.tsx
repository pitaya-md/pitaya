import { getErrorMessage, noteCache, useAuthStore, useEditorStore, useVaultStore } from "@pitaya/core"
import { useHotkeysStore } from "@pitaya/commands/hotkeys"
import { getPlatform } from "@pitaya/platform"
import { useEffect, useMemo, useRef, useState, useSyncExternalStore } from "react"
import { ActivityIndicator, StyleSheet, Text, View } from "react-native"

import { copiesText, foldsLines, noteShortcuts } from "@/features/editor/noteCommands"
import { toast } from "@/features/feedback/useToast"
import { findRequest } from "@/features/note/findRequest"
import { canEditNote, useCanEditNote } from "@/features/note/noteAccess"
import { insertImageFromLibrary, insertPastedImage } from "@/features/note/noteImages"
import { keepText } from "@/features/sync/keepText"
import { themeStore } from "@/features/themes/themeStore"
import { createNoteFieldText, type NoteFieldText } from "@/features/workspace/noteFieldText"
import { followNoteLink } from "@/features/workspace/noteLinks"
import { noteSuggestions } from "@/features/workspace/noteSuggestions"
import {
	isEditorCommand,
	type NoteFieldEditor,
	workspaceChannel,
} from "@/features/workspace/workspaceChannel"
import { useMobileColors } from "@/hooks/useMobileColors"
import { toCorePath } from "@/platform/coreVaults"
import { findPicture } from "@/platform/noteIndex"
import { getSettings } from "@/platform/settingsState"
import type { NoteSuggestion } from "../../../modules/pitaya-core"
import {
	NoteField,
	type NoteFieldHandle,
	type TypedStart,
} from "../../../modules/pitaya-core/noteField"

/** Only test builds have the native editor until it can do all that the one in the WebView does. */
export const usesNoteField = process.env.EXPO_PUBLIC_NATIVE_EDITOR === "1"

const COMMIT_DELAY_MS = 750
const STEPS = { next: 1, prev: -1 }

function reportFailure(error: unknown): void {
	console.error("[Note editor failed]", error)
}

async function copyText(text: string | null): Promise<void> {
	if (!text) return toast("Nothing to copy here")
	await getPlatform().clipboard.writeText(text)
	toast("Copied")
}

async function runCommand(
	field: NoteFieldHandle,
	commandId: string,
	payload?: unknown,
): Promise<void> {
	if (foldsLines(commandId)) return field.fold(commandId)
	if (copiesText(commandId)) return copyText(await field.copied(commandId))
	switch (commandId) {
		case "editor.find":
			return findRequest.ask()
		case "mobile.focus":
			return field.startWriting()
		case "mobile.blur":
			return field.stopWriting()
		case "mobile.slash":
			return field.insert("/")
		case "mobile.insert-text":
			return field.insert(String(payload))
		case "mobile.reveal-line":
			return field.showLine(Number(payload))
		default:
			return field.run(commandId)
	}
}

async function choose(
	field: NoteFieldHandle,
	filePath: string,
	{ command, text }: NoteSuggestion,
): Promise<void> {
	if (command !== "format.image") return field.choose(text, command)
	await field.choose("", null)
	await insertImageFromLibrary(filePath)
}

async function copyCode(code: string): Promise<void> {
	await getPlatform().clipboard.writeText(code)
	toast("Code copied")
}

async function share(field: NoteFieldHandle, filePath: string): Promise<void> {
	const user = useAuthStore.getState().user
	if (!user) return
	const { location, path } = await toCorePath(filePath)
	await field.share(location, path, user.userId, user.displayName?.trim() || user.email)
}

/** The native text view, in the frame that the screen of the note gives it. */
export function NoteEditor({ isShown }: { isShown: boolean }) {
	const { colors } = useMobileColors()
	const theme = useSyncExternalStore(themeStore.subscribe, themeStore.getState)
	const bottomInset = useSyncExternalStore(
		workspaceChannel.subscribeBottomInset,
		workspaceChannel.getBottomInset,
	)
	const mode = useEditorStore((state) => state.mode)
	const isSource = mode === "source"
	const canEdit = useCanEditNote(useEditorStore((state) => state.activeFilePath))
	const userId = useAuthStore((state) => state.user?.userId)
	const [commitProblem, setCommitProblem] = useState<string | null>(null)
	const [frontmatterProblem, setFrontmatterProblem] = useState<string | null>(null)
	const [isFilling, setIsFilling] = useState(false)
	const fieldRef = useRef<NoteFieldHandle>(null)
	const textRef = useRef<NoteFieldText | null>(null)
	const filePathRef = useRef<string | null>(null)
	/** Where a link leads in a note that is about to open. */
	const placeRef = useRef<{ filePath: string; line: number } | null>(null)
	const timerRef = useRef<ReturnType<typeof setTimeout> | null>(null)
	const { appearance, manifest, palette, sheets } = theme
	const { scheme } = palette
	const bindings = useHotkeysStore((state) => state.bindings)
	const shortcuts = useMemo(
		() => noteShortcuts(bindings, isEditorCommand),
		[bindings],
	)
	const noteTheme = useMemo(
		() => ({
			appearance,
			manifest,
			stylesheet: sheets?.[scheme] ?? null,
			isDark: scheme === "dark",
			isSource,
		}),
		[appearance, isSource, manifest, scheme, sheets],
	)

	useEffect(() => {
		async function showPlace(): Promise<void> {
			const place = placeRef.current
			if (!place || place.filePath !== filePathRef.current) return
			placeRef.current = null
			await fieldRef.current?.showLine(place.line)
		}

		const text = createNoteFieldText({
			field: () => fieldRef.current,
			share,
			canEdit: canEditNote,
			commit: workspaceChannel.commitText,
			save: (filePath) => noteCache.flush(filePath),
			onClosed: (filePath) => noteCache.restoreDiskContent(filePath),
			onCursor: ({ column, line, offset }) =>
				useEditorStore.getState().updateCursor({ col: column, line, offset }),
			onSettled: (error) => {
				setCommitProblem(error ? getErrorMessage(error) : null)
				if (error) reportFailure(error)
			},
		})
		textRef.current = text
		const editor: NoteFieldEditor = {
			show(note) {
				setFrontmatterProblem(note.projection.frontmatterError)
				filePathRef.current = note.filePath
				text.show(note).then(showPlace).catch(reportFailure)
			},
			close: text.close,
			flush: text.catchUp,
			run(commandId, payload) {
				const field = fieldRef.current
				if (field) runCommand(field, commandId, payload).catch(reportFailure)
			},
			async find(query, direction) {
				const found = await fieldRef.current?.find(query, direction ? STEPS[direction] : null)
				return found ?? { current: 0, total: 0 }
			},
			choose(suggestion) {
				const field = fieldRef.current
				const filePath = filePathRef.current
				noteSuggestions.clear()
				if (field && filePath) choose(field, filePath, suggestion).catch(reportFailure)
			},
		}
		return workspaceChannel.attachNoteField(editor)
	}, [])

	useEffect(() => {
		textRef.current?.shareAgain().catch(reportFailure)
	}, [userId])

	/** A picture can arrive after the note that shows it. */
	useEffect(
		() =>
			useVaultStore.subscribe((state, before) => {
				if (state.fileTreeVersion === before.fileTreeVersion) return
				fieldRef.current?.wantMissingPictures().catch(reportFailure)
			}),
		[],
	)

	/** Others can write without a pause, so only the person here puts the commit off. */
	function handleEdit(isTyped: boolean): void {
		const text = textRef.current
		if (!text) return
		text.markEdited(isTyped)
		if (timerRef.current) {
			if (!isTyped) return
			clearTimeout(timerRef.current)
		}
		timerRef.current = setTimeout(() => {
			timerRef.current = null
			text.flush().catch(reportFailure)
		}, COMMIT_DELAY_MS)
	}

	function handleTyped({ kind, query = "" }: Partial<TypedStart>): void {
		const filePath = filePathRef.current
		const isWanted = kind && (kind !== "command" || getSettings().editor.slashCommands)
		if (filePath && isWanted) noteSuggestions.ask(filePath, { kind, query })
		else noteSuggestions.clear()
	}

	function showLineOf(filePath: string, line: number): void {
		if (filePath === filePathRef.current) fieldRef.current?.showLine(line).catch(reportFailure)
		else placeRef.current = { filePath, line }
	}

	async function showPicture(name: string): Promise<void> {
		const note = filePathRef.current
		if (!note) return
		const location = await findPicture(note, name).catch((error) => {
			console.warn("[Picture not found]", error)
			return null
		})
		if (note === filePathRef.current) await fieldRef.current?.showPicture(name, location)
	}

	const problem = commitProblem ?? frontmatterProblem
	return (
		<View style={[StyleSheet.absoluteFill, { backgroundColor: colors.background }]}>
			{problem ? (
				<Text
					style={[
						styles.problem,
						{ backgroundColor: colors.errorBackground, color: colors.destructiveText },
					]}
				>
					{problem}
				</Text>
			) : null}
			<NoteField
				coveredBelow={bottomInset}
				isWritable={isShown && mode !== "reading" && canEdit}
				mayChange={canEdit}
				noteTheme={noteTheme}
				onCopyCode={({ nativeEvent }) => void copyCode(nativeEvent.code).catch(reportFailure)}
				onEdit={({ nativeEvent }) => handleEdit(nativeEvent.isTyped)}
				onFilling={({ nativeEvent }) => setIsFilling(nativeEvent.isWaiting)}
				onLink={({ nativeEvent }) => {
					if (filePathRef.current) followNoteLink(filePathRef.current, nativeEvent, showLineOf)
				}}
				onPicturePasted={({ nativeEvent: { note, location, mimeType } }) =>
					void insertPastedImage(note, location, mimeType).catch(reportFailure)
				}
				onPictureWanted={({ nativeEvent }) =>
					void showPicture(nativeEvent.name).catch(reportFailure)
				}
				onSaveWanted={({ nativeEvent }) =>
					void textRef.current?.saveFor(nativeEvent.number).catch(reportFailure)
				}
				onShortcut={({ nativeEvent }) => {
					const field = fieldRef.current
					if (field) runCommand(field, nativeEvent.command).catch(reportFailure)
				}}
				onTextSetAside={() => {
					if (filePathRef.current) noteCache.tellTextSetAside(filePathRef.current)
				}}
				onTextUnkept={({ nativeEvent }) => {
					if (filePathRef.current) keepText(filePathRef.current, nativeEvent.text)
				}}
				onTyped={({ nativeEvent }) => handleTyped(nativeEvent)}
				onWritingContext={({ nativeEvent }) =>
					void workspaceChannel.receive({ type: "writingContext", context: nativeEvent.context })
				}
				ref={fieldRef}
				shortcuts={shortcuts}
				style={styles.field}
			/>
			{isFilling ? (
				<ActivityIndicator
					accessibilityLabel="Loading the note"
					color={colors.secondaryLabel}
					style={styles.filling}
				/>
			) : null}
		</View>
	)
}

const styles = StyleSheet.create({
	field: {
		flex: 1,
	},
	filling: {
		alignSelf: "center",
		position: "absolute",
		top: 16,
	},
	problem: {
		fontSize: 12,
		lineHeight: 16,
		paddingHorizontal: 16,
		paddingVertical: 8,
	},
})
