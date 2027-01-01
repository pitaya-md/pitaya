import { changesFileHere } from "@pitaya/core"
import { getPlatform } from "@pitaya/platform"
import { VAULT_FILES } from "@pitaya/platform/utils"

import { refreshSettings } from "@/platform/settingsState"

function refresh(): void {
	refreshSettings().catch((error) => console.warn("[settings] not read again:", error))
}

/** Settings that arrive with a sync apply at once. */
export function startSettings(): () => void {
	refresh()
	const unsubscribe = getPlatform().sync.onActivity?.((activity) => {
		if (activity.path === VAULT_FILES.appSettings && changesFileHere(activity)) refresh()
	})
	return () => unsubscribe?.()
}
