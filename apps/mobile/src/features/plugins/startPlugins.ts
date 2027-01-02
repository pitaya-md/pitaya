import Constants from "expo-constants"
import { deviceType, DeviceType } from "expo-device"
import { Dimensions, PixelRatio, Platform } from "react-native"

import { commandRegistry } from "@/commands"
import type { CommandEntry } from "@/commands/types"
import { refreshBookmarks } from "@/features/bookmarks/bookmarksStore"
import { refreshDatabases } from "@/features/database/databasesStore"
import { toast } from "@/features/feedback/useToast"
import { getBlockedPlugins, subscribeBlockedPlugins } from "@/features/marketplace/blockedPlugins"
import { openPluginViewRoute } from "@/features/navigation/routes"
import { askForPermissions } from "@/features/plugins/pluginAccess"
import { answerQuestion } from "@/features/plugins/pluginQuestions"
import {
	addModal,
	followVault,
	forgetShown,
	getPlugins,
	refreshPlugins,
	showContent,
	subscribePlugins,
} from "@/features/plugins/pluginsStore"
import { themeStore } from "@/features/themes/themeStore"
import {
	closePlugins,
	onPluginEvent,
	openPlugins,
	runPluginCommand,
	setPluginRules,
	setPluginScreen,
} from "@/platform/plugins"
import { getSettings, subscribeSettings } from "@/platform/settingsState"
import { useEditorStore } from "@/stores/editorStore"
import { useVaultStore } from "@/stores/vaultStore"
import { useWorkspaceStore } from "@/stores/workspaceStore"
import { oneAtATime } from "@/utils/oneAtATime"
import { toVaultRelativePath } from "@/utils/paths"

import type {
	PluginEvent,
	PluginPhone,
	PluginRules,
	PluginScreen,
	VaultPlugin,
} from "../../../modules/pitaya-core"

interface Wanted {
	vaultPath: string
	rules: PluginRules
	screen: PluginScreen
}

function report(error: unknown): void {
	console.error("[Plugins]", error)
}

function readPhone(): PluginPhone {
	const { height, width } = Dimensions.get("window")
	const { locale, timeZone } = Intl.DateTimeFormat().resolvedOptions()
	return {
		appVersion: Constants.expoConfig?.version ?? "0.0.0",
		isAndroid: Platform.OS === "android",
		isTablet: deviceType === DeviceType.TABLET,
		language: locale,
		timeZone,
		viewport: { height, pixelRatio: PixelRatio.get(), width },
	}
}

const readOpenFiles = (): string[] =>
	Object.values(useWorkspaceStore.getState().panes).flatMap(({ tabs }) =>
		tabs.flatMap((tab) => (tab.tabType === "file" ? [tab.filePath] : [])),
	)

/** No plugin starts before the blocked ones are known. */
function readWanted(): Wanted | null {
	const vaultPath = useVaultStore.getState().vault?.path
	const blocked = getBlockedPlugins()
	if (!vaultPath || !blocked) return null
	const inVault = (path: string) => toVaultRelativePath(path, vaultPath) ?? []
	const { activeFilePath } = useEditorStore.getState()
	const { look, palette } = themeStore.getState()
	return {
		rules: { allowsPlugins: getSettings().plugins.allowCommunity, blocked },
		screen: {
			activeFile: activeFilePath ? toVaultRelativePath(activeFilePath, vaultPath) : null,
			isDark: palette.scheme === "dark",
			openFiles: readOpenFiles().flatMap(inVault),
			theme: look.name,
		},
		vaultPath,
	}
}

const isSame = (left: unknown, right: unknown): boolean =>
	JSON.stringify(left) === JSON.stringify(right)

