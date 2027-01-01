import { createCoreServices, openPluginMarkdownTab } from "@pitaya/core"
import { getPlatform } from "@pitaya/platform"
import { createPluginUiMirror } from "@pitaya/plugin-host-core"
import type { RefObject } from "react"

import { openMobileNote } from "@/bootstrap/appCommands"
import { setBookmark, toggleBookmark } from "@/features/bookmarks/bookmarksStore"
import { noteEditors } from "@/features/editor/noteEditors"
import { openPluginView } from "@/features/plugins/openPluginView"
import {
	answerWorkspaceRequest,
	createWorkspaceRequests,
	isForwardedPlatformMethod,
	type WorkspaceInboundMessage,
	type WorkspaceOutboundMessage,
	type WorkspaceServiceCall,
	type WorkspaceViewHandle,
} from "@/features/workspace/workspaceProtocol"
import {
	startWorkspaceStatePublisher,
	type WorkspaceStatePublisher,
} from "@/features/workspace/workspaceState"
import { PitayaNative } from "../../../modules/pitaya-native"

/** Names the frame around the page, for the native side to find. */
export const WORKSPACE_FRAME_ID = "workspace-plugins"

const coreServices = createCoreServices()
const requests = createWorkspaceRequests()
const watchers = new Map<number, () => void>()
const styleListeners = new Set<() => void>()

let viewRef: RefObject<WorkspaceViewHandle | null> | null = null
let publisher: WorkspaceStatePublisher | null = null
let connected = false
let queue: WorkspaceInboundMessage[] = []
let communityStyles = ""

const pluginUiMirror = createPluginUiMirror({
	send: (message) => post({ type: "plugin", message }),
	getVaultPath: coreServices.getVaultPath,
})

function post(message: WorkspaceInboundMessage): void {
	const handle = viewRef?.current
	if (connected && handle) handle.receive(message)
	else if (message.type === "plugin") queue.push(message)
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

function handleReady(): void {
	if (connected) resetConnection("The workspace WebView reloaded")
	connected = true
	const handle = viewRef?.current
	if (!handle || !publisher) return
	handle.receive({ type: "state", patch: publisher.snapshot() })
	const queued = queue
	queue = []
	for (const message of queued) handle.receive(message)
}

/** A plugin finds in the files what the person typed a moment ago. */
async function callPlatform(domain: string, method: string, args: unknown[]): Promise<unknown> {
	if (!isForwardedPlatformMethod(domain, method)) {
		throw new Error(`platform.${domain}.${method} is not available to the workspace WebView`)
	}
	if (domain === "fs") await noteEditors.flush()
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
		case "insertText":
			noteEditors.run(call.replaces ? "mobile.replace-selection" : "mobile.insert-text", call.text)
			return null
	}
}

async function receive(message: WorkspaceOutboundMessage): Promise<void> {
	switch (message.type) {
		case "ready":
			handleReady()
			return
		case "plugin":
			pluginUiMirror.receive(message.message)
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
		case "communityStyles":
			setCommunityStyles(message.css)
			return
		case "reply":
			requests.settle(message)
	}
}

function attach(ref: RefObject<WorkspaceViewHandle | null>): () => void {
	viewRef = ref
	connected = false
	publisher = startWorkspaceStatePublisher((patch) => post({ type: "state", patch }))
	// On Android the page would take the keyboard of any screen that leaves the focus free.
	PitayaNative?.keepFocusOut?.(WORKSPACE_FRAME_ID).catch((error: unknown) =>
		console.error("[Pitaya Mobile] the focus of the plugins stays free", error),
	)
	return () => {
		if (viewRef !== ref) return
		publisher?.stop()
		publisher = null
		viewRef = null
		connected = false
		resetConnection("The workspace WebView closed")
	}
}

export const workspaceChannel = {
	attach,
	receive,
	pluginHost: pluginUiMirror.facade,
	getCommunityStyles: () => communityStyles,
	subscribeCommunityStyles(listener: () => void) {
		styleListeners.add(listener)
		return () => {
			styleListeners.delete(listener)
		}
	},
}
