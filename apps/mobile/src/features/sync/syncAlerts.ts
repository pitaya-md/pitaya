import { startNativeNotifications, useVaultStore } from "@pitaya/core"
import { joinPath } from "@pitaya/platform/utils"

import { openConflict } from "@/features/navigation/routes"
import { startAccessAlerts } from "@/features/sync/accessAlerts"
import { subscribeNotificationOpen } from "@/platform/notifications"

const CONFLICT_PREFIX = "sync-conflict:"

function openConflictNotification(identifier: string): void {
	if (!identifier.startsWith(CONFLICT_PREFIX)) return
	const vaultPath = useVaultStore.getState().vault?.path
	if (!vaultPath) return
	openConflict(joinPath(vaultPath, identifier.slice(CONFLICT_PREFIX.length)))
}

export function startSyncAlerts(): () => void {
	const stopNotifications = startNativeNotifications()
	const stopOpen = subscribeNotificationOpen(openConflictNotification)
	const stopAccessAlerts = startAccessAlerts()
	return () => {
		stopAccessAlerts()
		stopOpen()
		stopNotifications()
	}
}
