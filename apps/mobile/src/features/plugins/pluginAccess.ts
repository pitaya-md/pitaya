import { reportAppError } from "@pitaya/core"
import { getPlatform } from "@pitaya/platform"
import type { PluginRecord } from "@pitaya/plugin-host-core"

import { mobilePluginHost } from "@/bootstrap/pluginHost"
import { askCore } from "@/platform/core"
import { changeSettings } from "@/platform/settingsState"
import { useSettings } from "@/features/settings/useSettings"

export const PLUGINS_WARNING =
	"Plugins are code that other people wrote, and Pitaya cannot promise what they do. Only turn on plugins that you trust."

export function usePluginsAllowed(): boolean {
	return useSettings((settings) => settings.plugins.allowCommunity)
}

export async function setPluginsAllowed(isAllowed: boolean): Promise<void> {
	const isConfirmed =
		!isAllowed ||
		(await getPlatform().dialog.showConfirm({
			title: "Allow plugins from other people?",
			message: `${PLUGINS_WARNING} Each one stays off until you turn it on.`,
			confirmLabel: "Turn On",
		}))
	if (!isConfirmed) return
	await changeSettings({ plugins: { allowCommunity: isAllowed } }).catch((cause: unknown) =>
		reportAppError({
			operation: "update-setting",
			source: "mobile-settings",
			cause,
			userMessage: "Unable to save this setting.",
		}),
	)
}

async function describePermissions(permissions: readonly string[]): Promise<string> {
	if (permissions.length === 0) return "It asks for no permissions."
	const words = await askCore((core) => core.permissionWords([...permissions]))
	return `It asks for these permissions:\n${words.map((word) => `• ${word}`).join("\n")}`
}

export async function enablePluginWithConsent({
	community,
	manifest,
}: PluginRecord): Promise<boolean> {
	if (community) {
		const asked = await describePermissions(manifest.permissions ?? [])
		const isConfirmed = await getPlatform().dialog.showConfirm({
			title: `Turn on ${manifest.name}?`,
			message: `${asked}\n\nOnly turn on plugins that you trust.`,
			confirmLabel: "Turn On",
		})
		if (!isConfirmed) return false
	}
	await mobilePluginHost.enablePlugin(manifest.id)
	return true
}
