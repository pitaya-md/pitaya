import { getVaultFilePath, VAULT_CONFIG_DIR } from "@pitaya/platform/utils"
import { closeStateFiles } from "@pitaya/platform/vault-state"

export {
	getLocalVaultState,
	getVaultSyncState,
	type LocalVaultState,
	type VaultSyncState,
} from "@pitaya/platform/vault-state"

export async function closeVaultStateFiles(vaultPath: string): Promise<void> {
	await closeStateFiles(getVaultFilePath(vaultPath, VAULT_CONFIG_DIR))
}
