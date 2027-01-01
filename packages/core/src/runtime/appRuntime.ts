import type { SyncConfig, VaultMetadata } from "@pitaya/platform"
import { startCollabRuntime } from "../collab/collabRuntime"
import { noteMetadataIndex } from "../indexing/noteMetadataIndex"
import { noteCache } from "../noteCache"
import { useAuthStore } from "../stores/authStore"
import { useEditorStore } from "../stores/editorStore"
import { useRemoteVaultStore } from "../stores/remoteVaultStore"
import { useSubscriptionStore } from "../stores/subscriptionStore"
import { useSyncLogStore } from "../stores/syncLogStore"
import { useSyncStore } from "../stores/syncStore"
import { useTagsStore } from "../stores/tagsStore"
import { useUIStore } from "../stores/uiStore"
import { useVaultStore } from "../stores/vaultStore"
import { inferFileTabKind, useWorkspaceStore, type WorkspaceState } from "../stores/workspaceStore"
import { requiresCloudEntitlement, resolveSyncServerUrl } from "../sync/serverConfig"
import { completeFirstRunOnboarding } from "./appStartup"
import { startCommentsRuntime } from "./commentsRuntime"
import { startDatabaseRuntime } from "./databaseRuntime"
import { startTasksRuntime } from "./tasksRuntime"

export interface AppRuntimeOptions {
	persistWorkspace?: boolean
	trackActiveFile?: boolean
	onVaultOpened?: (vault: VaultMetadata) => void
	onWorkspaceRestored?: (vault: VaultMetadata) => void
	onWorkspacePersistError?: (error: unknown, vaultPath: string) => void
}

export interface SyncStartInput {
	authenticated: boolean
	authServerUrl: string | null
	syncConfig: SyncConfig
	vaultPath: string | null
	linkedVaultId: string | null
	subscriptionBlocked: boolean
}

const WORKSPACE_PERSIST_DELAY_MS = 500

export function canStartSync(input: SyncStartInput): boolean {
	const serverUrl = resolveSyncServerUrl(input.syncConfig)
	const cloudSubscriptionBlocked =
		requiresCloudEntitlement(input.syncConfig) && input.subscriptionBlocked
	return (
		input.authenticated &&
		input.authServerUrl === serverUrl &&
		input.syncConfig.enabled &&
		input.vaultPath !== null &&
		input.linkedVaultId !== null &&
		serverUrl !== "" &&
		!cloudSubscriptionBlocked
	)
}

function startWorkspacePersistence(
	vaultPath: string,
	onError: AppRuntimeOptions["onWorkspacePersistError"],
): () => void {
	let persistTimer: ReturnType<typeof setTimeout> | null = null
	const persist = () => {
		persistTimer = null
		useWorkspaceStore
			.getState()
			.persistWorkspace(vaultPath)
			.catch((error) => onError?.(error, vaultPath))
	}
	const schedulePersist = () => {
		if (persistTimer) clearTimeout(persistTimer)
		persistTimer = setTimeout(persist, WORKSPACE_PERSIST_DELAY_MS)
	}
	const unsubscribeWorkspace = useWorkspaceStore.subscribe((state, previousState) => {
		if (
			state.panes !== previousState.panes ||
			state.splitTree !== previousState.splitTree ||
			state.activePaneId !== previousState.activePaneId
		) {
			schedulePersist()
		}
	})
	const unsubscribeUI = useUIStore.subscribe((state, previousState) => {
		if (
			state.leftSidebarCollapsed !== previousState.leftSidebarCollapsed ||
			state.leftSidebarWidth !== previousState.leftSidebarWidth ||
			state.rightSidebarCollapsed !== previousState.rightSidebarCollapsed ||
			state.rightSidebarPanel !== previousState.rightSidebarPanel ||
			state.quickFinderPreview !== previousState.quickFinderPreview ||
			state.recentCommandIds !== previousState.recentCommandIds
		) {
			schedulePersist()
		}
	})
	schedulePersist()
	return () => {
		unsubscribeWorkspace()
		unsubscribeUI()
		if (!persistTimer) return
		clearTimeout(persistTimer)
		persist()
	}
}

function getActiveMarkdownFilePath(workspace: WorkspaceState): string | null {
	const pane = workspace.panes[workspace.activePaneId]
	const tab = pane?.tabs.find((candidate) => candidate.id === pane.activeTabId)
	if (tab?.tabType !== "file") return null
	return (tab.fileKind ?? inferFileTabKind(tab.filePath)) === "markdown" ? tab.filePath : null
}

