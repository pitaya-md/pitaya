import { useHotkeysStore } from "@pitaya/commands/hotkeys"
import {
	createCoreServices,
	type EditorMode,
	useAccessStore,
	useEditorStore,
	useSyncStore,
	useTagsStore,
	useVaultStore,
	useWorkspaceStore,
} from "@pitaya/core"
import { createEditorConfig } from "@pitaya/editor/editor-config"
import { getPlatform } from "@pitaya/platform"

import { getBookmarks, subscribeBookmarks } from "@/features/bookmarks/bookmarksStore"
import type { MobileEditorConfig } from "@/features/editor/editorContract"
import { getBlockedPlugins, subscribeBlockedPlugins } from "@/features/marketplace/blockedPlugins"
import { canEditNote } from "@/features/note/noteAccess"
import { createThemeSheet } from "@/features/themes/themeSheet"
import { themeStore } from "@/features/themes/themeStore"
import type { WorkspaceState } from "@/features/workspace/workspaceProtocol"
import type { AppSettings } from "@/platform/settings"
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

function createMobileEditorConfig(
	settings: AppSettings,
	mode: EditorMode,
	canEdit: boolean,
): MobileEditorConfig {
	return {
		...createEditorConfig({
			appearance: { ...settings.appearance, workspaceMode: "full" },
			editor: settings.editor,
		}),
		livePreview: mode !== "source",
		readOnly: mode === "reading" || !canEdit,
		slashCommands: settings.editor.slashCommands,
	}
}

const canEditActiveNote = () => canEditNote(useEditorStore.getState().activeFilePath)

const readers: { [Key in keyof WorkspaceState]: () => WorkspaceState[Key] } = {
	vaultPath: coreServices.getVaultPath,
	openFiles: memoize(
		() => [useWorkspaceStore.getState().panes],
		coreServices.workspace.getOpenFiles,
	),
	activeFilePath: () => useEditorStore.getState().activeFilePath,
	bookmarks: () => getBookmarks().bookmarks,
	bookmarkedPaths: () => getBookmarks().paths,
	tags: memoize(() => [useTagsStore.getState().tags], coreServices.metadata.getAllTags),
	editorConfig: memoize(
		() => [
			getSettings().editor,
			getSettings().appearance.editorFontSize,
			useEditorStore.getState().mode,
			canEditActiveNote(),
		],
		() =>
			createMobileEditorConfig(getSettings(), useEditorStore.getState().mode, canEditActiveNote()),
	),
	themeSheet: memoize(
		() => [themeStore.getState()],
		() => createThemeSheet(themeStore.getState()),
	),
	hotkeyOverrides: () => useHotkeysStore.getState().overrides,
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
		useAccessStore.subscribe(publishChanges),
		useSyncStore.subscribe(publishChanges),
		subscribeBookmarks(publishChanges),
		useTagsStore.subscribe(publishChanges),
		subscribeSettings(publishChanges),
		useHotkeysStore.subscribe(publishChanges),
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
