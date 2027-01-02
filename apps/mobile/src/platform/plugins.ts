import {
	PitayaCore,
	type PitayaCoreModule,
	type PluginEvent,
	type PluginPhone,
	type PluginRules,
	type PluginScreen,
	type PluginSettings,
	type PluginsState,
} from "../../modules/pitaya-core"
import { CoreProblem } from "./core"
import { askVault, type CorePath, toCorePath } from "./coreVaults"
import { announceChange } from "./vaultChanges"

type Question<T> = (core: PitayaCoreModule, vault: string) => Promise<T>

const listeners = new Set<(event: PluginEvent) => void>()
/** The last call for each view, because a view has to get them in order. */
const lastCalls = new Map<string, Promise<unknown>>()
let active: CorePath | null = null

PitayaCore?.addListener("plugins", ({ vault, event }) => {
	if (!active || active.location !== vault) return
	const sent = JSON.parse(event) as PluginEvent
	if (sent.type === "files") {
		for (const change of sent.changes) announceChange(active, change)
		return
	}
	for (const listener of listeners) listener(sent)
})

export function onPluginEvent(listener: (event: PluginEvent) => void): () => void {
	listeners.add(listener)
	return () => {
		listeners.delete(listener)
	}
}

async function ask<T>(question: Question<T>): Promise<T> {
	if (!active) throw new CoreProblem("other", "The plugins of this vault are not open.")
	return askVault(active, question)
}

/** For what has no effect without an open vault. */
async function tell(message: Question<unknown>): Promise<void> {
	if (active) await askVault(active, message)
}

export async function openPlugins(
	vaultPath: string,
	phone: PluginPhone,
	rules: PluginRules,
	screen: PluginScreen,
): Promise<void> {
	const vault = await toCorePath(vaultPath)
	active = vault
	try {
		await askVault(vault, (core, location) =>
			core.openPlugins(
				location,
				JSON.stringify(phone),
				JSON.stringify(rules),
				JSON.stringify(screen),
			),
		)
	} catch (error) {
		active = null
		throw error
	}
}

export async function closePlugins(): Promise<void> {
	const vault = active
	active = null
	if (vault) await askVault(vault, (core, location) => core.closePlugins(location))
}

export const setPluginRules = (rules: PluginRules) =>
	tell((core, vault) => core.setPluginRules(vault, JSON.stringify(rules)))

export const setPluginScreen = (screen: PluginScreen) =>
	tell((core, vault) => core.setPluginScreen(vault, JSON.stringify(screen)))

export const readPlugins = async () =>
	JSON.parse(await ask((core, vault) => core.pluginState(vault))) as PluginsState

export const lookForPlugins = () => tell((core, vault) => core.lookForPlugins(vault))

export const turnPluginOn = (plugin: string, accepted: readonly string[]) =>
	ask((core, vault) => core.turnPluginOn(vault, plugin, [...accepted]))

export const turnPluginOff = (plugin: string) =>
	ask((core, vault) => core.turnPluginOff(vault, plugin))

/** Ends a plugin while its files change, until `lookForPlugins`. */
export const pausePlugin = (plugin: string) =>
	tell((core, vault) => core.pausePlugin(vault, plugin))

/** Deletes what the plugin kept on this phone. */
export const forgetPlugin = (plugin: string) =>
	tell((core, vault) => core.forgetPlugin(vault, plugin))

export const readPluginSettings = async (plugin: string) =>
	JSON.parse(await ask((core, vault) => core.pluginSettings(vault, plugin))) as PluginSettings

export const setPluginSetting = (plugin: string, key: string, value: unknown) =>
	ask((core, vault) => core.setPluginSetting(vault, plugin, key, JSON.stringify(value)))

export const runPluginCommand = (plugin: string, command: string, payload: unknown) =>
	ask((core, vault) =>
		core.runPluginCommand(vault, plugin, command, JSON.stringify(payload ?? null)),
	)

function inOrder(shown: string, message: Question<void>): Promise<void> {
	const earlier = lastCalls.get(shown) ?? Promise.resolve()
	const call = earlier.catch(() => undefined).then(() => tell(message))
	lastCalls.set(shown, call)
	const forget = () => {
		if (lastCalls.get(shown) === call) lastCalls.delete(shown)
	}
	call.then(forget, forget)
	return call
}

/** `shown` names this place of the view on the screens. */
export const showPluginView = (plugin: string, shown: string, view: string) =>
	inOrder(shown, (core, vault) => core.showPluginView(vault, plugin, shown, view))

export const actInPluginView = (plugin: string, shown: string, action: string, payload: unknown) =>
	inOrder(shown, (core, vault) =>
		core.actInPluginView(vault, plugin, shown, action, JSON.stringify(payload ?? null)),
	)

export const hidePluginView = (plugin: string, shown: string) =>
	inOrder(shown, (core, vault) => core.hidePluginView(vault, plugin, shown))

export const answerPlugin = (id: number, answer: unknown, error: string | null) =>
	tell((core, vault) => core.answerPlugin(vault, id, JSON.stringify(answer ?? null), error))

/** Puts on the disk what plugins keep, before the system may end the app. */
export const savePlugins = () => tell((core, vault) => core.savePlugins(vault))
