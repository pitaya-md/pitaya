import { type CommandEntry, executeCommand, registerCommands } from "@pitaya/commands"
import {
	createCoreServices,
	type NoteDocumentSession,
	type NoteDocumentSnapshot,
	type NoteTextUpdate,
	openPluginMarkdownTab,
	useEditorStore,
} from "@pitaya/core"
import { getPlatform } from "@pitaya/platform"
import { createPluginUiMirror, type JsonValue } from "@pitaya/plugin-host-core"
import type { ReactNode, RefObject } from "react"
import { setBookmark, toggleBookmark } from "@/features/bookmarks/bookmarksStore"
import { openMobileNote } from "@/bootstrap/appCommands"
import { createNoteCommands } from "@/features/editor/noteCommands"
import { saveNoteImage } from "@/features/note/noteImageFiles"
import { openPluginView } from "@/features/plugins/openPluginView"
import { receiveCollabBridgeMessage } from "@/features/workspace/collabBridge"
import {
	answerWorkspaceRequest,
	type CollabBridgeMessage,
	createWorkspaceRequests,
	type EditorCommandSummary,
	isForwardedPlatformMethod,
	type WorkspaceDocument,
	type WorkspaceFindResult,
	type WorkspaceInboundMessage,
	type WorkspaceOutboundMessage,
	type WorkspaceServiceCall,
	type WorkspaceViewHandle,
	type WritingContext,
} from "@/features/workspace/workspaceProtocol"
import {
	startWorkspaceStatePublisher,
	type WorkspaceStatePublisher,
} from "@/features/workspace/workspaceState"
import type { NoteSuggestion } from "../../../modules/pitaya-core"
import { PitayaNative, type WebViewFocus } from "../../../modules/pitaya-native"

export interface WorkspaceRect {
	x: number
	y: number
	width: number
	height: number
}

export interface WorkspaceLayout {
	owner: object | null
	rect: WorkspaceRect | null
	visible: boolean
}

/** A native editor in place of the one in the WebView. */
export interface NoteFieldEditor {
	show(note: NoteDocumentSnapshot): void
	/** Fails when the last text of the note was not accepted. */
	close(filePath: string): Promise<void>
	/** Also takes what others wrote and waits for a pause. */
	flush(): Promise<void>
	run(commandId: string, payload?: JsonValue): void
	find(query: string, direction?: "next" | "prev"): Promise<WorkspaceFindResult>
	choose(suggestion: NoteSuggestion): void
}

export interface WorkspaceChrome {
	owner: object | null
	node: ReactNode
}

/** Names the frame around the editor, for the native side to find. */
export const EDITOR_FRAME_ID = "workspace-editor"

const FOCUS_COMMAND = "mobile.focus"
const STALE_COMMIT_ERROR = "The note changed before this mobile editor commit could be applied."

const coreServices = createCoreServices()
const requests = createWorkspaceRequests()
const sessions = new Map<string, NoteDocumentSession[]>()
const watchers = new Map<number, () => void>()
const layoutListeners = new Set<() => void>()
const styleListeners = new Set<() => void>()
const chromeListeners = new Set<() => void>()
const writingContextListeners = new Set<() => void>()
const bottomInsetListeners = new Set<() => void>()

let viewRef: RefObject<WorkspaceViewHandle | null> | null = null
let publisher: WorkspaceStatePublisher | null = null
let connected = false
let noteField: NoteFieldEditor | null = null
let queue: WorkspaceInboundMessage[] = []
let shownDocument: NoteDocumentSnapshot | null = null
let layout: WorkspaceLayout = { owner: null, rect: null, visible: false }
let chrome: WorkspaceChrome = { owner: null, node: null }
let bottomInset = 0
let writingContext: WritingContext = "text"
let communityStyles = ""

const pluginUiMirror = createPluginUiMirror({
	send: (message) => post({ type: "plugin", message }),
	getVaultPath: coreServices.getVaultPath,
})

function waitsForConnection(message: WorkspaceInboundMessage): boolean {
	if (message.type === "command") return message.commandId === FOCUS_COMMAND
	return message.type === "plugin" || message.type === "closeDocument" || message.type === "collab"
}

