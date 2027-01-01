import { useVaultStore } from "@pitaya/core"
import { VAULT_FILES } from "@pitaya/platform/utils"
import { Appearance } from "react-native"

import { createThemeLoader } from "@/features/themes/themeLoader"
import { themeStorage } from "@/features/themes/themeStorage"
import { themeStore } from "@/features/themes/themeStore"
import type { ColorScheme } from "@/theme/themeLook"
import { getSettings, subscribeSettings } from "@/platform/settingsState"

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
			void loader.open(themesDir, getSettings().appearance)
		} else if (settled && !useVaultStore.getState().loading) loader.close()
	}

	const syncSystemScheme = () =>
		themeStore.dispatch({ type: "systemSchemeChanged", scheme: readSystemScheme() })

	const unsubscribeSettings = subscribeSettings((settings, previous) => {
		if (settings.appearance !== previous.appearance) sync()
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
