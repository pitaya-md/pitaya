import { ensureAppDirectory } from "./appStorage"
import { askCore, askCoreNow } from "./core"
import { askVault, toCorePath } from "./coreVaults"
import { getDiskLocation } from "./vaultRoots"

export interface AppearanceSettings {
	/** The `name` of a theme, or `default` for the built-in one. */
	theme: string
	themeOptions: Record<string, unknown>
	colorscheme: "light" | "dark" | "system"
	/** A CSS color. */
	accentColor: string
	uiFontFamily: string
	editorFontFamily: string
	headingFontFamily: string
	editorFontSize: number
	lineHeight: number
}

export interface EditorSettings {
	tabSize: number
	useSpaces: boolean
	textWidth: "comfortable" | "wide" | "full"
	wordWrap: boolean
	folding: boolean
	showLineNumbers: boolean
	vimMode: boolean
	slashCommands: boolean
	markdownToolbar: boolean
	autoSave: boolean
	autoSaveInterval: number
	imageStorageLocation: "root" | "same" | "custom"
	imageStorageCustomPath: string
}

export interface DailyNotesSettings {
	folder: string
	format: string
	/** Empty for none. */
	templateId: string
}

/** Times are `HH:MM`. */
export interface TasksSettings {
	remindersEnabled: boolean
	defaultReminder: "at" | "5" | "15" | "60"
	untimedReminderTime: string
	digestEnabled: boolean
	digestTime: string
	mentionsEnabled: boolean
	quietHoursEnabled: boolean
	quietHoursStart: string
	quietHoursEnd: string
	sound: boolean
}

/** What belongs to a vault and follows it to every device. */
export interface VaultSettings {
	general: { autoOpenLastVault: boolean }
	appearance: AppearanceSettings
	editor: EditorSettings
	dailyNotes: DailyNotesSettings
	templates: { showTeam: boolean }
	tasks: TasksSettings
}

/** What belongs to this device, whatever vault is open. */
export interface DeviceSettings {
	plugins: { allowCommunity: boolean }
}

export interface AppSettings extends VaultSettings, DeviceSettings {}

/** Some settings and their new values. */
export type SettingsChanges<Settings = AppSettings> = {
	[Section in keyof Settings]?: Partial<Settings[Section]>
}

export function defaultSettings(): AppSettings {
	return JSON.parse(askCoreNow((core) => core.defaultSettings()))
}

export async function readVaultSettings(vaultPath: string): Promise<VaultSettings> {
	const vault = await toCorePath(vaultPath)
	return JSON.parse(await askVault(vault, (core, location) => core.settings(location)))
}

/** Takes all the changes, or none when one of them is not valid. */
export async function changeVaultSettings(
	vaultPath: string,
	changes: SettingsChanges<VaultSettings>,
): Promise<VaultSettings> {
	const vault = await toCorePath(vaultPath)
	return JSON.parse(
		await askVault(vault, (core, location) =>
			core.changeSettings(location, JSON.stringify(changes)),
		),
	)
}

/** The app has more sections in this file than `DeviceSettings` names. */
function onlyPlugins(answer: string): DeviceSettings {
	const { plugins }: DeviceSettings = JSON.parse(answer)
	return { plugins }
}

function deviceFolder(): string {
	const folder = getDiskLocation(ensureAppDirectory())
	if (folder === null) throw new Error("The folder of the app is not on the disk")
	return folder
}

export async function readDeviceSettings(): Promise<DeviceSettings> {
	return onlyPlugins(await askCore((core) => core.deviceSettings(deviceFolder())))
}

export async function changeDeviceSettings(
	changes: SettingsChanges<DeviceSettings>,
): Promise<DeviceSettings> {
	return onlyPlugins(
		await askCore((core) => core.changeDeviceSettings(deviceFolder(), JSON.stringify(changes))),
	)
}
