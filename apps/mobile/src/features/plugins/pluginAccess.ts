import { toast } from "@/features/feedback/useToast"
import { findPlugin } from "@/features/plugins/pluginsStore"
import { useSettings } from "@/features/settings/useSettings"
import { getPlatform } from "@/platform"
import { askCore } from "@/platform/core"
import { turnPluginOff, turnPluginOn } from "@/platform/plugins"
import { changeSettings } from "@/platform/settingsState"
import { getErrorMessage, reportAppError } from "@/utils/reportAppError"

import type { VaultPlugin } from "../../../modules/pitaya-core"

export const PLUGINS_WARNING =
	"Plugins are code that other people wrote, and Pitaya cannot promise what they do. Only turn on plugins that you trust."

/** The plugins that the person answered about since the app started, each with its version. */
const answered = new Set<string>()
let lastQuestion: Promise<void> = Promise.resolve()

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

async function describePermissions({ manifest, waitsFor }: VaultPlugin): Promise<string> {
	const all = manifest.permissions ?? []
	const isNewVersion = waitsFor !== null && waitsFor.length > 0 && waitsFor.length < all.length
	const permissions = isNewVersion ? waitsFor : all
	if (permissions.length === 0) return "It asks for no permissions."
	const words = await askCore((core) => core.permissionWords([...permissions]))
	const asked = isNewVersion ? "It now also asks for" : "It asks for"
	return `${asked} these permissions:\n${words.map((word) => `• ${word}`).join("\n")}`
}

/** Shows what the plugin asks for. One that is on goes off when the person refuses. */
async function turnOnWithConsent(plugin: VaultPlugin): Promise<void> {
	const { id, name, permissions, version } = plugin.manifest
	answered.add(`${id}@${version}`)
	const isConfirmed = await getPlatform().dialog.showConfirm({
		title: `Turn on ${name}?`,
		message: `${await describePermissions(plugin)}\n\nOnly turn on plugins that you trust.`,
		confirmLabel: "Turn On",
	})
	if (isConfirmed) await turnPluginOn(id, permissions ?? [])
	else if (plugin.isOn) await turnPluginOff(id)
}

export async function setPluginOn(id: string, isOn: boolean): Promise<void> {
	const plugin = findPlugin(id)
	if (!plugin) return
	try {
		await (isOn ? turnOnWithConsent(plugin) : turnPluginOff(id))
	} catch (error) {
		console.error("[Plugins]", error)
		toast(getErrorMessage(error))
	}
}

/** Asks once in each run of the app for a plugin that is on and may not run yet. */
export function askForPermissions(plugins: readonly VaultPlugin[]): void {
	for (const { manifest, waitsFor } of plugins) {
		const question = `${manifest.id}@${manifest.version}`
		if (!waitsFor || answered.has(question)) continue
		answered.add(question)
		lastQuestion = lastQuestion.then(() => setPluginOn(manifest.id, true))
	}
}
