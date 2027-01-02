import { getPlatform, type VaultRegistryEntry } from "@/platform"
import { useSyncStore } from "@/stores/syncStore"
import { useVaultStore } from "@/stores/vaultStore"

export function useDownloadProgress(active: boolean): number {
	const progress = useSyncStore((state) => state.initialSyncProgress)
	const complete = useSyncStore((state) => state.initialSyncComplete)
	if (!active) return 0
	if (complete) return 1
	if (!progress || progress.total === 0) return 0
	return Math.min(1, progress.completed / progress.total)
}

export async function locateVaultFolder(entry: VaultRegistryEntry): Promise<boolean> {
	const path = await getPlatform().dialog.pickFolder({ title: `Locate ${entry.name}` })
	if (!path) return false
	const vault = getPlatform().vault
	if (vault.patchVaultRegistry) {
		await vault.patchVaultRegistry(entry.uuid, { path })
	} else {
		await vault.updateVaultRegistry(entry.uuid, path, entry.name)
	}
	await useVaultStore.getState().loadRecentVaults()
	return true
}
