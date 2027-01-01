import {
	BUILTIN_LOOKS,
	type BySchemes,
	type ColorScheme,
	createPalette,
	type Palette,
	type ThemeLook,
} from "@/theme/themeLook"

export const DEFAULT_THEME_FAMILY = "default"

export interface ThemeFamily {
	name: string
	displayName: string
}

type ColorSchemeChoice = ColorScheme | "system"

/** The answer of the core as it came, which also is what the next launch starts with. */
export interface ResolvedTheme {
	json: string
	/** What the core took besides the files of the theme, as JSON. */
	appearance: string
	/** The files of a community theme. */
	manifest: string | null
	sheets: BySchemes<string> | null
	/** Why the chosen theme is not the one on screen. */
	problem: string | null
}

export interface ThemeState extends ResolvedTheme {
	colorscheme: ColorSchemeChoice
	systemScheme: ColorScheme
	families: readonly ThemeFamily[]
	looks: BySchemes<ThemeLook>
	look: ThemeLook
	palette: Palette
}

export interface ThemeSnapshot {
	colorscheme: ColorSchemeChoice
	json: string
}

export type ThemeEvent =
	| { type: "systemSchemeChanged"; scheme: ColorScheme }
	| { type: "colorschemeChosen"; colorscheme: ColorSchemeChoice }
	| { type: "familiesRead"; families: readonly ThemeFamily[] }
	| { type: "themeResolved"; theme: ResolvedTheme }
	| { type: "vaultClosed" }

const DEFAULT_FAMILY: ThemeFamily = { name: DEFAULT_THEME_FAMILY, displayName: "Default" }
const COLOR_ROLES = Object.keys(BUILTIN_LOOKS.light.colors)

export const BUILTIN_THEME: ResolvedTheme = {
	json: JSON.stringify(BUILTIN_LOOKS),
	appearance: "{}",
	manifest: null,
	sheets: null,
	problem: null,
}

function withLook(state: Omit<ThemeState, "look" | "palette">): ThemeState {
	const scheme = state.colorscheme === "system" ? state.systemScheme : state.colorscheme
	const look = state.looks[scheme]
	return { ...state, look, palette: createPalette(look, scheme) }
}

export function reduceTheme(state: ThemeState, event: ThemeEvent): ThemeState {
	switch (event.type) {
		case "systemSchemeChanged":
			if (event.scheme === state.systemScheme) return state
			return withLook({ ...state, systemScheme: event.scheme })
		case "colorschemeChosen":
			if (event.colorscheme === state.colorscheme) return state
			return withLook({ ...state, colorscheme: event.colorscheme })
		case "familiesRead":
			return { ...state, families: [DEFAULT_FAMILY, ...event.families] }
		case "themeResolved":
			if (event.theme.json === state.json) return { ...state, ...event.theme }
			return withLook({ ...state, ...event.theme, looks: JSON.parse(event.theme.json) })
		case "vaultClosed":
			return createThemeState(null, state.systemScheme)
	}
}

function isRecord(input: unknown): input is Record<string, unknown> {
	return typeof input === "object" && input !== null
}

/** Another version of the app can have saved the look. */
function isLook(input: unknown): input is ThemeLook {
	if (!isRecord(input) || typeof input.name !== "string") return false
	const { classes, colors, optionCss, variables } = input
	return (
		isRecord(variables) &&
		Array.isArray(classes) &&
		typeof optionCss === "string" &&
		isRecord(colors) &&
		COLOR_ROLES.every((role) => typeof colors[role] === "string")
	)
}

function parseLooks(json: unknown): BySchemes<ThemeLook> | null {
	if (typeof json !== "string") return null
	try {
		const looks: unknown = JSON.parse(json)
		if (!isRecord(looks) || !isLook(looks.light) || !isLook(looks.dark)) return null
		return { light: looks.light, dark: looks.dark }
	} catch {
		return null
	}
}

function parseColorscheme(input: unknown): ColorSchemeChoice {
	return input === "light" || input === "dark" ? input : "system"
}

export function createThemeState(snapshot: unknown, systemScheme: ColorScheme): ThemeState {
	const { colorscheme, json } = isRecord(snapshot) ? snapshot : {}
	const looks = parseLooks(json)
	return withLook({
		...BUILTIN_THEME,
		...(looks ? { json: json as string } : null),
		colorscheme: parseColorscheme(colorscheme),
		systemScheme,
		families: [DEFAULT_FAMILY],
		looks: looks ?? BUILTIN_LOOKS,
	})
}