function post(message: WorkspaceInboundMessage): void {
	const handle = viewRef?.current
	if (connected && handle) {
		handle.receive(message)
		return
	}
	if (waitsForConnection(message)) queue.push(message)
}

function stopWatchers(): void {
	for (const stop of watchers.values()) stop()
	watchers.clear()
}

function setCommunityStyles(css: string): void {
	if (css === communityStyles) return
	communityStyles = css
	for (const listener of styleListeners) listener()
}

function resetConnection(reason: string): void {
	pluginUiMirror.dispose()
	requests.rejectAll(reason)
	stopWatchers()
	setCommunityStyles("")
	queue = []
}

function setWritingContext(next: WritingContext): void {
	if (next === writingContext) return
	writingContext = next
	for (const listener of writingContextListeners) listener()
}

function handleReady(): void {
	setWritingContext("text")
	if (connected) resetConnection("The workspace WebView reloaded")
	connected = true
	const handle = viewRef?.current
	if (!handle || !publisher) return
	handle.receive({ type: "state", patch: publisher.snapshot() })
	if (!noteField) {
		if (shownDocument) handle.receive({ type: "openDocument", document: toWorkspaceDocument(shownDocument) })
		handle.receive({ type: "showEditor", visible: layout.visible })
	}
	handle.receive({ type: "bottomInset", value: bottomInset })
	const queued = queue
	queue = []
	for (const message of queued) handle.receive(message)
}

function toWorkspaceDocument(snapshot: NoteDocumentSnapshot): WorkspaceDocument {
	return {
		filePath: snapshot.filePath,
		body: snapshot.body,
		revision: snapshot.revision,
		frontmatterMeta: snapshot.projection.meta,
		frontmatterError: snapshot.projection.frontmatterError,
	}
}

function attachNoteField(editor: NoteFieldEditor): () => void {
	noteField = editor
	registerEditorCommands(createNoteCommands(sendCommand))
	if (shownDocument) editor.show(shownDocument)
	return () => {
		if (noteField === editor) noteField = null
	}
}

/** Returns the first revision that has the text. */
async function commitDocument(filePath: string, body: string, revision: number): Promise<number> {
	const session = sessions.get(filePath)?.at(-1)
	if (!session?.getSnapshot()) throw new Error("No note is open")
	if (!session.updateBody(body, { baseRevision: revision })) {
		if (!(await session.joinBody(body, revision))) throw new Error(STALE_COMMIT_ERROR)
	}
	return session.getSnapshot()?.revision ?? revision
}

/** The same for a whole note, which the native editor has. */
async function commitText(filePath: string, text: string, update: NoteTextUpdate): Promise<number> {
	const session = sessions.get(filePath)?.at(-1)
	if (!session?.getSnapshot()) throw new Error("No note is open")
	if (!session.updateText(text, update)) {
		if (!(await session.joinText(text, update.baseRevision))) throw new Error(STALE_COMMIT_ERROR)
	}
	return session.getSnapshot()?.textRevision ?? update.baseRevision
}

function callPlatform(domain: string, method: string, args: unknown[]): unknown {
	if (!isForwardedPlatformMethod(domain, method)) {
		throw new Error(`platform.${domain}.${method} is not available to the workspace WebView`)
	}
	const target = getPlatform()[domain] as unknown as Record<string, (...args: unknown[]) => unknown>
	return target[method](...args)
}

async function runServiceCall(id: number, call: WorkspaceServiceCall): Promise<unknown> {
	switch (call.kind) {
		case "openFile":
			openMobileNote(call.path)
			return null
		case "openView":
			openPluginView(call.viewKey)
			return null
		case "openMarkdownTab":
			openPluginMarkdownTab(call.pluginId, call.tab, call.options)
			return null
		case "bookmark":
			if (call.action === "toggle") return toggleBookmark(call.path, call.force)
			return setBookmark(call.path, call.action === "add")
		case "watch": {
			const stop = await getPlatform().fs.startWatching(
				call.path,
				(event) => post({ type: "watchEvent", watchId: id, event }),
				call.options,
			)
			watchers.set(id, stop)
			return null
		}
		case "unwatch":
			watchers.get(call.watchId)?.()
			watchers.delete(call.watchId)
			return null
		case "saveImage":
			return saveNoteImage(call.filePath, decodeBase64(call.base64), call.mimeType)
	}
}

