import { getErrorMessage, useVaultStore } from "@pitaya/core"
import { usePluginStore } from "@pitaya/plugin-host-core"
import { DEFAULT_APPEARANCE_SETTINGS, useSettingsStore } from "@pitaya/settings"
import { useEffect, useEffectEvent, useState, useSyncExternalStore } from "react"

import { mobilePluginHost } from "@/bootstrap/pluginHost"
import { followSavedBlocks } from "@/features/marketplace/blockedPlugins"
import { reloadCommunityThemes } from "@/features/themes/themeSync"
import { askCore, CoreProblem, hasCore } from "@/platform/core"
import { askVault, type CorePath, findCorePath } from "@/platform/coreVaults"
import type {
	InstalledItem,
	MarketplaceItem,
	MarketplaceKind,
	PitayaCoreModule,
} from "../../../modules/pitaya-core"

const LIST_STAYS_FRESH_MS = 10 * 60 * 1000

interface MarketplaceState {
	/** Expo Go does not have the marketplace. */
	isAvailable: boolean
	hasList: boolean
	/** Why the list is not the newest one. */
	problem: string | null
	/** Another number after each change of the list or of what is installed. */
	revision: number
	working: ReadonlySet<string>
	/** Why the last change of an item did not work. */
	failures: Readonly<Record<string, string>>
}

const listeners = new Set<() => void>()
const installedListeners = new Set<(kind: MarketplaceKind) => void>()
let state: MarketplaceState = {
	failures: {},
	hasList: false,
	isAvailable: hasCore,
	problem: null,
	revision: 0,
	working: new Set(),
}
let readAt = 0
let reading: Promise<void> | null = null
/** One change of files at a time. */
let turn: Promise<unknown> = Promise.resolve()

function setState(next: Partial<MarketplaceState>): void {
	state = { ...state, ...next }
	for (const listener of listeners) listener()
}

function subscribe(listener: () => void): () => void {
	listeners.add(listener)
	return () => {
		listeners.delete(listener)
	}
}

const getState = () => state

export function useMarketplace(): MarketplaceState {
	return useSyncExternalStore(subscribe, getState, getState)
}

export function subscribeInstalledItems(listener: (kind: MarketplaceKind) => void): () => void {
	installedListeners.add(listener)
	return () => {
		installedListeners.delete(listener)
	}
}

export function itemKey(kind: MarketplaceKind, id: string): string {
	return `${kind}:${id}`
}

async function readList(): Promise<void> {
	if (!state.hasList && (await askCore((core) => core.openSavedMarketplace()))) {
		setState({ hasList: true, revision: state.revision + 1 })
	}
	try {
		await askCore((core) => core.refreshMarketplace())
		readAt = Date.now()
		await followSavedBlocks()
		setState({ hasList: true, problem: null, revision: state.revision + 1 })
	} catch (error) {
		setState({ problem: getErrorMessage(error) })
	}
}

/** What was there stays until the answer comes, and also without one. */
export function refreshMarketplace(): Promise<void> {
	if (!hasCore) return Promise.resolve()
	reading ??= readList().finally(() => {
		reading = null
	})
	return reading
}

/** Returns whether there is a list, which can be the one of the last time. */
export async function openMarketplaceList(): Promise<boolean> {
	if (Date.now() - readAt >= LIST_STAYS_FRESH_MS) await refreshMarketplace()
	return state.hasList
}

/** `null` without a vault, and for a folder that only a provider of Android reaches. */
async function findVault(): Promise<CorePath | null> {
	const vault = useVaultStore.getState().vault
	return hasCore && vault ? findCorePath(vault.path) : null
}

async function getVault(): Promise<CorePath> {
	const vault = await findVault()
	if (!vault) throw new CoreProblem("vault", "Nothing can be installed in this kind of folder yet.")
	return vault
}

export async function readInstalledItems(kind: MarketplaceKind): Promise<InstalledItem[] | null> {
	const vault = await findVault()
	return vault && askVault(vault, (core, location) => core.installedItems(location, kind))
}

export async function findMarketplaceItem(
	kind: MarketplaceKind,
	id: string,
): Promise<MarketplaceItem | null> {
	const vault = await findVault()
	return askCore((core) => core.marketplaceItem(vault?.location ?? null, kind, id))
}

/** An answer about the list and the vault. */
interface Answer<T> {
	value: T
	/** Whether things can be installed in the open vault. */
	hasPlace: boolean
}

