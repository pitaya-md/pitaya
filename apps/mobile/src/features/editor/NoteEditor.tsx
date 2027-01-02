import {
	type ReactNode,
	useEffect,
	useEffectEvent,
	useMemo,
	useRef,
	useState,
	useSyncExternalStore,
} from "react"
import { ActivityIndicator, StyleSheet, Text, View } from "react-native"

import { useHotkeysStore } from "@/commands/hotkeysStore"
import { ScrolledBy } from "@/components/ui/scrolledBy"
import {
	copiesText,
	foldsLines,
	isNoteCommand,
	noteShortcuts,
} from "@/features/editor/noteCommands"
import {
	type NoteEditorHandle,
	noteEditors,
	type WritingContext,
} from "@/features/editor/noteEditors"
import { followNoteLink } from "@/features/editor/noteLinks"
import { noteSuggestions } from "@/features/editor/noteSuggestions"
import { createOpenNote, lastCursor } from "@/features/editor/openNote"
import { toast } from "@/features/feedback/useToast"
import { findRequest } from "@/features/note/findRequest"
import { useCanEditNote } from "@/features/note/noteAccess"
import { discardUntouchedCapture, takeCursorRequest } from "@/features/note/noteCapture"
import { insertImageFromLibrary, insertPastedImage } from "@/features/note/noteImages"
import { declaredCallouts, usePlugins } from "@/features/plugins/pluginsStore"
import { themeStore } from "@/features/themes/themeStore"
import { useMobileColors } from "@/hooks/useMobileColors"
import { getPlatform } from "@/platform"
import { findPicture } from "@/platform/noteIndex"
import { getSettings } from "@/platform/settingsState"
import { useAuthStore } from "@/stores/authStore"
import { useEditorStore } from "@/stores/editorStore"
import { useVaultStore } from "@/stores/vaultStore"
import { getErrorMessage } from "@/utils/reportAppError"

import type { NoteSuggestion } from "../../../modules/pitaya-core"
import {
	NoteField,
	type NoteFieldHandle,
	type TypedStart,
} from "../../../modules/pitaya-core/noteField"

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
			return field.insert("/", false)
		case "mobile.insert-text":
			return field.insert(String(payload), false)
		case "mobile.replace-selection":
			return field.insert(String(payload), true)
		case "mobile.show-top":
			return field.showTop()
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

interface NoteEditorProps {
	/** Stands above the text and scrolls with it. */
	above?: ReactNode
	/** How much of its start the buttons of the screen cover. */
	coveredAbove: number
	/** How much of its end the bar of the screen covers. */
	coveredBelow: number
	filePath: string
	/** Whether its screen is in front. Behind a sheet the note stays as it is. */
	isInFront: boolean
	/** Whether the screen stopped moving, because the keyboard would close with it. */
	isSettled: boolean
	onScrolled?: (offset: number) => void
	onUnreadable: (error: unknown) => void
	onWritingContext?: (context: WritingContext) => void
}

