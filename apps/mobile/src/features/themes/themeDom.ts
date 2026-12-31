import { generateCSSVariables, THEME_COLOR_VARIABLES, type ThemeColorVariable } from "@pitaya/theme"

import {
	type BySchemes,
	builtinTheme,
	type ColorScheme,
	communityThemeName,
	type ThemeSource,
} from "@/features/themes/themeModel"
import type { ThemeSheet } from "@/features/themes/themeSheet"

export type ResolvedColors = Partial<Record<ThemeColorVariable, string>>

const STYLE_ID = "pitaya-theme"
const THEME_CLASS = /^theme-/
const SRGB_COLOR = /^color\(srgb (\S+) (\S+) (\S+?)(?: \/ (\S+))?\)$/

function buildStylesheet(variables: Record<string, string>, css: string): string {
	const declarations = Object.entries(variables).map(([name, value]) => `${name}: ${value};`)
	return `:root {\n${declarations.join("\n")}\n}\n${css}`
}

function setThemeClass(body: HTMLElement, name: string, scheme: ColorScheme): void {
	const previous = Array.from(body.classList).filter((className) => THEME_CLASS.test(className))
	body.classList.remove(...previous)
	body.classList.add(`theme-${name}`)
	body.dataset.themeScheme = scheme
}

function setOverrides(body: HTMLElement, overrides: Record<string, string>): void {
	for (const name of Array.from(body.style)) {
		if (name.startsWith("--") && !(name in overrides)) body.style.removeProperty(name)
	}
	for (const [name, value] of Object.entries(overrides)) {
		body.style.setProperty(name, value, "important")
	}
}

/** Styles the page with the built-in variables, then the theme's own CSS, then user settings. */
export function applyThemeSheet(document: Document, sheet: ThemeSheet): void {
	let style = document.getElementById(STYLE_ID)
	if (!style) {
		style = document.createElement("style")
		style.id = STYLE_ID
		document.head.append(style)
	}
	const css = buildStylesheet(sheet.variables, sheet.css)
	if (style.textContent !== css) style.textContent = css
	setThemeClass(document.body, sheet.name, sheet.scheme)
	setOverrides(document.body, sheet.overrides)
}

function toHexByte(channel: string): string | null {
	const value = channel === "none" ? 0 : Number(channel)
	if (!Number.isFinite(value)) return null
	return Math.round(Math.min(1, Math.max(0, value)) * 255)
		.toString(16)
		.padStart(2, "0")
}

function toHexColor(computed: string): string | null {
	const match = SRGB_COLOR.exec(computed)
	if (!match) return null
	const [red, green, blue, alpha] = [match[1], match[2], match[3], match[4] ?? "1"].map((channel) =>
		toHexByte(channel ?? ""),
	)
	if (!red || !green || !blue || !alpha) return null
	return `#${red}${green}${blue}${alpha === "ff" ? "" : alpha}`
}

/** An empty page in the same origin, so no plugin or editor CSS reaches the resolved values. */
function withIsolatedPage<T>(document: Document, run: (page: Document, view: Window) => T): T {
	const frame = document.createElement("iframe")
	frame.setAttribute("sandbox", "allow-same-origin")
	frame.style.cssText = "position:absolute;width:0;height:0;border:0;visibility:hidden"
	document.body.append(frame)
	try {
		if (!frame.contentDocument || !frame.contentWindow) {
			throw new Error("The theme page could not be created")
		}
		return run(frame.contentDocument, frame.contentWindow)
	} finally {
		frame.remove()
	}
}

function resolveScheme(document: Document, source: ThemeSource, scheme: ColorScheme) {
	return withIsolatedPage(document, (page, view): ResolvedColors => {
		const style = page.createElement("style")
		style.textContent = buildStylesheet(
			generateCSSVariables(builtinTheme(scheme)),
			source.sheets[scheme],
		)
		page.head.append(style)
		setThemeClass(page.body, communityThemeName(source.family, scheme), scheme)
		const themed = view.getComputedStyle(page.body)
		const values = THEME_COLOR_VARIABLES.map(
			(variable) => [variable, themed.getPropertyValue(variable).trim()] as const,
		)
		// The theme's own rules must not style the probe that measures its values.
		style.remove()
		const probe = page.createElement("span")
		probe.style.colorScheme = scheme
		page.body.append(probe)
		const colors: ResolvedColors = {}
		for (const [variable, value] of values) {
			probe.style.color = ""
			probe.style.color = value
			if (!probe.style.color) continue
			// Mixing 100% of a color makes every engine report it as `color(srgb …)`.
			probe.style.color = `color-mix(in srgb, ${value} 100%, transparent)`
			const color = toHexColor(view.getComputedStyle(probe).color)
			if (color) colors[variable] = color
		}
		return colors
	})
}

/** Lets the browser reduce both variants of a theme to `#rrggbb[aa]`. Invalid colors are absent. */
export function resolveThemeColors(
	document: Document,
	source: ThemeSource,
): BySchemes<ResolvedColors> {
	return {
		light: resolveScheme(document, source, "light"),
		dark: resolveScheme(document, source, "dark"),
	}
}
