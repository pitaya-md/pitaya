import {
	createCoreServices,
	noteCache,
	useEditorStore,
	useTagsStore,
	useVaultStore,
	useWorkspaceStore,
} from "@pitaya/core"
import { getPlatform } from "@pitaya/platform"
import { extractFrontmatterBody } from "@pitaya/properties"

import { getBookmarks, subscribeBookmarks } from "@/features/bookmarks/bookmarksStore"
import { getBlockedPlugins, subscribeBlockedPlugins } from "@/features/marketplace/blockedPlugins"
import { createThemeSheet } from "@/features/themes/themeSheet"
import { themeStore } from "@/features/themes/themeStore"
import type { WorkspaceState } from "@/features/workspace/workspaceProtocol"
import { getSettings, subscribeSettings } from "@/platform/settingsState"

const coreServices = createCoreServices()

function memoize<T>(readDependencies: () => unknown[], compute: () => T): () => T {
	let dependencies: unknown[] | null = null
	let value: T
	return () => {
		const next = readDependencies()
		if (dependencies?.every((dependency, index) => Object.is(dependency, next[index]))) {
			return value
		}
		dependencies = next
		value = compute()
		return value
	}
}

function readActiveNote(): string | null {
	const { activeFilePath } = useEditorStore.getState()
	if (!activeFilePath || !getSettings().plugins.allowCommunity) return null
	return noteCache.getEntry(activeFilePath)?.content ?? null
}

const readers: { [Key in keyof WorkspaceState]: () => WorkspaceState[Key] } = {
	vaultPath: coreServices.getVaultPath,
	openFiles: memoize(
		() => [useWorkspaceStore.getState().panes],
		coreServices.workspace.getOpenFiles,
	),
	activeFilePath: () => useEditorStore.getState().activeFilePath,
	activeNoteBody: memoize(
		() => [readActiveNote()],
		() => {
			const text = readActiveNote()
			return text === null ? null : extractFrontmatterBody(text)
		},
	),
	bookmarks: () => getBookmarks().bookmarks,
	bookmarkedPaths: () => getBookmarks().paths,
	tags: memoize(() => [useTagsStore.getState().tags], coreServices.metadata.getAllTags),
	themeSheet: memoize(
		() => [themeStore.getState()],
		() => createThemeSheet(themeStore.getState()),
	),
	capabilities: () => getPlatform().capabilities,
	allowCommunityPlugins: () => getSettings().plugins.allowCommunity,
	blockedPlugins: getBlockedPlugins,
}

const stateKeys = Object.keys(readers) as (keyof WorkspaceState)[]

function readWorkspaceState(): WorkspaceState {
	const state = {} as Record<keyof WorkspaceState, unknown>
	for (const key of stateKeys) state[key] = readers[key]()
	return state as WorkspaceState
}

function isSameValue(left: unknown, right: unknown): boolean {
	return Object.is(left, right) || JSON.stringify(left) === JSON.stringify(right)
}

export interface WorkspaceStatePublisher {
	/** The full state; later patches are diffs against it. */
	snapshot(): WorkspaceState
	stop(): void
}

/** Sends only the keys whose value changed since the last snapshot or patch. */
export function startWorkspaceStatePublisher(
	sendPatch: (patch: Partial<WorkspaceState>) => void,
): WorkspaceStatePublisher {
	let published = readWorkspaceState()

	function publishChanges(): void {
		const next = readWorkspaceState()
		const changedKeys = stateKeys.filter((key) => !isSameValue(next[key], published[key]))
		published = next
		if (changedKeys.length === 0) return
		sendPatch(Object.fromEntries(changedKeys.map((key) => [key, next[key]])))
	}

	const unsubscribers = [
		useVaultStore.subscribe(publishChanges),
		useWorkspaceStore.subscribe(publishChanges),
		useEditorStore.subscribe(publishChanges),
		subscribeBookmarks(publishChanges),
		useTagsStore.subscribe(publishChanges),
		subscribeSettings(publishChanges),
		themeStore.subscribe(publishChanges),
		subscribeBlockedPlugins(publishChanges),
	]

	return {
		snapshot() {
			published = readWorkspaceState()
			return published
		},
		stop() {
			for (const unsubscribe of unsubscribers) unsubscribe()
		},
	}
}
