import { noteCache } from "@/notes/noteCache"
import { startNoteIndex } from "@/notes/noteIndex"
import type { SyncConfig, VaultMetadata } from "@/platform"
import { useAuthStore } from "@/stores/authStore"
import { useEditorStore } from "@/stores/editorStore"
import { useRemoteVaultStore } from "@/stores/remoteVaultStore"
import { useSyncLogStore } from "@/stores/syncLogStore"
import { useSyncStore } from "@/stores/syncStore"
import { useVaultStore } from "@/stores/vaultStore"
import { getActiveTab, useWorkspaceStore, type WorkspaceState } from "@/stores/workspaceStore"
import { resolveSyncServerUrl } from "@/sync/serverConfig"
import { isPdfPath } from "@/utils/paths"

import { completeFirstRunOnboarding } from "./appStartup"

export interface SyncStartInput {
	authenticated: boolean
	authServerUrl: string | null
	syncConfig: SyncConfig
	vaultPath: string | null
	linkedVaultId: string | null
}

export function canStartSync(input: SyncStartInput): boolean {
	const serverUrl = resolveSyncServerUrl(input.syncConfig)
	return (
		input.authenticated &&
		input.authServerUrl === serverUrl &&
		input.syncConfig.enabled &&
		input.vaultPath !== null &&
		input.linkedVaultId !== null &&
		serverUrl !== ""
	)
}

function getActiveMarkdownFilePath(workspace: WorkspaceState): string | null {
	const filePath = getActiveTab(workspace)?.filePath
	return filePath && !isPdfPath(filePath) ? filePath : null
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
			workspace.tabs !== previousWorkspace.tabs ||
			workspace.activeTabId !== previousWorkspace.activeTabId
		) {
			syncActiveFile(workspace)
		}
	})
}

function startVaultSession(onVaultOpened: (vault: VaultMetadata) => void): () => void {
	let currentVault: VaultMetadata | null = null
	const followVault = (vault: VaultMetadata | null) => {
		if (vault === currentVault) return
		currentVault = vault
		if (!vault) {
			useWorkspaceStore.getState().reset()
			return
		}
		completeFirstRunOnboarding()
		onVaultOpened(vault)
	}
	followVault(useVaultStore.getState().vault)
	return useVaultStore.subscribe((state) => followVault(state.vault))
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
	]

	return () => {
		for (const unsubscribe of unsubscribes) unsubscribe()
		if (!syncActive) return
		syncActive = false
		void useSyncStore.getState().stopSync()
	}
}

export function startAppRuntime(onVaultOpened: (vault: VaultMetadata) => void): () => void {
	noteCache.start()
	const disposers = [startVaultSession(onVaultOpened), startNoteIndex(), startActiveFileTracking()]
	return () => {
		for (const dispose of disposers.reverse()) dispose()
		noteCache.stop()
	}
}
