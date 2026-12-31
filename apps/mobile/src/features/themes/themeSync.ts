import { useVaultStore } from "@pitaya/core"
import { VAULT_FILES } from "@pitaya/platform/utils"
import { useSettingsStore } from "@pitaya/settings"
import { Appearance } from "react-native"

import { createThemeLoader } from "@/features/themes/communityThemes"
import type { ColorScheme } from "@/features/themes/themeModel"
import { themeStorage } from "@/features/themes/themeStorage"
import { themeStore } from "@/features/themes/themeStore"

export interface MobileThemeSync {
	/** Startup is over: with no vault open, no community theme can apply. */
	settle(): void
	stop(): void
}

const loader = createThemeLoader(themeStore)

export const reloadCommunityThemes = loader.reload

export function getCommunityThemesDir(): string | null {
	const vaultPath = useVaultStore.getState().vault?.path
	return vaultPath ? `${vaultPath}/${VAULT_FILES.themes}` : null
}

function readSystemScheme(): ColorScheme {
	return Appearance.getColorScheme() === "dark" ? "dark" : "light"
}

export function restoreMobileTheme(): void {
	themeStore.restore(themeStorage, readSystemScheme())
}

export function startMobileThemeSync(): MobileThemeSync {
	let settled = false

	function sync(): void {
		const themesDir = getCommunityThemesDir()
		if (themesDir) {
			const { theme, colorscheme } = useSettingsStore.getState().settings.appearance
			void loader.open(themesDir, { family: theme, colorscheme })
		} else if (settled && !useVaultStore.getState().loading) loader.close()
	}

	const syncSystemScheme = () =>
		themeStore.dispatch({ type: "systemSchemeChanged", scheme: readSystemScheme() })

	const unsubscribeSettings = useSettingsStore.subscribe((state, previous) => {
		if (state.settings.appearance !== previous.settings.appearance) sync()
	})
	const unsubscribeVault = useVaultStore.subscribe((state, previous) => {
		if (state.vault?.path !== previous.vault?.path || state.loading !== previous.loading) sync()
	})
	const appearance = Appearance.addChangeListener(syncSystemScheme)
	syncSystemScheme()
	sync()

	return {
		settle() {
			settled = true
			sync()
		},
		stop() {
			unsubscribeSettings()
			unsubscribeVault()
			appearance.remove()
		},
	}
}