function decodeBase64(value: string): Uint8Array {
	const binary = atob(value)
	const bytes = new Uint8Array(binary.length)
	for (let index = 0; index < binary.length; index++) bytes[index] = binary.charCodeAt(index)
	return bytes
}

let unregisterEditorCommands: (() => void) | null = null
let editorCommandIds: ReadonlySet<string> = new Set()

export function isEditorCommand(commandId: string): boolean {
	return editorCommandIds.has(commandId)
}

function registerEditorCommandProxies(commands: readonly EditorCommandSummary[]): void {
	registerEditorCommands(
		commands.map((command) => ({
			id: command.id,
			label: command.label,
			category: command.category,
			aliases: command.aliases,
			execute: () => sendCommand(command.id),
		})),
	)
}

function registerEditorCommands(entries: CommandEntry[]): void {
	unregisterEditorCommands?.()
	unregisterEditorCommands = registerCommands(entries)
	editorCommandIds = new Set(entries.map((entry) => entry.id))
}

async function receive(message: WorkspaceOutboundMessage): Promise<void> {
	switch (message.type) {
		case "ready":
			handleReady()
			return
		case "editorCommands":
			if (!noteField) registerEditorCommandProxies(message.commands)
			return
		case "collab":
			receiveCollabBridgeMessage(message.message)
			return
		case "plugin":
			pluginUiMirror.receive(message.message)
			return
		case "commit":
			answerWorkspaceRequest(
				message.id,
				() => commitDocument(message.filePath, message.body, message.revision),
				post,
			)
			return
		case "cursor":
			useEditorStore.getState().updateCursor({
				col: message.cursor.column,
				line: message.cursor.line,
				offset: message.cursor.offset,
			})
			return
		case "writingContext":
			setWritingContext(message.context)
			return
		case "readyToWrite":
			if (layout.visible) setNativeFocus("taken")
			return
		case "platformCall":
			answerWorkspaceRequest(
				message.id,
				() => callPlatform(message.domain, message.method, message.args),
				post,
			)
			return
		case "serviceCall":
			answerWorkspaceRequest(message.id, () => runServiceCall(message.id, message.call), post)
			return
		case "command":
			executeCommand(message.commandId, { source: "api", payload: message.payload })
			return
		case "communityStyles":
			setCommunityStyles(message.css)
			return
		case "reply":
			requests.settle(message)
	}
}

function sendCollab(message: CollabBridgeMessage): void {
	post({ type: "collab", message })
}

function sendCommand(commandId: string, payload?: JsonValue): void {
	if (noteField) {
		noteField.run(commandId, payload)
		return
	}
	post({ type: "command", commandId, payload })
}

/**
 * On Android the editor takes the keyboard of any screen that leaves the focus free, also while it
 * is hidden, so it may hold the focus only while it is shown.
 */
function setNativeFocus(focus: WebViewFocus): void {
	PitayaNative?.setWebViewFocus?.(EDITOR_FRAME_ID, focus).catch((error: unknown) =>
		console.error("[Pitaya Mobile] editor focus failed", error),
	)
}

/** The page answers with `readyToWrite`, so that no letter comes before it can take one. */
function focusEditor(): void {
	sendCommand(FOCUS_COMMAND)
}

function find(query: string, direction?: "next" | "prev"): Promise<WorkspaceFindResult> {
	if (noteField) return noteField.find(query, direction)
	if (!connected) return Promise.resolve({ current: 0, total: 0 })
	return requests.request<WorkspaceFindResult>((id) => post({ type: "find", id, query, direction }))
}

function attach(ref: RefObject<WorkspaceViewHandle | null>): () => void {
	viewRef = ref
	connected = false
	publisher = startWorkspaceStatePublisher((patch) => post({ type: "state", patch }))
	if (noteField || !layout.visible) setNativeFocus("blocked")
	return () => {
		if (viewRef !== ref) return
		publisher?.stop()
		publisher = null
		viewRef = null
		connected = false
		resetConnection("The workspace WebView closed")
	}
}

/**
 * Keeps a note session as the commit target. Release flushes the WebView before disposing it, and
 * tells whether that was the last session of the note and its text was handed over.
 */
