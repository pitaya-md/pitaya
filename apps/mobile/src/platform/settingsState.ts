import {
	type AppSettings,
	changeDeviceSettings,
	changeVaultSettings,
	defaultSettings,
	readDeviceSettings,
	readVaultSettings,
	type SettingsChanges,
} from "./settings"

type Listener = (settings: AppSettings, previous: AppSettings) => void

const listeners = new Set<Listener>()
let state: AppSettings | null = null
let openVaultPath: string | null = null
let waiting: SettingsChanges = {}
let writing: Promise<void> | null = null

export function getSettings(): AppSettings {
	state ??= defaultSettings()
	return state
}

export function subscribeSettings(listener: Listener): () => void {
	listeners.add(listener)
	return () => {
		listeners.delete(listener)
	}
}

/** A section without changes stays the same object. */
function show(next: Partial<AppSettings>): void {
	const previous = getSettings()
	const changed = Object.entries(next).filter(
		([section, values]) =>
			JSON.stringify(values) !== JSON.stringify(previous[section as keyof AppSettings]),
	)
	if (changed.length === 0) return
	const settings: AppSettings = { ...previous, ...Object.fromEntries(changed) }
	state = settings
	for (const listener of listeners) listener(settings, previous)
}

function join<T extends object>(settings: T, changes: SettingsChanges): T {
	const joined = Object.entries(changes).map(([section, values]) => [
		section,
		{ ...settings[section as keyof T], ...values },
	])
	return { ...settings, ...Object.fromEntries(joined) }
}

const hasChanges = (changes: object) => Object.keys(changes).length > 0

async function write(changes: SettingsChanges): Promise<Partial<AppSettings>> {
	const { plugins, ...ofVault } = changes
	if (hasChanges(ofVault) && openVaultPath === null) throw new Error("No vault is open")
	const answers = await Promise.all([
		plugins ? changeDeviceSettings({ plugins }) : {},
		openVaultPath !== null && hasChanges(ofVault) ? changeVaultSettings(openVaultPath, ofVault) : {},
	])
	return Object.assign({}, ...answers)
}

/** Shows what can be read of the two files, and `unread` for what cannot. Then tells what failed. */
async function readAgain(unread: Partial<AppSettings> = {}): Promise<void> {
	const answers = await Promise.allSettled<Partial<AppSettings>>([
		readDeviceSettings(),
		openVaultPath === null ? {} : readVaultSettings(openVaultPath),
	])
	const read = answers.map((answer) => (answer.status === "fulfilled" ? answer.value : {}))
	if (!hasChanges(waiting)) show(Object.assign({}, unread, ...read))
	const failed = answers.find((answer) => answer.status === "rejected")
	if (failed) throw failed.reason
}

/** One write at a time. What changes meanwhile goes together in the next one. */
async function writeWaiting(): Promise<void> {
	try {
		while (hasChanges(waiting)) {
			const changes = waiting
			waiting = {}
			const settings = await write(changes)
			if (!hasChanges(waiting)) show(settings)
		}
	} catch (error) {
		waiting = {}
		await readAgain().catch((cause) => console.warn("[settings] not read again:", cause))
		throw error
	} finally {
		writing = null
	}
}

/** The screen shows the changes at once, and what is in the file again when they are not saved. */
export function changeSettings(changes: SettingsChanges): Promise<void> {
	if (!hasChanges(changes)) return Promise.resolve()
	show(join(getSettings(), changes))
	waiting = join(waiting, changes)
	writing ??= writeWaiting()
	return writing
}

/** A file that cannot be read is left alone, and the vault opens with the default settings. */
export async function openSettings(vaultPath: string): Promise<void> {
	await writing?.catch(() => undefined)
	openVaultPath = vaultPath
	const { plugins: _plugins, ...ofVault } = defaultSettings()
	await readAgain(ofVault).catch((cause) =>
		console.warn("[settings] not all settings were read:", cause),
	)
}

/** For a change of the files that did not come from here. */
export async function refreshSettings(): Promise<void> {
	await writing?.catch(() => undefined)
	await readAgain()
}
