import { getLocalVaultState } from "@pitaya/platform/vault-state"
import { useSyncExternalStore } from "react"

const LIMIT = 10
const NONE: readonly string[] = []

let vaultPath: string | null = null
let searches = NONE
const listeners = new Set<() => void>()

function publish(next: readonly string[]): void {
	searches = next
	for (const listener of listeners) listener()
}

function subscribe(listener: () => void): () => void {
	listeners.add(listener)
	return () => {
		listeners.delete(listener)
	}
}

export async function loadRecentSearches(openedVaultPath: string): Promise<void> {
	vaultPath = openedVaultPath
	publish(NONE)
	const { searchHistory } = await getLocalVaultState(openedVaultPath).read()
	if (vaultPath === openedVaultPath) publish(searchHistory.slice(0, LIMIT))
}

export function addRecentSearch(raw: string): void {
	const query = raw.trim()
	if (!query || vaultPath === null) return
	const next = [query, ...searches.filter((other) => other !== query)].slice(0, LIMIT)
	publish(next)
	getLocalVaultState(vaultPath)
		.update((state) => ({ ...state, searchHistory: next }))
		.catch((error: unknown) => console.warn("Recent searches were not saved", error))
}

export function useRecentSearches(): readonly string[] {
	return useSyncExternalStore(
		subscribe,
		() => searches,
		() => searches,
	)
}
