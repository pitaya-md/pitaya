import { useSyncStore, useVaultStore } from "@pitaya/core"
import { selectPluginSyncSnapshot, usePluginStore } from "@pitaya/plugin-host-core"
import { useSettingsStore } from "@pitaya/settings"

import { mobilePluginHost } from "@/bootstrap/pluginHost"
import type { ExtensionSyncKind } from "@/features/extensions/extensionPlan"
import { startExtensionSync } from "@/features/extensions/extensionSyncRuntime"

const SYNC_FLAGS = {
	plugins: "syncPluginMetadata",
	themes: "syncThemeMetadata",
} as const satisfies Record<ExtensionSyncKind, string>

export function startMobileExtensionSync(): () => void {
	return startExtensionSync({
		getVaultPath: () => useVaultStore.getState().vault?.path ?? null,
		subscribeVault: (listener) =>
			useVaultStore.subscribe((state, previous) => {
				if (state.vault !== previous.vault) listener()
			}),
		isSyncEnabled: (kind) => useSyncStore.getState().syncPreferences[SYNC_FLAGS[kind]],
		isCommunityAllowed: () => useSettingsStore.getState().settings.plugins.allowCommunity,
		subscribeSettings: (listener) => {
			const stopSync = useSyncStore.subscribe((state, previous) => {
				if (state.syncPreferences !== previous.syncPreferences) listener()
			})
			const stopSettings = useSettingsStore.subscribe((state, previous) => {
				if (state.settings.plugins !== previous.settings.plugins) listener()
			})
			return () => {
				stopSync()
				stopSettings()
			}
		},
		getPlugins: () => selectPluginSyncSnapshot(usePluginStore.getState()),
		subscribePlugins: (listener) =>
			usePluginStore.subscribe((state, previous) => {
				if (
					state.plugins !== previous.plugins ||
					state.loadErrors !== previous.loadErrors ||
					state.loadedVaultPath !== previous.loadedVaultPath
				) {
					listener()
				}
			}),
		enablePlugin: (pluginId) => mobilePluginHost.enablePlugin(pluginId),
		disablePlugin: (pluginId) => mobilePluginHost.disablePlugin(pluginId),
		saveEnabledPlugins: () => mobilePluginHost.saveEnabledPlugins(),
	})
}
