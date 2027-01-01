import { useSyncExternalStore } from "react"

let holding = false
const listeners = new Set<() => void>()

function emit(): void {
	for (const listener of listeners) listener()
}

/** Keeps the start stack on screen while the vault opens for the download or the look. */
export function holdStart(next: boolean): void {
	if (holding === next) return
	holding = next
	emit()
}

export function useStartHold(): boolean {
	return useSyncExternalStore(
		(listener) => {
			listeners.add(listener)
			return () => {
				listeners.delete(listener)
			}
		},
		() => holding,
		() => holding,
	)
}
