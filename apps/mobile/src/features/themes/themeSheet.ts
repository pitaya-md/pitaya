import {
	type AppearanceSettings,
	DEFAULT_APPEARANCE_SETTINGS,
	SYSTEM_FONT_STACK,
	useSettingsStore,
} from "@pitaya/settings"
import { generateCSSVariables } from "@pitaya/theme"
import { useMemo, useSyncExternalStore } from "react"

import { activeScheme, type ColorScheme, type ThemeState } from "@/features/themes/themeModel"
import { themeStore } from "@/features/themes/themeStore"

/** What a WebView needs to draw the active theme. The browser is the only reader of `css`. */
export interface ThemeSheet {
	name: string
	scheme: ColorScheme
	variables: Record<string, string>
	css: string
	overrides: Record<string, string>
}

function fontStack(fontFamily: string): string {
	return `"${fontFamily}", ${SYSTEM_FONT_STACK}`
}

function createOverrides(appearance: AppearanceSettings): Record<string, string> {
	const defaults = DEFAULT_APPEARANCE_SETTINGS
	const overrides: Record<string, string> = {}
	if (appearance.uiFontFamily !== defaults.uiFontFamily) {
		overrides["--font-ui"] = fontStack(appearance.uiFontFamily)
	}
	if (appearance.editorFontFamily !== defaults.editorFontFamily) {
		overrides["--font-editor"] = fontStack(appearance.editorFontFamily)
	}
	if (appearance.uiFontSize !== defaults.uiFontSize) {
		overrides["--ui-font-size"] = `${appearance.uiFontSize}px`
	}
	if (appearance.editorFontSize !== defaults.editorFontSize) {
		overrides["--editor-font-size"] = `${appearance.editorFontSize}px`
	}
	return overrides
}

export function createThemeSheet(state: ThemeState, appearance: AppearanceSettings): ThemeSheet {
	const { selection, theme } = state
	const scheme = activeScheme(state)
	return {
		name: theme.name,
		scheme,
		variables: generateCSSVariables(theme),
		css: selection.kind === "community" ? selection.source.sheets[scheme] : "",
		overrides: createOverrides(appearance),
	}
}

export function useThemeSheet(): ThemeSheet {
	const state = useSyncExternalStore(themeStore.subscribe, themeStore.getState)
	const appearance = useSettingsStore((store) => store.settings.appearance)
	return useMemo(() => createThemeSheet(state, appearance), [state, appearance])
}
