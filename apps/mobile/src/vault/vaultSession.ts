import { getPlatform, type VaultMetadata, type VaultRegistryEntry } from "@/platform"
import { type OpenVaultOptions, useVaultStore } from "@/stores/vaultStore"
import { getVaultFilePath, VAULT_FILES } from "@/utils/paths"

import { resolveStoredVaultName } from "./vaultFiles"

export const DEFAULT_VAULT_NAME = "My Vault"

export type PickedFolder =
	| { kind: "existing"; entry: VaultRegistryEntry }
	| { kind: "new"; path: string; defaultName: string }

export function getRegistryOpenOptions(entry: VaultRegistryEntry): OpenVaultOptions {
	return { name: entry.name }
}

export async function openVaultSession(
	path: string,
	options?: OpenVaultOptions,
): Promise<VaultMetadata> {
	await useVaultStore.getState().switchVault(path, options)
	const { vault, error } = useVaultStore.getState()
	if (!vault) throw new Error(error ?? "Unable to open vault")
	return vault
}

export async function getDefaultVaultName(folderPath: string): Promise<string> {
	const vaultFile = await getPlatform()
		.fs.readFile(getVaultFilePath(folderPath, VAULT_FILES.vault))
		.catch(() => null)
	return resolveStoredVaultName(vaultFile, folderPath) || DEFAULT_VAULT_NAME
}

export async function resolvePickedFolder(folderPath: string): Promise<PickedFolder> {
	const entry = useVaultStore.getState().resolveFolderOpen(folderPath)
	if (entry) return { kind: "existing", entry }
	return { kind: "new", path: folderPath, defaultName: await getDefaultVaultName(folderPath) }
}

export function consumePendingOnboardingNote(open: (filePath: string) => void): void {
	const { pendingOnboardingNotePath, clearPendingOnboardingNotePath } = useVaultStore.getState()
	if (!pendingOnboardingNotePath) return
	clearPendingOnboardingNotePath()
	open(pendingOnboardingNotePath)
}
