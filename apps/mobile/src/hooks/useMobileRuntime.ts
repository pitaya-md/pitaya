import { commandRegistry } from "@pitaya/commands"
import { useHotkeysStore } from "@pitaya/commands/hotkeys"
import {
	bootstrapApp,
	flushPendingWrites,
	getErrorMessage,
	openLastVault,
	startAppRuntime,
	startSyncLifecycle,
	useVaultStore,
} from "@pitaya/core"
import { useEffect, useState } from "react"
import { AppState } from "react-native"

import { startAccount } from "@/features/account/account"
import { startAccountServerSync } from "@/features/account/accountServer"
import { startBookmarks } from "@/features/bookmarks/bookmarksStore"
import { refreshSharedItems } from "@/features/capture/sharedItems"
import { startComments } from "@/features/comments/startComments"
import { startMobileExtensionSync } from "@/features/extensions/extensionSync"
import { startBlockedPlugins } from "@/features/marketplace/blockedPlugins"
import { startInstallationCleanUp } from "@/features/marketplace/marketplaceStore"
import { loadRecentSearches } from "@/features/search/recentSearches"
import { startPlugins } from "@/features/plugins/startPlugins"
import { startSettings } from "@/features/settings/startSettings"
import { startSyncAlerts } from "@/features/sync/syncAlerts"
import { startMobileThemeSync } from "@/features/themes/themeSync"
import { startTaskReminders } from "@/features/today/taskReminders"
import { startDatabases } from "@/features/database/startDatabases"
import { startTasks } from "@/features/today/tasksStore"
import { startExternalVaultRefresh } from "@/features/vault/externalVaultRefresh"
import { cleanErrorMessage } from "@/features/vault/vaultErrors"
import { savePlugins } from "@/platform/plugins"
import { readVaultSettings } from "@/platform/settings"
import { getMobileVaultAccess } from "@/platform/vaultAccess"
import { noteEditors } from "@/features/editor/noteEditors"

export interface MobileRuntimeState {
	ready: boolean
	startupError: string | null
}

let startupError: string | null = null

export function getStartupError(): string | null {
	return startupError
}

async function describeStartupError(error: unknown): Promise<string | null> {
	const lastVault = useVaultStore.getState().recentVaults[0]
	if (lastVault && (await getMobileVaultAccess(lastVault.path)) === "needsAccess") return null
	return cleanErrorMessage(getErrorMessage(error))
}

/** A vault whose settings cannot be read opens, and says itself what is wrong. */
async function opensByItself(vaultPath: string): Promise<boolean> {
	const settings = await readVaultSettings(vaultPath).catch(() => null)
	return settings?.general.autoOpenLastVault ?? true
}

function startHotkeys(): () => void {
	const sync = () => useHotkeysStore.getState().syncCommands(commandRegistry.getAll())
	sync()
	return commandRegistry.subscribe(sync)
}

export function useMobileRuntime(): MobileRuntimeState {
	const [state, setState] = useState<MobileRuntimeState>({ ready: false, startupError: null })

	useEffect(() => {
		let canceled = false
		const stopAppRuntime = startAppRuntime({
			persistWorkspace: false,
			onVaultOpened: (vault) => {
				void useHotkeysStore.getState().loadOverrides(vault.path)
				void loadRecentSearches(vault.path)
			},
		})
		const stopHotkeys = startHotkeys()
		const stopSettings = startSettings()
		const stopDatabases = startDatabases()
		const stopTasks = startTasks()
		const stopBookmarks = startBookmarks()
		const stopComments = startComments()
		const stopTaskReminders = startTaskReminders()
		const stopSyncLifecycle = startSyncLifecycle()
		const stopAccount = startAccount()
		const stopAccountServerSync = startAccountServerSync()
		const stopSyncAlerts = startSyncAlerts()
		const stopExternalVaultRefresh = startExternalVaultRefresh()
		const themeSync = startMobileThemeSync()
		const stopBlockedPlugins = startBlockedPlugins()
		const stopPlugins = startPlugins()
		const stopInstallationCleanUp = startInstallationCleanUp()
		const stopExtensionSync = startMobileExtensionSync()
		const appStateSubscription = AppState.addEventListener("change", (appState) => {
			if (appState === "active") void refreshSharedItems()
			if (appState !== "background" && appState !== "inactive") return
			void flushPendingWrites()
			savePlugins().catch((error: unknown) =>
				console.error("[Pitaya Mobile] what plugins keep was not saved", error),
			)
			// The editor can still have the last letters, or never answer.
			void noteEditors
				.flush()
				.then(flushPendingWrites)
				.catch((error: unknown) => console.error("[Pitaya Mobile] last letters not saved", error))
		})

		void refreshSharedItems()
		void bootstrapApp()
			.then(() => openLastVault(opensByItself))
			.then(
				() => null,
				(error: unknown) => describeStartupError(error),
			)
			.then((nextError) => {
				if (canceled) return
				themeSync.settle()
				startupError = nextError
				setState({ ready: true, startupError: nextError })
			})

		return () => {
			canceled = true
			appStateSubscription.remove()
			stopExtensionSync()
			stopInstallationCleanUp()
			stopPlugins()
			stopBlockedPlugins()
			themeSync.stop()
			stopSyncAlerts()
			stopAccountServerSync()
			stopAccount()
			stopSyncLifecycle()
			stopExternalVaultRefresh()
			stopTaskReminders()
			stopDatabases()
			stopSettings()
			stopHotkeys()
			stopTasks()
			stopComments()
			stopBookmarks()
			stopAppRuntime()
		}
	}, [])

	return state
}
