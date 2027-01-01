import { useSyncExternalStore } from "react"

import type { ExtensionSyncKind } from "@/features/extensions/extensionPlan"

export interface ExtensionSyncStatus {
	state: "idle" | "syncing"
	inSync: number
	unavailable: string[]
	awaitingApproval: string[]
	communityOff: string[]
	failed: string[]
}

type ExtensionSyncState = Record<ExtensionSyncKind, ExtensionSyncStatus>

const EMPTY: ExtensionSyncStatus = {
	state: "idle",
	inSync: 0,
	unavailable: [],
	awaitingApproval: [],
	communityOff: [],
	failed: [],
}

const listeners = new Set<() => void>()
let state: ExtensionSyncState = { plugins: EMPTY, themes: EMPTY }

function publish(next: ExtensionSyncState): void {
	state = next
	for (const listener of listeners) listener()
}

function subscribe(listener: () => void): () => void {
	listeners.add(listener)
	return () => {
		listeners.delete(listener)
	}
}

const getState = () => state

export function useExtensionSync(): ExtensionSyncState {
	return useSyncExternalStore(subscribe, getState, getState)
}

export function setExtensionSyncStatus(
	kind: ExtensionSyncKind,
	patch: Partial<ExtensionSyncStatus>,
): void {
	publish({ ...state, [kind]: { ...state[kind], ...patch } })
}

export function resetExtensionSyncStatus(): void {
	publish({ plugins: EMPTY, themes: EMPTY })
}

export function formatExtensionSyncStatus(
	kind: ExtensionSyncKind,
	status: ExtensionSyncStatus,
): string {
	if (status.state === "syncing") return kind === "plugins" ? "Syncing plugins…" : "Syncing themes…"
	const noun = kind === "plugins" ? "plugin" : "theme"
	const parts = [`${status.inSync} ${status.inSync === 1 ? noun : `${noun}s`} in sync`]
	if (status.awaitingApproval.length > 0) {
		parts.push(`${status.awaitingApproval.length} waiting for approval`)
	}
	if (status.unavailable.length > 0) {
		parts.push(`${status.unavailable.length} not available here`)
	}
	if (status.communityOff.length > 0) {
		parts.push(`${status.communityOff.length} wait until you allow plugins from other people`)
	}
	if (status.failed.length > 0) parts.push(`${status.failed.length} failed, will retry`)
	return parts.join(" · ")
}

export function needsExtensionSyncReview(status: ExtensionSyncStatus): boolean {
	return (
		status.awaitingApproval.length > 0 ||
		status.unavailable.length > 0 ||
		status.communityOff.length > 0 ||
		status.failed.length > 0
	)
}