/** The native text view with the note of a screen. */
export function NoteEditor({
	above,
	coveredAbove,
	coveredBelow,
	filePath,
	isInFront,
	isSettled,
	onScrolled,
	onUnreadable,
	onWritingContext,
}: NoteEditorProps) {
	const { colors } = useMobileColors()
	const scrolledRef = useRef(0)
	const [spaceAbove, setSpaceAbove] = useState(0)
	const theme = useSyncExternalStore(themeStore.subscribe, themeStore.getState)
	const mode = useEditorStore((state) => state.mode)
	const isSource = mode === "source"
	const canEdit = useCanEditNote(filePath)
	const userId = useAuthStore((state) => state.user?.userId)
	const [commitProblem, setCommitProblem] = useState<string | null>(null)
	const [frontmatterProblem, setFrontmatterProblem] = useState<string | null>(null)
	const [isFilling, setIsFilling] = useState(false)
	const [openPath, setOpenPath] = useState<string | null>(null)
	const isOpen = openPath === filePath
	const fieldRef = useRef<NoteFieldHandle>(null)
	const timerRef = useRef<ReturnType<typeof setTimeout> | null>(null)
	const [failure, setFailure] = useState<{ error: unknown } | null>(null)
	const tellUnreadable = useEffectEvent(onUnreadable)
	const [note] = useState(() =>
		createOpenNote({
			onChange: (snapshot) => setFrontmatterProblem(snapshot.projection.frontmatterError),
			onCursor(path, { column, line, offset }) {
				const { activeFilePath, updateCursor } = useEditorStore.getState()
				if (path === activeFilePath) updateCursor({ col: column, line, offset })
			},
			onError: (error) => setFailure({ error }),
			onOpen: setOpenPath,
			onSettled(error) {
				setCommitProblem(error ? getErrorMessage(error) : null)
				if (error) reportFailure(error)
			},
		}),
	)
	const { appearance, manifest, palette, sheets } = theme
	const { scheme } = palette
	const bindings = useHotkeysStore((state) => state.bindings)
	const shortcuts = useMemo(() => noteShortcuts(bindings, isNoteCommand), [bindings])
	const callouts = usePlugins(declaredCallouts)
	const noteTheme = useMemo(
		() => ({
			appearance,
			callouts,
			isDark: scheme === "dark",
			isSource,
			...(manifest && sheets ? { manifest, stylesheet: sheets[scheme] } : null),
		}),
		[appearance, callouts, isSource, manifest, scheme, sheets],
	)
	const editor = useMemo<NoteEditorHandle>(
		() => ({
			filePath,
			flush: note.catchUp,
			run(commandId, payload) {
				const field = fieldRef.current
				if (field) runCommand(field, commandId, payload).catch(reportFailure)
			},
			async find(query, direction) {
				const found = await fieldRef.current?.find(query, direction ? STEPS[direction] : null)
				return found ?? { current: 0, total: 0 }
			},
			async returnToCursor() {
				const offset = lastCursor(filePath)
				if (offset !== null) await fieldRef.current?.putCursor(offset)
			},
			choose(suggestion) {
				const field = fieldRef.current
				noteSuggestions.clear()
				if (field) choose(field, filePath, suggestion).catch(reportFailure)
			},
		}),
		[filePath, note],
	)

	useEffect(() => {
		if (failure) tellUnreadable(failure.error)
	}, [failure])

	useEffect(() => {
		const close = note.open(filePath)
		return () => {
			void close().then((isDone) => {
				if (isDone) void discardUntouchedCapture(filePath)
			})
		}
	}, [filePath, note])

	useEffect(() => {
		note.start().catch(reportFailure)
		return note.release
	}, [note])

	useEffect(() => noteEditors.add(editor), [editor])

	useEffect(() => {
		note.setInFront(isInFront).catch(reportFailure)
	}, [isInFront, note])

	useEffect(() => {
		if (!isInFront) return
		return () => noteEditors.leave(filePath)
	}, [filePath, isInFront])

	useEffect(() => {
		if (isInFront && isOpen) noteEditors.enter(editor)
	}, [editor, isInFront, isOpen])

	useEffect(() => {
		if (!isOpen || !isInFront || !isSettled || !takeCursorRequest(filePath)) return
		fieldRef.current?.startWriting().catch(reportFailure)
	}, [filePath, isInFront, isOpen, isSettled])

	useEffect(() => {
		note.shareAgain().catch(reportFailure)
	}, [note, userId])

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
		note.markEdited(isTyped)
		if (timerRef.current) {
			if (!isTyped) return
			clearTimeout(timerRef.current)
		}
		timerRef.current = setTimeout(() => {
			timerRef.current = null
			note.flush().catch(reportFailure)
		}, COMMIT_DELAY_MS)
	}

	function handleTyped({ kind, query = "" }: Partial<TypedStart>): void {
		const isWanted = kind && (kind !== "command" || getSettings().editor.slashCommands)
		if (isWanted) noteSuggestions.ask(filePath, { kind, query })
		else noteSuggestions.clear()
	}

	async function showPicture(name: string): Promise<void> {
		const location = await findPicture(filePath, name).catch((error) => {
			console.warn("[Picture not found]", error)
			return null
		})
		await fieldRef.current?.showPicture(name, location)
	}

	const problem = commitProblem ?? frontmatterProblem
	return (
		<View style={[styles.root, { backgroundColor: colors.background }]}>
			{problem ? (
				<Text
					style={[
						styles.problem,
						{ marginTop: coveredAbove },
						{ backgroundColor: colors.errorBackground, color: colors.destructiveText },
					]}
				>
					{problem}
				</Text>
			) : null}
			<NoteField
				coveredBelow={coveredBelow}
				isWritable={isInFront && mode !== "reading" && canEdit}
				mayChange={canEdit}
				note={note.fieldNote}
				noteTheme={noteTheme}
				onCopyCode={({ nativeEvent }) => void copyCode(nativeEvent.code).catch(reportFailure)}
				onEdit={({ nativeEvent }) => handleEdit(nativeEvent.isTyped)}
				onFilling={({ nativeEvent }) => setIsFilling(nativeEvent.isWaiting)}
				onLink={({ nativeEvent }) => followNoteLink(filePath, nativeEvent, noteEditors.showLine)}
				onPicturePasted={({ nativeEvent: { note: target, location, mimeType } }) =>
					void insertPastedImage(target, location, mimeType).catch(reportFailure)
				}
				onPictureWanted={({ nativeEvent }) =>
					void showPicture(nativeEvent.name).catch(reportFailure)
				}
				onScrolled={({ nativeEvent: { offset } }) => {
					scrolledRef.current = offset
					onScrolled?.(offset)
				}}
				onShortcut={({ nativeEvent }) => {
					const field = fieldRef.current
					if (field) runCommand(field, nativeEvent.command).catch(reportFailure)
				}}
				onTyped={({ nativeEvent }) => handleTyped(nativeEvent)}
				onWritingContext={({ nativeEvent }) => onWritingContext?.(nativeEvent.context)}
				ref={fieldRef}
				shortcuts={shortcuts}
				spaceAbove={spaceAbove}
				style={styles.field}
			>
				<View
					onLayout={({ nativeEvent }) => setSpaceAbove(nativeEvent.layout.height)}
					style={[styles.above, { paddingTop: problem ? 0 : coveredAbove }]}
				>
					<ScrolledBy value={scrolledRef}>{above}</ScrolledBy>
				</View>
			</NoteField>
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
	above: {
		left: 0,
		position: "absolute",
		right: 0,
		top: 0,
	},
	field: {
		flex: 1,
	},
	filling: {
		alignSelf: "center",
		position: "absolute",
		top: 16,
	},
	root: {
		flex: 1,
	},
	problem: {
		fontSize: 12,
		lineHeight: 16,
		paddingHorizontal: 16,
		paddingVertical: 8,
	},
})
