import type { StepScheme } from "@/components/ui/stepScreenTypes"
import { holdStart } from "@/features/onboarding/startHold"
import type { VaultRegistryEntry } from "@/platform"
import { takeObsidianSettings } from "@/platform/imports"
import { changeSettings } from "@/platform/settingsState"
import { getRegistryOpenOptions, openVaultSession } from "@/vault/vaultSession"

/** Opens the vault after the last question, then writes the look and the Obsidian settings. */
export async function openPreparedVault(
	entry: VaultRegistryEntry,
	options: { hold?: boolean; scheme: StepScheme | null; usesObsidianSettings: boolean },
): Promise<void> {
	holdStart(true)
	try {
		if (options.usesObsidianSettings) {
			await takeObsidianSettings(entry.path).catch((error: unknown) => {
				console.warn("[Obsidian settings were not taken]", error)
			})
		}
		await openVaultSession(entry.path, getRegistryOpenOptions(entry))
		if (options.scheme && options.scheme !== "system") {
			await changeSettings({ appearance: { colorscheme: options.scheme } })
		}
	} finally {
		if (!options.hold) holdStart(false)
	}
}
