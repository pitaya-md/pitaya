import { reportAppError } from "@pitaya/core"
import { type AppSettings, useSettingsStore } from "@pitaya/settings"

import type { SymbolName } from "@/components/ui/Symbol"
import type { SettingsPage } from "@/features/navigation/routes"

export interface SettingsLink {
	key: string
	title: string
	icon: SymbolName
	page: SettingsPage
}

export const PITAYA_SETTINGS_LINKS: SettingsLink[] = [
	{ key: "general", title: "General", icon: { name: "settings", sf: "gearshape" }, page: "general" },
	{ key: "vaults", title: "Vaults", icon: { name: "folder", sf: "folder" }, page: "vaults" },
	{
		key: "appearance",
		title: "Appearance",
		icon: { name: "palette", sf: "paintpalette" },
		page: "appearance",
	},
	{
		key: "editor",
		title: "Editor",
		icon: { name: "pencil-line", sf: "square.and.pencil" },
		page: "editor",
	},
	{
		key: "hotkeys",
		title: "Keyboard shortcuts",
		icon: { name: "keyboard", sf: "keyboard" },
		page: "hotkeys",
	},
	{
		key: "templates",
		title: "Templates",
		icon: { name: "layout-template", sf: "doc.on.doc" },
		page: "templates",
	},
	{
		key: "import-export",
		title: "Import & Export",
		icon: { name: "arrow-down-up", sf: "arrow.up.arrow.down" },
		page: "import-export",
	},
	{
		key: "notifications",
		title: "Notifications",
		icon: { name: "bell", sf: "bell" },
		page: "notifications",
	},
]

export const SYNC_SETTINGS_LINKS: SettingsLink[] = [
	{
		key: "overview",
		title: "Overview",
		icon: { name: "reload", sf: "arrow.triangle.2.circlepath" },
		page: "sync",
	},
	{
		key: "prefs",
		title: "Preferences",
		icon: { name: "slider-3", sf: "slider.horizontal.3" },
		page: "sync/prefs",
	},
	{ key: "members", title: "Members", icon: { name: "users", sf: "person.2" }, page: "sync/members" },
	{
		key: "sync-logs",
		title: "Sync logs",
		icon: { name: "clipboard-list", sf: "list.bullet.rectangle" },
		page: "sync-logs",
	},
	{
		key: "deleted-notes",
		title: "Deleted notes",
		icon: { name: "trash", sf: "trash" },
		page: "deleted-notes",
	},
]

export const EXTENSION_SETTINGS_LINKS: SettingsLink[] = [
	{
		key: "plugins",
		title: "Plugins",
		icon: { name: "puzzle", sf: "puzzlepiece.extension" },
		page: "plugins",
	},
	{
		key: "marketplace",
		title: "Marketplace",
		icon: { name: "shopping-cart", sf: "storefront" },
		page: "marketplace",
	},
]

export const ALL_SETTINGS_LINKS = [
	...PITAYA_SETTINGS_LINKS,
	...SYNC_SETTINGS_LINKS,
	...EXTENSION_SETTINGS_LINKS,
]

export function updateSetting<K extends keyof AppSettings>(
	section: K,
	key: keyof AppSettings[K],
	value: unknown,
): void {
	void useSettingsStore
		.getState()
		.updateSetting(section, key, value)
		.catch((cause: unknown) =>
			reportAppError({
				operation: "update-setting",
				source: "mobile-settings",
				cause,
				userMessage: "Unable to save this setting.",
			}),
		)
}
