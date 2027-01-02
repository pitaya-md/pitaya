import type { ExtensionSyncKind } from "@/features/extensions/extensionPlan"
import {
	type ExtensionSyncPluginSnapshot,
	startExtensionSync,
} from "@/features/extensions/extensionSyncRuntime"
import {
	findPlugin,
	getPlugins,
	refreshPlugins,
	subscribePlugins,
} from "@/features/plugins/pluginsStore"
import { turnPluginOff, turnPluginOn } from "@/platform/plugins"
import { getSettings, subscribeSettings } from "@/platform/settingsState"
import { useSyncStore } from "@/stores/syncStore"
import { useVaultStore } from "@/stores/vaultStore"

const SYNC_FLAGS = {
	plugins: "syncPluginMetadata",
	themes: "syncThemeMetadata",
} as const satisfies Record<ExtensionSyncKind, string>

/** A folder that cannot be read is still installed. */
function readSnapshot(): ExtensionSyncPluginSnapshot {
	const { broken, plugins, vaultPath } = getPlugins()
	return {
		plugins: [
			...plugins.map(({ isOn, manifest }) => ({
				community: true,
				enabled: isOn,
				id: manifest.id,
				version: manifest.version,
			})),
			...broken.map(({ id }) => ({ community: true, enabled: false, id, version: null })),
		],
		vaultPath,
	}
}

/** The person turned it on elsewhere, and still has to agree on this phone to what it asks for. */
async function enablePlugin(id: string): Promise<void> {
	const failure = await turnPluginOn(id, []).then(
		() => null,
		(error: unknown) => error,
	)
	await refreshPlugins()
	if (!findPlugin(id)?.isOn) throw failure ?? new Error(`${id} stays off`)
}

export function startMobileExtensionSync(): () => void {
	return startExtensionSync({
		getVaultPath: () => useVaultStore.getState().vault?.path ?? null,
		subscribeVault: (listener) =>
			useVaultStore.subscribe((state, previous) => {
				if (state.vault !== previous.vault) listener()
			}),
		isSyncEnabled: (kind) => useSyncStore.getState().syncPreferences[SYNC_FLAGS[kind]],
		isCommunityAllowed: () => getSettings().plugins.allowCommunity,
		subscribeSettings: (listener) => {
			const stopSync = useSyncStore.subscribe((state, previous) => {
				if (state.syncPreferences !== previous.syncPreferences) listener()
			})
			const stopSettings = subscribeSettings((settings, previous) => {
				if (settings.plugins !== previous.plugins) listener()
			})
			return () => {
				stopSync()
				stopSettings()
			}
		},
		getPlugins: readSnapshot,
		subscribePlugins(listener) {
			let { broken, plugins, vaultPath } = getPlugins()
			return subscribePlugins(() => {
				const now = getPlugins()
				if (
					now.plugins === plugins &&
					now.broken === broken &&
					now.vaultPath === vaultPath
				) {
					return
				}
				;({ broken, plugins, vaultPath } = now)
				listener()
			})
		},
		enablePlugin,
		disablePlugin: turnPluginOff,
	})
}
