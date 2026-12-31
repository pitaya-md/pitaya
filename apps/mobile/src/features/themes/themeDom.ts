import type { ThemeSheet } from "@/features/themes/themeSheet"

const STYLE_ID = "pitaya-theme"
const THEME_CLASS = /^(?:theme|option)-/

function buildStylesheet({ css, variables }: ThemeSheet): string {
	const declarations = Object.entries(variables).map(([name, value]) => `${name}: ${value};`)
	return `:root {\n${declarations.join("\n")}\n}\n${css}`
}

function setThemeClasses(body: HTMLElement, { classes, name, scheme }: ThemeSheet): void {
	const previous = Array.from(body.classList).filter((className) => THEME_CLASS.test(className))
	body.classList.remove(...previous)
	body.classList.add(`theme-${name}`, ...classes)
	body.dataset.themeScheme = scheme
}

function setVariables(body: HTMLElement, variables: Record<string, string>): void {
	for (const name of Array.from(body.style)) {
		if (name.startsWith("--") && !(name in variables)) body.style.removeProperty(name)
	}
	for (const [name, value] of Object.entries(variables)) {
		body.style.setProperty(name, value, "important")
	}
}

/** Styles the page with the theme's own CSS, under the variables that native screens have too. */
export function applyThemeSheet(document: Document, sheet: ThemeSheet): void {
	let style = document.getElementById(STYLE_ID)
	if (!style) {
		style = document.createElement("style")
		style.id = STYLE_ID
		document.head.append(style)
	}
	const css = buildStylesheet(sheet)
	if (style.textContent !== css) style.textContent = css
	setThemeClasses(document.body, sheet)
	setVariables(document.body, sheet.variables)
}