function registerDocument(session: NoteDocumentSession): () => Promise<boolean> {
	const { filePath } = session
	sessions.set(filePath, [...(sessions.get(filePath) ?? []), session])
	return async () => {
		const remove = () => {
			const remaining = (sessions.get(filePath) ?? []).filter((entry) => entry !== session)
			if (remaining.length > 0) sessions.set(filePath, remaining)
			else sessions.delete(filePath)
			session.dispose()
		}
		if ((sessions.get(filePath)?.length ?? 0) > 1) {
			remove()
			return false
		}
		if (shownDocument?.filePath === filePath) shownDocument = null
		const closed: Promise<unknown> = noteField
			? noteField.close(filePath)
			: requests.request((id) => post({ type: "closeDocument", id, filePath }))
		const flushed = await closed
			.then(() => true)
			.catch(() => false)
		remove()
		return flushed && !sessions.has(filePath)
	}
}

function showDocument(note: NoteDocumentSnapshot): void {
	shownDocument = note
	if (noteField) noteField.show(note)
	else post({ type: "openDocument", document: toWorkspaceDocument(note) })
}

function setLayout(next: WorkspaceLayout): void {
	const visibilityChanged = next.visible !== layout.visible
	layout = next
	for (const listener of layoutListeners) listener()
	if (!visibilityChanged) return
	setNativeFocus(next.visible && !noteField ? "allowed" : "blocked")
	if (noteField) {
		if (!next.visible) void noteField.flush()
		return
	}
	post({ type: "showEditor", visible: next.visible })
}

function showEditor(owner: object, rect: WorkspaceRect): void {
	setLayout({ owner, rect, visible: true })
}

function hideEditor(owner: object): void {
	if (layout.owner !== owner) return
	setLayout({ owner: null, rect: layout.rect, visible: false })
}

/** Native chrome drawn over the bottom of the editor rectangle while `owner` shows the editor. */
function setChrome(owner: object, node: ReactNode): void {
	chrome = { owner, node }
	for (const listener of chromeListeners) listener()
}

function clearChrome(owner: object): void {
	if (chrome.owner !== owner) return
	chrome = { owner: null, node: null }
	for (const listener of chromeListeners) listener()
}

function setBottomInset(value: number): void {
	const next = Math.round(value)
	if (next === bottomInset) return
	bottomInset = next
	for (const listener of bottomInsetListeners) listener()
	post({ type: "bottomInset", value: next })
}

/** Writes the debounced edits to the open note session. */
function flush(): Promise<void> {
	if (noteField) return noteField.flush()
	if (!connected) return Promise.resolve()
	return requests.request<void>((id) => post({ type: "flush", id }))
}

export const workspaceChannel = {
	attach,
	attachNoteField,
	commitText,
	receive,
	pluginHost: pluginUiMirror.facade,
	registerDocument,
	showDocument,
	showEditor,
	hideEditor,
	setChrome,
	clearChrome,
	setBottomInset,
	flush,
	focusEditor,
	sendCommand,
	sendCollab,
	chooseSuggestion: (suggestion: NoteSuggestion) => noteField?.choose(suggestion),
	find,
	getShownNote: () => shownDocument?.filePath ?? null,
	getLayout: () => layout,
	subscribeLayout(listener: () => void) {
		layoutListeners.add(listener)
		return () => {
			layoutListeners.delete(listener)
		}
	},
	getWritingContext: () => writingContext,
	subscribeWritingContext(listener: () => void) {
		writingContextListeners.add(listener)
		return () => {
			writingContextListeners.delete(listener)
		}
	},
	getBottomInset: () => bottomInset,
	subscribeBottomInset(listener: () => void) {
		bottomInsetListeners.add(listener)
		return () => {
			bottomInsetListeners.delete(listener)
		}
	},
	getChrome: () => chrome,
	subscribeChrome(listener: () => void) {
		chromeListeners.add(listener)
		return () => {
			chromeListeners.delete(listener)
		}
	},
	getCommunityStyles: () => communityStyles,
	subscribeCommunityStyles(listener: () => void) {
		styleListeners.add(listener)
		return () => {
			styleListeners.delete(listener)
		}
	},
}