function startActiveFileTracking(): () => void {
	const syncActiveFile = (workspace: WorkspaceState) => {
		const filePath = getActiveMarkdownFilePath(workspace)
		const editor = useEditorStore.getState()
		if (editor.activeFilePath !== filePath) editor.setActiveFile(filePath)
	}
	syncActiveFile(useWorkspaceStore.getState())
	return useWorkspaceStore.subscribe((workspace, previousWorkspace) => {
		if (
			workspace.panes !== previousWorkspace.panes ||
			workspace.activePaneId !== previousWorkspace.activePaneId
		) {
			syncActiveFile(workspace)
		}
	})
}

function startVaultSession(options: AppRuntimeOptions): () => void {
	let currentVault: VaultMetadata | null = useVaultStore.getState().vault
	let stopWorkspacePersistence: (() => void) | null = null
	let active = true

	const openVaultSession = (vault: VaultMetadata) => {
		void useTagsStore.getState().loadTagColors(vault.path)
		completeFirstRunOnboarding()
		options.onVaultOpened?.(vault)
		if (options.persistWorkspace === false) return
		void useWorkspaceStore
			.getState()
			.loadWorkspace(vault.path)
			.finally(() => {
				if (!active || currentVault !== vault) return
				stopWorkspacePersistence = startWorkspacePersistence(
					vault.path,
					options.onWorkspacePersistError,
				)
				options.onWorkspaceRestored?.(vault)
			})
	}

	if (currentVault) openVaultSession(currentVault)
	const unsubscribe = useVaultStore.subscribe((state) => {
		if (state.vault === currentVault) return
		currentVault = state.vault
		stopWorkspacePersistence?.()
		stopWorkspacePersistence = null
		if (state.vault) {
			openVaultSession(state.vault)
			return
		}
		useWorkspaceStore.getState().reset()
		noteMetadataIndex.reset()
	})

	return () => {
		active = false
		unsubscribe()
		stopWorkspacePersistence?.()
	}
}

export function startSyncLifecycle(): () => void {
	let syncActive = false
	let linkedVaultPath: string | null = null
	let checkedSyncConfig: SyncConfig | null = null

	const evaluate = () => {
		const vault = useVaultStore.getState().vault
		const vaultPath = vault?.path ?? ""
		if (vaultPath !== linkedVaultPath) {
			linkedVaultPath = vaultPath
			void useRemoteVaultStore.getState().loadLink(vaultPath)
		}

		const { syncConfig, linkedVaultId } = useRemoteVaultStore.getState()
		const serverUrl = resolveSyncServerUrl(syncConfig)
		if (syncConfig !== checkedSyncConfig) {
			checkedSyncConfig = syncConfig
			if (serverUrl) void useAuthStore.getState().checkAuth(serverUrl)
		}

		const auth = useAuthStore.getState()
		const shouldSync = canStartSync({
			authenticated: auth.authenticated,
			authServerUrl: auth.serverUrl,
			syncConfig,
			vaultPath: vault?.path ?? null,
			linkedVaultId,
			subscriptionBlocked: useSubscriptionStore.getState().block !== null,
		})

		if (shouldSync && !syncActive && vault && linkedVaultId) {
			syncActive = true
			useSyncLogStore.getState().log("info", "Sync lifecycle: starting sync", {
				serverUrl,
				vaultId: linkedVaultId,
			})
			void useSyncStore.getState().startSync(linkedVaultId, vault.path, serverUrl)
		} else if (!shouldSync && syncActive) {
			syncActive = false
			useSyncLogStore.getState().log("info", "Sync lifecycle: stopping sync")
			void useSyncStore.getState().stopSync()
		}
	}

	evaluate()
	const unsubscribes = [
		useVaultStore.subscribe((state, previousState) => {
			if (state.vault !== previousState.vault) evaluate()
		}),
		useAuthStore.subscribe(evaluate),
		useRemoteVaultStore.subscribe(evaluate),
		useSubscriptionStore.subscribe(evaluate),
	]

	return () => {
		for (const unsubscribe of unsubscribes) unsubscribe()
		if (!syncActive) return
		syncActive = false
		void useSyncStore.getState().stopSync()
	}
}

export function startAppRuntime(options: AppRuntimeOptions = {}): () => void {
	noteCache.start()
	const disposers = [
		startVaultSession(options),
		startCollabRuntime(),
		startDatabaseRuntime(),
		startCommentsRuntime(),
		startTasksRuntime(),
	]
	if (options.trackActiveFile !== false) disposers.push(startActiveFileTracking())
	return () => {
		for (const dispose of disposers.reverse()) dispose()
		noteCache.stop()
	}
}
