import { create } from "zustand"
import { devtools } from "zustand/middleware"
import { immer } from "zustand/middleware/immer"

import type { SyncConfig } from "@/platform"
import { resolveSyncServerUrl } from "@/sync/serverConfig"
import {
	createDefaultSyncConfig,
	readSyncConfig,
	unlinkRemoteVault,
	updateSyncConfig,
} from "@/sync/syncConfig"

import { useAccessStore } from "./accessStore"
import { useAuthStore } from "./authStore"
import { useSyncStore } from "./syncStore"

export { DEFAULT_SYNC_SERVER_URL } from "@/sync/serverConfig"
export { createDefaultSyncConfig, normalizeSyncConfig } from "@/sync/syncConfig"

export interface RemoteVaultState {
	linkedVaultId: string | null
	syncConfig: SyncConfig

	unlinkVault: (vaultPath: string) => Promise<void>
	loadLink: (vaultPath: string) => Promise<void>
	updateSyncConfigValue: <K extends keyof SyncConfig>(
		vaultPath: string,
		key: K,
		value: SyncConfig[K],
	) => Promise<void>
	setSyncEnabled: (vaultPath: string, enabled: boolean) => Promise<void>
}

export const useRemoteVaultStore = create<RemoteVaultState>()(
	devtools(
		immer((set, get) => ({
			linkedVaultId: null,
			syncConfig: createDefaultSyncConfig(),

			unlinkVault: async (vaultPath) => {
				await useSyncStore.getState().stopSync({ unlinked: vaultPath })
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
				}
				await get().updateSyncConfigValue(vaultPath, "enabled", enabled)
			},
		})),
		{ name: "remoteVaultStore" },
	),
)