function createFollower(): () => void {
	let followed: Wanted | null = null
	const follow = oneAtATime(async () => {
		const wanted = readWanted()
		if (followed && followed.vaultPath !== wanted?.vaultPath) {
			followVault(null)
			await closePlugins()
			followed = null
		}
		if (!wanted) return
		if (!followed) {
			followVault(wanted.vaultPath)
			await openPlugins(wanted.vaultPath, readPhone(), wanted.rules, wanted.screen)
			followed = wanted
			await refreshPlugins()
			return
		}
		if (!isSame(followed.rules, wanted.rules)) await setPluginRules(wanted.rules)
		if (!isSame(followed.screen, wanted.screen)) await setPluginScreen(wanted.screen)
		followed = wanted
	})
	return () => {
		follow().catch(report)
	}
}

function toCommands({ commands, manifest }: VaultPlugin): CommandEntry[] {
	return commands.map(({ hotkey, icon, id, name }) => ({
		category: manifest.name,
		execute: ({ payload }) => runCommand(manifest.id, id, payload),
		hotkey: hotkey ? { defaultKeys: hotkey, enabled: true, scope: "global" } : undefined,
		icon: icon ?? undefined,
		id,
		label: name,
	}))
}

async function runCommand(plugin: string, command: string, payload: unknown): Promise<void> {
	try {
		await runPluginCommand(plugin, command, payload)
	} catch (error) {
		report(error)
		toast(error instanceof Error ? error.message : String(error))
	}
}

/** Commands stay the same entries until a plugin changes its own. */
function followCommands(): () => void {
	let known = ""
	let remove = () => {}
	const follow = () => {
		const entries = getPlugins().plugins.flatMap(toCommands)
		const found = JSON.stringify(entries)
		if (found === known) return
		known = found
		remove()
		remove = entries.length > 0 ? commandRegistry.registerMany(entries) : () => {}
	}
	const stop = subscribePlugins(follow)
	return () => {
		stop()
		remove()
	}
}

/** Properties show as the types that plugins declare, so they are read again with other types. */
function followPropertyTypes(): () => void {
	let { propertyTypes } = getPlugins()
	return subscribePlugins(() => {
		const next = getPlugins().propertyTypes
		if (next === propertyTypes) return
		propertyTypes = next
		void refreshDatabases()
	})
}

function hear(event: PluginEvent): void {
	switch (event.type) {
		case "changed":
			refreshPlugins().catch(report)
			return
		case "asked":
			answerQuestion(event).catch(report)
			return
		case "bookmarksChanged":
			refreshBookmarks().catch(report)
			return
		case "viewRequested":
			openPluginViewRoute(`${event.plugin}:${event.view}`)
			return
		case "modalOpened":
			addModal({
				id: event.id,
				kind: "view",
				plugin: event.plugin,
				title: event.title ?? "Plugin",
				view: event.view,
			})
			return
		case "viewChanged":
			showContent(event.id, event.content)
			return
		case "viewClosed":
			forgetShown(event.id)
			return
		case "commandFailed":
			toast(`${event.name}: ${event.reason}`)
	}
}

/** Runs the plugins of the vault that is open, and keeps them informed of what is on the screen. */
export function startPlugins(): () => void {
	const follow = createFollower()
	const stops = [
		onPluginEvent(hear),
		followCommands(),
		followPropertyTypes(),
		subscribePlugins(() => askForPermissions(getPlugins().plugins)),
		useVaultStore.subscribe((state, previous) => {
			if (state.vault !== previous.vault) follow()
		}),
		useWorkspaceStore.subscribe((state, previous) => {
			if (state.panes !== previous.panes) follow()
		}),
		useEditorStore.subscribe((state, previous) => {
			if (state.activeFilePath !== previous.activeFilePath) follow()
		}),
		subscribeSettings((settings, previous) => {
			if (settings.plugins !== previous.plugins) follow()
		}),
		subscribeBlockedPlugins(follow),
		themeStore.subscribe(follow),
	]
	follow()
	return () => {
		for (const stop of stops) stop()
		followVault(null)
		closePlugins().catch(report)
	}
}