/** Asks again after each change. `undefined` until the first answer. `key` names the question. */
export function useMarketplaceAnswer<T>(
	key: string,
	ask: (core: PitayaCoreModule, vault: string | null) => Promise<T>,
): Answer<T> | undefined {
	const { revision } = useMarketplace()
	const vaultPath = useVaultStore((store) => store.vault?.path)
	const [answer, setAnswer] = useState<Answer<T>>()
	const question = `${revision} ${vaultPath ?? ""} ${key}`

	const readAnswer = useEffectEvent(async (): Promise<Answer<T>> => {
		const vault = await findVault()
		const value = await askCore((core) => ask(core, vault?.location ?? null))
		return { value, hasPlace: vault !== null }
	})

	useEffect(() => {
		if (!hasCore) return
		let isCurrent = true
		readAnswer()
			.then((read) => {
				if (isCurrent) setAnswer(read)
			})
			.catch((error: unknown) => console.warn(`[Marketplace: ${question}]`, error))
		return () => {
			isCurrent = false
		}
	}, [question])

	return answer
}

const countUpdates = async (core: PitayaCoreModule, vault: string | null): Promise<number> => {
	if (!vault) return 0
	await core.openSavedMarketplace()
	const groups = await Promise.all([
		core.browseMarketplace(vault, "plugin", "", "name"),
		core.browseMarketplace(vault, "theme", "", "name"),
	])
	const updates = groups.flat().filter((group) => group.kind === "updates")
	return updates.reduce((count, group) => count + group.items.length, 0)
}

export function useUpdateCount(): number {
	return useMarketplaceAnswer("updates", countUpdates)?.value ?? 0
}

async function lookForPlugins(): Promise<void> {
	const directory = mobilePluginHost.getCommunityPluginsDir()
	if (directory) await mobilePluginHost.discoverCommunityPlugins(directory)
}

/** Stops the plugin while its files change. It starts again unless it now asks for more. */
async function changePlugin(id: string, change: () => Promise<void>): Promise<void> {
	const before = usePluginStore.getState().plugins[id]
	const wasOn = before?.status === "enabled"
	if (wasOn) await mobilePluginHost.disablePlugin(id)
	try {
		await change()
	} finally {
		await lookForPlugins()
		const after = usePluginStore.getState().plugins[id]
		const accepted = new Set<string>(before?.manifest.permissions)
		const asksForMore = after?.manifest.permissions?.some((asked) => !accepted.has(asked))
		if (wasOn && after && !asksForMore) await mobilePluginHost.enablePlugin(id)
		if (wasOn) await mobilePluginHost.saveEnabledPlugins()
	}
}

function changeItem(
	kind: MarketplaceKind,
	id: string,
	change: (core: PitayaCoreModule, vault: string) => Promise<void>,
): Promise<void> {
	const run = async () => {
		const vault = await getVault()
		const apply = () => askVault(vault, change)
		try {
			if (kind === "plugin") await changePlugin(id, apply)
			else await apply().finally(reloadCommunityThemes)
		} finally {
			setState({ revision: state.revision + 1 })
			for (const listener of installedListeners) listener(kind)
		}
	}
	const changed = turn.then(run)
	turn = changed.catch(() => undefined)
	return changed
}

/** Installs the version in the list, or updates to it. */
export function installItem(kind: MarketplaceKind, id: string): Promise<void> {
	return changeItem(kind, id, (core, vault) => core.installItem(vault, kind, id))
}

/** Deletes the files. A theme that is in use gives its place to the default one. */
export async function uninstallItem(kind: MarketplaceKind, id: string): Promise<void> {
	const installed = await readInstalledItems(kind)
	const theme = installed?.find((item) => item.id === id)?.theme
	await changeItem(kind, id, (core, vault) => core.uninstallItem(vault, kind, id))
	const { settings, updateSetting } = useSettingsStore.getState()
	if (theme && settings.appearance.theme === theme) {
		await updateSetting("appearance", "theme", DEFAULT_APPEARANCE_SETTINGS.theme)
	}
}

/** Runs a change that a person asked for, and keeps what went wrong for the page of the item. */
export async function runForPage(
	kind: MarketplaceKind,
	id: string,
	change: (kind: MarketplaceKind, id: string) => Promise<void>,
): Promise<void> {
	const key = itemKey(kind, id)
	if (state.working.has(key)) return
	const { [key]: _earlier, ...failures } = state.failures
	setState({ failures, working: new Set([...state.working, key]) })
	try {
		await change(kind, id)
	} catch (error) {
		setState({ failures: { ...state.failures, [key]: getErrorMessage(error) } })
	} finally {
		setState({ working: new Set([...state.working].filter((other) => other !== key)) })
	}
}

async function cleanUp(): Promise<void> {
	const vault = await findVault()
	if (!vault) return
	const isChanged = await askVault(vault, (core, location) => core.cleanUpInstallations(location))
	if (isChanged) await Promise.all([lookForPlugins(), reloadCommunityThemes()])
}

/** Ends what a crash interrupted in each vault that opens. */
export function startInstallationCleanUp(): () => void {
	const look = () => {
		turn = turn
			.then(cleanUp)
			.catch((error: unknown) =>
				console.warn("[An interrupted installation is still there]", error),
			)
	}
	look()
	return useVaultStore.subscribe((store, previous) => {
		if (store.vault?.path !== previous.vault?.path) look()
	})
}
