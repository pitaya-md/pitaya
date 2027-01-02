import type { PluginViewLocation } from "@pitaya.md/api"
import { useSyncExternalStore } from "react"

import { readPlugins } from "@/platform/plugins"
import { oneAtATime } from "@/utils/oneAtATime"

import type {
	PluginPropertyType,
	PluginViewContent,
	VaultPlugin,
} from "../../../modules/pitaya-core"

/** A sheet that a plugin opened. */
export type PluginModal = { id: string; title: string } & (
	| { kind: "view"; plugin: string; view: string }
	| { kind: "text"; content: string }
)

/** A view that a plugin offers. */
export interface OfferedView {
	key: string
	plugin: string
	id: string
	label: string
	icon: string
	location: PluginViewLocation
}

interface PluginsStore {
	/** The vault whose plugins are known. */
	vaultPath: string | null
	plugins: VaultPlugin[]
	broken: { id: string; reason: string }[]
	propertyTypes: readonly PluginPropertyType[]
	modals: PluginModal[]
	/** What the views on the screen show, by the id of their place. */
	shown: Readonly<Record<string, PluginViewContent>>
}

const empty: PluginsStore = {
	vaultPath: null,
	plugins: [],
	broken: [],
	propertyTypes: [],
	modals: [],
	shown: {},
}
const listeners = new Set<() => void>()
let state = empty
let lastRead = ""

function setState(next: Partial<PluginsStore>): void {
	state = { ...state, ...next }
	for (const listener of listeners) listener()
}

export function subscribePlugins(listener: () => void): () => void {
	listeners.add(listener)
	return () => {
		listeners.delete(listener)
	}
}

export const getPlugins = () => state

export function usePlugins<T>(select: (store: PluginsStore) => T): T {
	const getSnapshot = () => select(state)
	return useSyncExternalStore(subscribePlugins, getSnapshot, getSnapshot)
}

export const findPlugin = (id: string): VaultPlugin | undefined =>
	state.plugins.find(({ manifest }) => manifest.id === id)

export function usePlugin(id: string | undefined): VaultPlugin | undefined {
	return usePlugins(({ plugins }) => plugins.find(({ manifest }) => manifest.id === id))
}

export function pluginViews(plugins: readonly VaultPlugin[]): OfferedView[] {
	return plugins.flatMap(({ contributed, manifest }) =>
		(contributed?.views ?? []).map((view) => ({
			...view,
			key: `${manifest.id}:${view.id}`,
			plugin: manifest.id,
		})),
	)
}

/** As JSON, so that equal ones are the same. */
export const declaredCallouts = ({ plugins }: PluginsStore): string =>
	JSON.stringify(plugins.flatMap(({ contributed }) => contributed?.callouts ?? []))

/** Whether a command is of a plugin that may write in the open note. */
export const mayWriteInNote = (commandId: string): boolean =>
	state.plugins.some(
		({ commands, manifest }) =>
			manifest.permissions?.includes("editor:write") && commands.some(({ id }) => id === commandId),
	)

export const hasPluginSettings = ({ contributed }: VaultPlugin): boolean =>
	Object.keys(contributed?.settings ?? {}).length > 0

let readingVault: string | null = null

const read = oneAtATime(async () => {
	const vaultPath = readingVault
	if (!vaultPath) return
	const { broken, plugins, propertyTypes } = await readPlugins()
	const found = JSON.stringify([vaultPath, plugins, broken, propertyTypes])
	if (vaultPath !== readingVault || found === lastRead) return
	lastRead = found
	const isSame = JSON.stringify(propertyTypes) === JSON.stringify(state.propertyTypes)
	setState({
		broken,
		plugins,
		propertyTypes: isSame ? state.propertyTypes : propertyTypes,
		vaultPath,
	})
})

/** Reads the plugins of the vault again. */
export async function refreshPlugins(): Promise<void> {
	await read()
}

/** Shows the plugins of another vault, or none. */
export function followVault(vaultPath: string | null): void {
	readingVault = vaultPath
	lastRead = ""
	if (state !== empty) {
		state = empty
		setState({})
	}
}

export function showContent(id: string, content: PluginViewContent): void {
	setState({ shown: { ...state.shown, [id]: content } })
}

export function forgetShown(id: string): void {
	const { [id]: gone, ...shown } = state.shown
	const modals = state.modals.filter((modal) => modal.id !== id)
	if (gone || modals.length !== state.modals.length) setState({ modals, shown })
}

export function addModal(modal: PluginModal): void {
	setState({ modals: [...state.modals, modal] })
}
