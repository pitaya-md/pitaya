import { getVaultFilePath, VAULT_CONFIG_DIR } from "@/utils/paths"

import { closeStateFiles } from "./stateFile"

export {
	getLocalVaultState,
	getVaultSyncState,
	type LocalVaultState,
	type VaultSyncState,
} from "./vaultState"

export async function closeVaultStateFiles(vaultPath: string): Promise<void> {
	await closeStateFiles(getVaultFilePath(vaultPath, VAULT_CONFIG_DIR))
}
