import { useMemo, useSyncExternalStore } from "react"

import type { ThemeState } from "@/features/themes/themeState"
import { themeStore } from "@/features/themes/themeStore"
import type { ColorScheme } from "@/theme/themeLook"

/** What a WebView needs to draw the active theme. */
export interface ThemeSheet {
	name: string
	scheme: ColorScheme
	classes: string[]
	/** What the core settled on, which wins over the same variables in `css`. */
	variables: Record<string, string>
	css: string
}

export function createThemeSheet({ look, palette, sheets }: ThemeState): ThemeSheet {
	return {
		name: look.name,
		scheme: palette.scheme,
		classes: look.classes,
		variables: look.variables,
		css: sheets ? `${look.optionCss}\n${sheets[palette.scheme]}` : "",
	}
}

export function useThemeSheet(): ThemeSheet {
	const state = useSyncExternalStore(themeStore.subscribe, themeStore.getState)
	return useMemo(() => createThemeSheet(state), [state])
}
