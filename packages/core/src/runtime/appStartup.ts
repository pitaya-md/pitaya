import type { VaultMetadata } from "@pitaya/platform"
import { flushStateFiles } from "@pitaya/platform/vault-state"
import { noteCache } from "../noteCache"
import { useAppStore } from "../stores/appStore"
import { useEditorStore } from "../stores/editorStore"
import { useVaultStore } from "../stores/vaultStore"
import { getRegistryOpenOptions } from "./vaultSession"

export function completeFirstRunOnboarding(): void {
	const { firstRunOnboardingSeen, markFirstRunOnboardingSeen } = useAppStore.getState()
	if (firstRunOnboardingSeen !== false) return
	const { vault, recentVaults } = useVaultStore.getState()
	if (vault || recentVaults.length > 0) void markFirstRunOnboardingSeen()
}

export async function bootstrapApp(): Promise<void> {
	const app = useAppStore.getState()
	await Promise.all([
		app.loadAppInfo(),
		app.loadFirstRunOnboarding(),
		useVaultStore.getState().loadRecentVaults(),
	])
	completeFirstRunOnboarding()
}

/** Opens the vault that was open before, if it `opensByItself`. */
export async function openLastVault(
	opensByItself: (vaultPath: string) => Promise<boolean>,
): Promise<VaultMetadata | null> {
	const vaultState = useVaultStore.getState()
	if (vaultState.vault) return vaultState.vault
	const entry = vaultState.recentVaults[0]
	if (!entry || !(await opensByItself(entry.path))) return null
	await vaultState.openVault(entry.path, getRegistryOpenOptions(entry))
	const { vault, error } = useVaultStore.getState()
	if (vault) return vault
	await useVaultStore.getState().closeVault()
	throw new Error(error ?? `Unable to open ${entry.name}`)
}

export async function flushPendingWrites(): Promise<void> {
	await Promise.all([noteCache.flushAll(), useEditorStore.getState().flushActive()])
	await flushStateFiles()
}
