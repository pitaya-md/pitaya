import {
	type ColorScheme,
	createThemeState,
	parseThemeSnapshot,
	reduceTheme,
	type ThemeEvent,
	type ThemeState,
	toThemeSnapshot,
} from "@/features/themes/themeModel"

export interface ThemeStorage {
	read(): unknown
	write(snapshot: string): void
}

export function createThemeStore() {
	const listeners = new Set<() => void>()
	let state: ThemeState = createThemeState(null, "light")
	let storage: ThemeStorage | null = null
	let stored = ""

	function publish(next: ThemeState): void {
		if (next === state) return
		state = next
		for (const listener of listeners) listener()
	}

	return {
		getState: () => state,
		subscribe(listener: () => void): () => void {
			listeners.add(listener)
			return () => {
				listeners.delete(listener)
			}
		},
		/** Applies the colors saved by the last launch, before anything is drawn. */
		restore(nextStorage: ThemeStorage, systemScheme: ColorScheme): void {
			storage = nextStorage
			publish(createThemeState(parseThemeSnapshot(storage.read()), systemScheme))
			stored = JSON.stringify(toThemeSnapshot(state))
		},
		dispatch(event: ThemeEvent): void {
			publish(reduceTheme(state, event))
			const snapshot = JSON.stringify(toThemeSnapshot(state))
			if (snapshot === stored) return
			stored = snapshot
			storage?.write(snapshot)
		},
	}
}

export type ThemeStore = ReturnType<typeof createThemeStore>

export const themeStore = createThemeStore()
