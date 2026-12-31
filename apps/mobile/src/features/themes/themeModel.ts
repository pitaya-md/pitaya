import {
	inkTheme,
	paperTheme,
	parseThemeColors,
	type Theme,
	type ThemeColors,
	type ThemeFamily,
	withThemeColors,
} from "@pitaya/theme"

export type ColorScheme = "light" | "dark"
export type BySchemes<T> = Record<ColorScheme, T>

export const COLOR_SCHEMES: readonly ColorScheme[] = ["light", "dark"]
export const DEFAULT_THEME_FAMILY = "default"

export interface ThemeChoice {
	family: string
	colorscheme: ColorScheme | "system"
}

/** A community theme's stylesheets. `revision` ties resolved colors to the CSS they came from. */
export interface ThemeSource {
	revision: number
	family: string
	displayName: string
	sheets: BySchemes<string>
}

type ThemeSelection =
	| { kind: "builtin"; problem: string | null }
	| { kind: "restored"; colors: BySchemes<ThemeColors> }
	| { kind: "community"; source: ThemeSource; colors: BySchemes<ThemeColors> | null }

export interface ThemeState {
	choice: ThemeChoice
	systemScheme: ColorScheme
	families: readonly ThemeFamily[]
	selection: ThemeSelection
	theme: Theme
}

export interface ThemeSnapshot {
	choice: ThemeChoice
	colors: BySchemes<ThemeColors> | null
}

export type ThemeEvent =
	| { type: "systemSchemeChanged"; scheme: ColorScheme }
	| { type: "chosen"; choice: ThemeChoice }
	| { type: "familiesRead"; families: readonly ThemeFamily[] }
	| { type: "sourceRead"; source: ThemeSource }
	| { type: "sourceUnavailable"; problem: string }
	| { type: "colorsResolved"; revision: number; colors: unknown }
	| { type: "vaultClosed" }

const MAX_REPORTED_VARIABLES = 5
const BUILTIN: ThemeSelection = { kind: "builtin", problem: null }
const DEFAULT_CHOICE: ThemeChoice = { family: DEFAULT_THEME_FAMILY, colorscheme: "system" }

const DEFAULT_FAMILY: ThemeFamily = {
	name: DEFAULT_THEME_FAMILY,
	displayName: "Default",
	darkTheme: inkTheme.name,
	lightTheme: paperTheme.name,
}

export function builtinTheme(scheme: ColorScheme): Theme {
	return scheme === "dark" ? inkTheme : paperTheme
}

export function communityThemeName(family: string, scheme: ColorScheme): string {
	return `${family}-${scheme}`
}

export function activeScheme(state: Pick<ThemeState, "choice" | "systemScheme">): ColorScheme {
	return state.choice.colorscheme === "system" ? state.systemScheme : state.choice.colorscheme
}

function selectedColors(selection: ThemeSelection): BySchemes<ThemeColors> | null {
	return selection.kind === "builtin" ? null : selection.colors
}

function deriveTheme(state: Omit<ThemeState, "theme">): Theme {
	const scheme = activeScheme(state)
	const base = builtinTheme(scheme)
	const colors = selectedColors(state.selection)
	if (!colors) return base
	const name = communityThemeName(state.choice.family, scheme)
	return { ...base, name, displayName: name, tokens: withThemeColors(base, colors[scheme]) }
}

function parseColorsByScheme(
	input: unknown,
): { ok: true; colors: BySchemes<ThemeColors> } | { ok: false; invalid: string[] } {
	const source = (typeof input === "object" && input !== null ? input : {}) as Partial<
		BySchemes<unknown>
	>
	const light = parseThemeColors(source.light)
	const dark = parseThemeColors(source.dark)
	if (light.ok && dark.ok) return { ok: true, colors: { light: light.colors, dark: dark.colors } }
	return {
		ok: false,
		invalid: [
			...(light.ok ? [] : light.invalid.map((variable) => `${variable} (light)`)),
			...(dark.ok ? [] : dark.invalid.map((variable) => `${variable} (dark)`)),
		],
	}
}

