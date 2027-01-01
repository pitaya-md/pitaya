import { useSettingsStore } from "@pitaya/settings"
import { AppState } from "react-native"

import { askCore, hasCore } from "@/platform/core"
import type { BlockedItem } from "../../../modules/pitaya-core"

const FRESH_FOR_MS = 6 * 60 * 60 * 1000
const BETWEEN_LOOKS_MS = 10 * 60 * 1000

const listeners = new Set<() => void>()
/** `null` until the ones of the last time are read. No plugin of other people starts before that. */
let blocked: BlockedItem[] | null = null
let readAt = 0

function setBlocked(next: BlockedItem[]): void {
	blocked = next
	for (const listener of listeners) listener()
}

export function getBlockedPlugins(): BlockedItem[] | null {
	return blocked
}

export function subscribeBlockedPlugins(listener: () => void): () => void {
	listeners.add(listener)
	return () => {
		listeners.delete(listener)
	}
}

/** Takes what the core kept the last time that it asked the marketplace. */
export async function followSavedBlocks(): Promise<void> {
	const saved = hasCore ? await askCore((core) => core.savedBlocks()).catch(() => null) : null
	if (saved || !blocked) setBlocked(saved ?? [])
}

async function refreshIfOld(): Promise<void> {
	const { allowCommunity } = useSettingsStore.getState().settings.plugins
	if (!hasCore || !allowCommunity || Date.now() - readAt < FRESH_FOR_MS) return
	const previous = readAt
	readAt = Date.now()
	try {
		setBlocked(await askCore((core) => core.refreshBlocks()))
	} catch (error) {
		readAt = previous
		console.warn("[Blocked plugins not read]", error)
	}
}

/** Learns what is blocked at the start and every few hours, while plugins may run. */
export function startBlockedPlugins(): () => void {
	const look = () => void refreshIfOld()
	void followSavedBlocks().then(look)
	const timer = setInterval(look, BETWEEN_LOOKS_MS)
	const appState = AppState.addEventListener("change", (state) => {
		if (state === "active") look()
	})
	const stopSettings = useSettingsStore.subscribe((state, previous) => {
		if (state.settings.plugins !== previous.settings.plugins) look()
	})
	return () => {
		clearInterval(timer)
		appState.remove()
		stopSettings()
	}
}
