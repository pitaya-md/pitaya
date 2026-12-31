import type { Theme, ThemeTokens } from "./types"

type CssVariable = `--${string}`

type TokenVariables<T> = {
	readonly [K in keyof T]?: NonNullable<T[K]> extends string
		? CssVariable
		: TokenVariables<NonNullable<T[K]>>
}

type VariableNames<T> = T extends string ? T : { [K in keyof T]: VariableNames<T[K]> }[keyof T]

/** The CSS variable behind each color token that native screens read. */
const COLOR_TOKEN_VARIABLES = {
	primitive: {
		mist: { 700: "--mist-700" },
		red: { 400: "--red-400" },
		green: { 400: "--green-400" },
		yellow: { 400: "--yellow-400" },
	},
	semantic: {
		bg: {
			primary: "--bg-primary",
			secondary: "--bg-secondary",
			tertiary: "--bg-tertiary",
			elevated: "--bg-elevated",
			hover: "--bg-hover",
			active: "--bg-active",
			selected: "--bg-selected",
			code: "--bg-code",
			tag: "--bg-tag",
		},
		text: {
			primary: "--text-primary",
			secondary: "--text-secondary",
			muted: "--text-muted",
			disabled: "--text-disabled",
			placeholder: "--text-placeholder",
			onAccent: "--text-on-accent",
		},
		accent: {
			default: "--accent",
			hover: "--accent-hover",
			active: "--accent-active",
			subtle: "--accent-subtle",
			border: "--accent-border",
			text: "--accent-text",
		},
		link: {
			default: "--link",
			hover: "--link-hover",
			broken: "--link-broken",
		},
		border: {
			default: "--border",
			subtle: "--border-subtle",
			strong: "--border-strong",
			focus: "--border-focus",
		},
		syntax: {
			keyword: "--syntax-keyword",
			string: "--syntax-string",
			comment: "--syntax-comment",
			number: "--syntax-number",
			function: "--syntax-function",
			type: "--syntax-type",
			operator: "--syntax-operator",
			property: "--syntax-property",
			heading: "--syntax-heading",
			meta: "--syntax-meta",
		},
	},
	status: {
		error: "--status-error",
		errorBg: "--error-bg",
		errorForeground: "--status-error-foreground",
		errorBorder: "--status-error-border",
		errorOnSolid: "--status-error-on-solid",
		success: "--status-success",
		successBg: "--success-bg",
		successForeground: "--status-success-foreground",
		successBorder: "--status-success-border",
		successOnSolid: "--status-success-on-solid",
		warning: "--status-warning",
		warningBg: "--warning-bg",
		warningForeground: "--status-warning-foreground",
		warningBorder: "--status-warning-border",
		warningOnSolid: "--status-warning-on-solid",
	},
	component: {
		btnPrimaryBg: "--btn-primary-bg",
		btnPrimaryText: "--btn-primary-text",
		btnPrimaryHover: "--btn-primary-hover",
		inputBg: "--input-bg",
		inputBorder: "--input-border",
		inputFocusRing: "--input-focus-ring",
		menuBg: "--menu-bg",
		menuBorder: "--menu-border",
		menuHover: "--menu-hover",
		modalBg: "--modal-bg",
		modalBorder: "--modal-border",
		tooltipBg: "--tooltip-bg",
		tooltipText: "--tooltip-text",
		sidebarBg: "--sidebar-bg",
		sidebarBorder: "--sidebar-border",
		sidebarGuide: "--sidebar-tree-guide",
		settingsGroupBg: "--settings-group-bg",
		settingsGroupBorder: "--settings-group-border",
		settingsGroupDivider: "--settings-group-divider",
		tabBg: "--tab-bg",
		tabActiveBg: "--tab-active-bg",
		tabAccent: "--tab-accent",
		statusbarBg: "--statusbar-bg",
		statusbarBorder: "--statusbar-border",
		scrollbarThumb: "--scrollbar-thumb",
		scrollbarHover: "--scrollbar-hover",
	},
	tag: {
		bg: "--tag-bg",
		activeBg: "--tag-active-bg",
		text: "--tag-text",
		activeText: "--tag-active-text",
	},
	heading: {
		h1Color: "--h1-color",
		h2Color: "--h2-color",
		h3Color: "--h3-color",
		h4Color: "--h4-color",
		h5Color: "--h5-color",
		h6Color: "--h6-color",
	},
} as const satisfies TokenVariables<ThemeTokens>

export type ThemeColorVariable = VariableNames<typeof COLOR_TOKEN_VARIABLES>
export type HexColor = `#${string}`
export type ThemeColors = Readonly<Record<ThemeColorVariable, HexColor>>

export type ParsedThemeColors =
	| { ok: true; colors: ThemeColors }
	| { ok: false; invalid: ThemeColorVariable[] }

type TokenNode = { readonly [key: string]: string | TokenNode | undefined }

const HEX_COLOR = /^#(?:[0-9a-f]{6}|[0-9a-f]{8})$/

const variableTree: TokenNode = COLOR_TOKEN_VARIABLES

function listVariables(node: TokenNode): string[] {
	return Object.values(node).flatMap((child) =>
		child === undefined ? [] : typeof child === "string" ? [child] : listVariables(child),
	)
}

export const THEME_COLOR_VARIABLES = listVariables(variableTree) as readonly ThemeColorVariable[]

export function readColorTokens(tokens: ThemeTokens): Partial<Record<ThemeColorVariable, string>> {
	const colors: Record<string, string> = {}
	const visit = (variables: TokenNode, values: TokenNode): void => {
		for (const [key, variable] of Object.entries(variables)) {
			const value = values[key]
			if (typeof variable === "string") {
				if (typeof value === "string") colors[variable] = value
			} else if (variable && typeof value === "object") visit(variable, value)
		}
	}
	visit(variableTree, tokens as unknown as TokenNode)
	return colors
}

/** Accepts colors from outside native code: every variable must be a lowercase `#rrggbb[aa]`. */
export function parseThemeColors(input: unknown): ParsedThemeColors {
	const source = (typeof input === "object" && input !== null ? input : {}) as Record<
		string,
		unknown
	>
	const colors: Partial<Record<ThemeColorVariable, HexColor>> = {}
	const invalid: ThemeColorVariable[] = []
	for (const variable of THEME_COLOR_VARIABLES) {
		const value = Object.hasOwn(source, variable) ? source[variable] : undefined
		if (typeof value === "string" && HEX_COLOR.test(value)) colors[variable] = value as HexColor
		else invalid.push(variable)
	}
	return invalid.length === 0 ? { ok: true, colors: colors as ThemeColors } : { ok: false, invalid }
}

/** `base` with every color token replaced; sizes, fonts and shadows stay from `base`. */
export function withThemeColors(base: Theme, colors: ThemeColors): Theme["tokens"] {
	const overlay = (variables: TokenNode, values: TokenNode): TokenNode => {
		const next = { ...values }
		for (const [key, variable] of Object.entries(variables)) {
			if (typeof variable === "string") next[key] = colors[variable as ThemeColorVariable]
			else if (variable) next[key] = overlay(variable, (values[key] ?? {}) as TokenNode)
		}
		return next
	}
	return overlay(variableTree, base.tokens as unknown as TokenNode) as unknown as ThemeTokens
}
