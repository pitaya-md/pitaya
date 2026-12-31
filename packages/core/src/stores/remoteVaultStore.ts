import type { SyncConfig } from "@pitaya/platform"
import { create } from "zustand"
import { devtools } from "zustand/middleware"
import { immer } from "zustand/middleware/immer"
import {
	normalizeServerUrl,
	requiresCloudEntitlement,
	resolveSyncServerUrl,
} from "../sync/serverConfig"
import {
	createDefaultSyncConfig,
	linkRemoteVault,
	readSyncConfig,
	unlinkRemoteVault,
	updateSyncConfig,
} from "../sync/syncConfig"
import { useAccessStore } from "./accessStore"
import { useAuthStore } from "./authStore"
import { useSubscriptionStore } from "./subscriptionStore"
import { useSyncStore } from "./syncStore"

export { DEFAULT_SYNC_SERVER_URL } from "../sync/serverConfig"
export { createDefaultSyncConfig, normalizeSyncConfig } from "../sync/syncConfig"

export interface RemoteVaultState {
	linkedVaultId: string | null
	syncConfig: SyncConfig

	linkVault: (vaultPath: string, remoteVaultId: string) => Promise<void>
	unlinkVault: (vaultPath: string) => Promise<void>
	loadLink: (vaultPath: string) => Promise<void>
	updateSyncConfigValue: <K extends keyof SyncConfig>(
		vaultPath: string,
		key: K,
		value: SyncConfig[K],
	) => Promise<void>
	setSyncEnabled: (vaultPath: string, enabled: boolean) => Promise<void>
	setSelfHosted: (vaultPath: string, selfHosted: boolean) => Promise<void>
	saveServerUrl: (vaultPath: string, serverUrl: string) => Promise<void>
}

async function ensureRemoteMutationAllowed(config: SyncConfig): Promise<void> {
	if (!requiresCloudEntitlement(config)) return
	await useSubscriptionStore.getState().ensureCloudEntitlement(resolveSyncServerUrl(config))
}

export const useRemoteVaultStore = create<RemoteVaultState>()(
	devtools(
		immer((set, get) => ({
			linkedVaultId: null,
			syncConfig: createDefaultSyncConfig(),

			linkVault: async (vaultPath, remoteVaultId) => {
				await ensureRemoteMutationAllowed(get().syncConfig)
				await linkRemoteVault(vaultPath, remoteVaultId)
				set((state) => {
					state.linkedVaultId = remoteVaultId
					state.syncConfig.remoteVaultId = remoteVaultId
				})
			},

			unlinkVault: async (vaultPath) => {
				await useSyncStore.getState().stopSync({ isUnlinked: true })
				await unlinkRemoteVault(vaultPath)
				useAccessStore.getState().resetAccess()
				set((state) => {
					state.linkedVaultId = null
					state.syncConfig.remoteVaultId = null
				})
			},

			loadLink: async (vaultPath) => {
				if (!vaultPath) {
					set((state) => {
						state.linkedVaultId = null
						state.syncConfig = createDefaultSyncConfig()
					})
					return
				}
				try {
					const config = await readSyncConfig(vaultPath)
					set((state) => {
						state.syncConfig = config
						state.linkedVaultId = config.remoteVaultId
					})
				} catch {
					const config = createDefaultSyncConfig()
					set((state) => {
						state.syncConfig = config
						state.linkedVaultId = null
					})
				}
			},

			updateSyncConfigValue: async (vaultPath, key, value) => {
				await updateSyncConfig(vaultPath, { [key]: value })
				set((state) => {
					;(state.syncConfig as Record<string, unknown>)[key] = value
					if (key === "remoteVaultId") {
						state.linkedVaultId = value as string | null
					}
				})
			},

			setSyncEnabled: async (vaultPath, enabled) => {
				if (enabled) {
					const syncConfig = get().syncConfig
					const user = await useAuthStore.getState().checkAuth(resolveSyncServerUrl(syncConfig))
					if (!user) {
						throw new Error("Sign in before enabling sync")
					}
					await ensureRemoteMutationAllowed(syncConfig)
				}
				await get().updateSyncConfigValue(vaultPath, "enabled", enabled)
			},

			setSelfHosted: async (vaultPath, selfHosted) => {
				await get().updateSyncConfigValue(vaultPath, "selfHosted", selfHosted)
			},

			saveServerUrl: async (vaultPath, serverUrl) => {
				await get().updateSyncConfigValue(vaultPath, "serverUrl", normalizeServerUrl(serverUrl))
			},
		})),
		{ name: "remoteVaultStore" },
	),
)
