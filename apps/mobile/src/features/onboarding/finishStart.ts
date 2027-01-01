import type { VaultRegistryEntry } from "@pitaya/platform"
import { router } from "expo-router"

import { openSettings } from "@/features/navigation/routes"
import { openPreparedVault } from "@/features/onboarding/openPreparedVault"
import { finishLocalVault } from "@/features/vault/addVaultActions"
import type { AddVaultContextValue } from "@/features/vault/addVaultContext"
import { showVaultError } from "@/features/vault/vaultErrors"

export function usesObsidianSettings(flow: AddVaultContextValue): boolean {
	return flow.contents?.isObsidian === true && flow.usesObsidian
}

/** Opens the vault after the last question, the same way the desktop does. */
export async function openFinishedVault(
	flow: AddVaultContextValue,
	options: { signedIn: boolean },
): Promise<VaultRegistryEntry | null> {
	try {
		const entry = flow.state.entry ?? (await finishLocalVault(flow.state, flow.patch))
		if (!entry) return null
		await openPreparedVault(entry, {
			scheme: flow.isFirst && !usesObsidianSettings(flow) ? flow.scheme : null,
			usesObsidianSettings: usesObsidianSettings(flow),
		})
		if (flow.base === "/add-vault" && router.canGoBack()) router.back()
		if (flow.state.mode === "sync" && !options.signedIn) openSettings("sync")
		return entry
	} catch (error) {
		showVaultError("Couldn't open the vault", error)
		return null
	}
}
