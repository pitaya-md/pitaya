import { reportAppError } from "@pitaya/core"
import {
	findThemeFamily,
	type MarketplaceNotificationEvent,
	setMarketplaceCallbacks,
} from "@pitaya/marketplace"
import { getPlatform } from "@pitaya/platform"

import { mobilePluginHost } from "@/bootstrap/pluginHost"
import { toast } from "@/features/feedback/useToast"
import { themeStore } from "@/features/themes/themeStore"
import { getCommunityThemesDir, reloadCommunityThemes } from "@/features/themes/themeSync"
import { readThemeManifest } from "@/platform/themes"

async function notifyMarketplaceEvent(event: MarketplaceNotificationEvent): Promise<void> {
	if (event.level === "error") {
		await reportAppError({
			operation: `marketplace-${event.action}`,
			source: "mobile-marketplace",
			cause: event.body,
			userMessage: event.body ? `${event.title}: ${event.body}` : event.title,
			context: { entryId: event.entryId },
		})
		return
	}
	if (event.kind === "themes") {
		toast(event.title)
		return
	}
	if (event.action !== "install") return
	await getPlatform().dialog.showAlert({
		title: event.title,
		message: `Enable ${event.body ?? event.entryId} in Settings → Plugins.`,
	})
}

export function registerMobileMarketplace(): void {
	setMarketplaceCallbacks({
		getPluginsDir: mobilePluginHost.getCommunityPluginsDir,
		getThemesDir: getCommunityThemesDir,
		pluginHost: mobilePluginHost,
		readThemeManifest,
		reloadThemes: reloadCommunityThemes,
		isThemeInstalled: (id) =>
			findThemeFamily({ id, name: id }, themeStore.getState().families) !== null,
		notify: notifyMarketplaceEvent,
	})
}
