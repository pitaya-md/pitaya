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
import { startComments } from "@/features/comments/startComments"
import { startMobileExtensionSync } from "@/features/extensions/extensionSync"
import { startBlockedPlugins } from "@/features/marketplace/blockedPlugins"
import { startInstallationCleanUp } from "@/features/marketplace/marketplaceStore"
import { loadRecentSearches } from "@/features/search/recentSearches"
import { startSyncAlerts } from "@/features/sync/syncAlerts"
import { startMobileThemeSync } from "@/features/themes/themeSync"
import { startTaskReminders } from "@/features/today/taskReminders"
import { startDatabases } from "@/features/database/startDatabases"
import { startTasks } from "@/features/today/tasksStore"
import { startExternalVaultRefresh } from "@/features/vault/externalVaultRefresh"
import { cleanErrorMessage } from "@/features/vault/vaultErrors"
import { getMobileVaultAccess } from "@/platform/vaultAccess"

export interface MobileRuntimeState {
	ready: boolean
	startupError: string | null
}

async function describeStartupError(error: unknown): Promise<string | null> {
	const lastVault = useVaultStore.getState().recentVaults[0]
	if (lastVault && (await getMobileVaultAccess(lastVault.path)) === "needsAccess") return null
	return cleanErrorMessage(getErrorMessage(error))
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
		const stopInstallationCleanUp = startInstallationCleanUp()
		const stopExtensionSync = startMobileExtensionSync()
		const appStateSubscription = AppState.addEventListener("change", (appState) => {
			if (appState === "background" || appState === "inactive") void flushPendingWrites()
		})

		void bootstrapApp()
			.then(openLastVault)
			.then(
				() => null,
				(error: unknown) => describeStartupError(error),
			)
			.then((startupError) => {
				if (canceled) return
				themeSync.settle()
				setState({ ready: true, startupError })
			})

		return () => {
			canceled = true
			appStateSubscription.remove()
			stopExtensionSync()
			stopInstallationCleanUp()
			stopBlockedPlugins()
			themeSync.stop()
			stopSyncAlerts()
			stopAccountServerSync()
			stopAccount()
			stopSyncLifecycle()
			stopExternalVaultRefresh()
			stopTaskReminders()
			stopDatabases()
			stopTasks()
			stopComments()
			stopBookmarks()
			stopAppRuntime()
		}
	}, [])

	return state
}
