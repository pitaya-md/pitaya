import {
	createThemeState,
	reduceTheme,
	type ThemeEvent,
	type ThemeSnapshot,
	type ThemeState,
} from "@/features/themes/themeState"
import type { ColorScheme } from "@/theme/themeLook"

export interface ThemeStorage {
	read(): unknown
	write(snapshot: ThemeSnapshot): void
}

export function createThemeStore() {
	const listeners = new Set<() => void>()
	let state: ThemeState = createThemeState(null, "light")
	let storage: ThemeStorage | null = null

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
		/** Applies what the last launch saved, before anything is drawn. */
		restore(nextStorage: ThemeStorage, systemScheme: ColorScheme): void {
			storage = nextStorage
			publish(createThemeState(storage.read(), systemScheme))
		},
		dispatch(event: ThemeEvent): void {
			const previous = state
			publish(reduceTheme(state, event))
			const { colorscheme, json } = state
			if (json === previous.json && colorscheme === previous.colorscheme) return
			storage?.write({ colorscheme, json })
		},
	}
}

export type ThemeStore = ReturnType<typeof createThemeStore>

export const themeStore = createThemeStore()
