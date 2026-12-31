import { useSyncExternalStore } from "react"

const NONE: ReadonlySet<string> = new Set()
const listeners = new Set<() => void>()
const revealedByFile = new Map<string, ReadonlySet<string>>()

function subscribe(listener: () => void): () => void {
	listeners.add(listener)
	return () => {
		listeners.delete(listener)
	}
}

function update(filePath: string, change: (keys: Set<string>) => void): void {
	const keys = new Set(revealedByFile.get(filePath))
	change(keys)
	revealedByFile.set(filePath, keys)
	for (const listener of listeners) listener()
}

/** Shows a property without a value on a note, in its block and in its sheets alike. */
export function revealProperty(filePath: string, key: string): void {
	update(filePath, (keys) => keys.add(key))
}

export function concealProperty(filePath: string, key: string): void {
	update(filePath, (keys) => keys.delete(key))
}

export function useRevealedProperties(filePath: string | null): ReadonlySet<string> {
	const getSnapshot = () => (filePath ? (revealedByFile.get(filePath) ?? NONE) : NONE)
	return useSyncExternalStore(subscribe, getSnapshot, getSnapshot)
}
