import {
	getPlatform,
	type SyncConfig,
	type SyncPreferences,
	type VaultRegistryEntry,
} from "@pitaya/platform"
import { normalizeSyncPreferences } from "@pitaya/platform/sync-rules"
import { useRemoteVaultStore } from "../stores/remoteVaultStore"
import { writeSyncPreferences } from "../stores/syncStore"
import { useVaultStore } from "../stores/vaultStore"
import { syncServerConfig } from "../sync/serverConfig"
import { readSyncConfig, unlinkRemoteVault, updateSyncConfig } from "../sync/syncConfig"

export type VaultListStatus = "synced" | "paused" | "local" | "missing"

export interface VaultListItem {
	entry: VaultRegistryEntry
	status: VaultListStatus
	remoteVaultId: string | null
	syncConfig: SyncConfig | null
}

export interface RegisterVaultFolderOptions {
	name: string
	syncPreferences?: SyncPreferences
}

export function resolveVaultListStatus(
	exists: boolean,
	config: SyncConfig | null,
): VaultListStatus {
	if (!exists) return "missing"
	if (!config?.remoteVaultId) return "local"
	return config.enabled ? "synced" : "paused"
}

export async function loadVaultListItems(
	entries: readonly VaultRegistryEntry[],
): Promise<VaultListItem[]> {
	const vault = getPlatform().vault
	return await Promise.all(
		entries.map(async (entry) => {
			const exists = vault.pathExists ? await vault.pathExists(entry.path).catch(() => false) : true
			const syncConfig = exists ? await readSyncConfig(entry.path).catch(() => null) : null
			return {
				entry,
				status: resolveVaultListStatus(exists, syncConfig),
				remoteVaultId: syncConfig?.remoteVaultId ?? null,
				syncConfig,
			}
		}),
	)
}

export async function getDefaultVaultLocation(): Promise<string | null> {
	return (await getPlatform().vault.getDefaultVaultLocation?.()) ?? null
}

export async function createVaultFolder(parentPath: string | null, name: string): Promise<string> {
	const vault = getPlatform().vault
	if (!vault.createVaultFolder) throw new Error("Creating vault folders is not supported here.")
	return await vault.createVaultFolder(parentPath, name)
}

export async function registerVaultFolder(
	folderPath: string,
	{ name, syncPreferences }: RegisterVaultFolderOptions,
): Promise<VaultRegistryEntry> {
	const vaultName = name.trim()
	if (!vaultName) throw new Error("Vault name cannot be empty.")
	const platform = getPlatform()
	const metadata = await platform.vault.getVaultMetadata(folderPath)
	await platform.vault.updateVaultRegistry(metadata.uuid, metadata.path, vaultName)
	if (syncPreferences) {
		await writeSyncPreferences(metadata.path, normalizeSyncPreferences(syncPreferences))
	}
	await useVaultStore.getState().loadRecentVaults()
	const entry = useVaultStore.getState().recentVaults.find((item) => item.uuid === metadata.uuid)
	return (
		entry ?? {
			uuid: metadata.uuid,
			path: metadata.path,
			name: vaultName,
			lastOpened: Date.now(),
		}
	)
}

export async function linkVaultFolder(
	folderPath: string,
	remoteVaultId: string,
	serverUrl: string,
): Promise<void> {
	const server = syncServerConfig(serverUrl)
	await updateSyncConfig(folderPath, { ...server, enabled: true, remoteVaultId })
	if (useVaultStore.getState().vault?.path === folderPath) {
		await useRemoteVaultStore.getState().loadLink(folderPath)
	}
}

export async function unlinkVaultFolder(folderPath: string): Promise<void> {
	if (useVaultStore.getState().vault?.path === folderPath) {
		await useRemoteVaultStore.getState().unlinkVault(folderPath)
		return
	}
	await unlinkRemoteVault(folderPath)
}