function describeInvalidColors(displayName: string, invalid: readonly string[]): string {
	const listed = invalid.slice(0, MAX_REPORTED_VARIABLES).join(", ")
	const hidden = invalid.length - MAX_REPORTED_VARIABLES
	return `${displayName} was not applied. These variables are not valid colors: ${listed}${hidden > 0 ? ` and ${hidden} more` : ""}.`
}

function selectChosen(state: ThemeState, choice: ThemeChoice): ThemeSelection {
	if (choice.family === DEFAULT_THEME_FAMILY) return BUILTIN
	return choice.family === state.choice.family ? state.selection : BUILTIN
}

function transition(state: ThemeState, event: ThemeEvent): ThemeState {
	switch (event.type) {
		case "systemSchemeChanged":
			return { ...state, systemScheme: event.scheme }
		case "chosen":
			return { ...state, choice: event.choice, selection: selectChosen(state, event.choice) }
		case "familiesRead":
			return { ...state, families: [DEFAULT_FAMILY, ...event.families] }
		case "sourceRead":
			return {
				...state,
				selection: {
					kind: "community",
					source: event.source,
					colors: selectedColors(state.selection),
				},
			}
		case "sourceUnavailable":
			return { ...state, selection: { kind: "builtin", problem: event.problem } }
		case "colorsResolved": {
			const { selection } = state
			if (selection.kind !== "community" || selection.source.revision !== event.revision) {
				return state
			}
			const parsed = parseColorsByScheme(event.colors)
			if (!parsed.ok) {
				const problem = describeInvalidColors(selection.source.displayName, parsed.invalid)
				return { ...state, selection: { kind: "builtin", problem } }
			}
			if (JSON.stringify(parsed.colors) === JSON.stringify(selection.colors)) return state
			return { ...state, selection: { ...selection, colors: parsed.colors } }
		}
		case "vaultClosed":
			return {
				...state,
				choice: DEFAULT_CHOICE,
				families: [DEFAULT_FAMILY],
				selection: BUILTIN,
			}
	}
}

export function reduceTheme(state: ThemeState, event: ThemeEvent): ThemeState {
	const next = transition(state, event)
	if (next === state) return state
	const sameTheme =
		activeScheme(next) === activeScheme(state) &&
		next.choice.family === state.choice.family &&
		selectedColors(next.selection) === selectedColors(state.selection)
	return sameTheme ? next : { ...next, theme: deriveTheme(next) }
}

function parseChoice(input: unknown): ThemeChoice | null {
	if (typeof input !== "object" || input === null) return null
	const { family, colorscheme } = input as Record<string, unknown>
	if (typeof family !== "string") return null
	if (colorscheme !== "light" && colorscheme !== "dark" && colorscheme !== "system") return null
	return { family, colorscheme }
}

export function parseThemeSnapshot(input: unknown): ThemeSnapshot | null {
	if (typeof input !== "object" || input === null) return null
	const { choice: rawChoice, colors: rawColors } = input as Record<string, unknown>
	const choice = parseChoice(rawChoice)
	if (!choice) return null
	const parsed = parseColorsByScheme(rawColors)
	return { choice, colors: parsed.ok ? parsed.colors : null }
}

export function createThemeState(
	snapshot: ThemeSnapshot | null,
	systemScheme: ColorScheme,
): ThemeState {
	const choice = snapshot?.choice ?? DEFAULT_CHOICE
	const state: Omit<ThemeState, "theme"> = {
		choice,
		systemScheme,
		families: [DEFAULT_FAMILY],
		selection:
			snapshot?.colors && choice.family !== DEFAULT_THEME_FAMILY
				? { kind: "restored", colors: snapshot.colors }
				: BUILTIN,
	}
	return { ...state, theme: deriveTheme(state) }
}

export function toThemeSnapshot(state: ThemeState): ThemeSnapshot {
	return { choice: state.choice, colors: selectedColors(state.selection) }
}
