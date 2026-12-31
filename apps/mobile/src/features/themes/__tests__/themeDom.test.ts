// @vitest-environment jsdom
import { DEFAULT_APPEARANCE_SETTINGS } from "@pitaya/settings"
import { inkTheme, paperTheme } from "@pitaya/theme"
import { describe, expect, it } from "vitest"

import { applyThemeSheet, resolveThemeColors } from "@/features/themes/themeDom"
import { createThemeState } from "@/features/themes/themeModel"
import { createThemeSheet } from "@/features/themes/themeSheet"

const sheet = createThemeSheet(createThemeState(null, "dark"), { ...DEFAULT_APPEARANCE_SETTINGS })

function source(css: string) {
	return { revision: 1, family: "warm", displayName: "Warm", sheets: { light: css, dark: css } }
}

describe("a theme inside a WebView", () => {
	it("resolves each variant from its own class over the built-in values", () => {
		const colors = resolveThemeColors(
			document,
			source(`
				:root { --bg-primary: rgb(251 241 199); }
				body.theme-warm-dark { --bg-primary: #1d2021; --accent: rgba(250, 189, 47, 0.5); }
			`),
		)
		expect(colors.light["--bg-primary"]).toBe("#fbf1c7")
		expect(colors.dark["--bg-primary"]).toBe("#1d2021")
		expect(colors.dark["--accent"]).toBe("#fabd2f80")
		expect(colors.light["--text-primary"]).toBe(paperTheme.tokens.semantic.text.primary)
		expect(colors.dark["--text-primary"]).toBe(inkTheme.tokens.semantic.text.primary)
		expect(document.querySelector("iframe")).toBeNull()
	})

	it("leaves out values that are not colors and is not misled by the theme's own rules", () => {
		const { dark } = resolveThemeColors(
			document,
			source("* { color: red !important } :root { --bg-hover: banana; --link: #00ff00 }"),
		)
		expect(dark).not.toHaveProperty("--bg-hover")
		expect(dark["--link"]).toBe("#00ff00")
	})

	it("replaces the previous theme and keeps user settings stronger than theme CSS", () => {
		applyThemeSheet(document, {
			...sheet,
			name: "warm-dark",
			css: "body { --editor-font-size: 30px; --radius: 3px }",
			overrides: { "--editor-font-size": "18px" },
		})
		const read = (name: string) => getComputedStyle(document.body).getPropertyValue(name)
		expect(document.body.className).toBe("theme-warm-dark")
		expect(read("--editor-font-size")).toBe("18px")
		expect(read("--radius")).toBe("3px")

		applyThemeSheet(document, sheet)
		expect(document.body.className).toBe("theme-ink")
		expect(document.body.dataset.themeScheme).toBe("dark")
		expect(document.body.style.getPropertyValue("--editor-font-size")).toBe("")
		expect(document.head.querySelectorAll("style")).toHaveLength(1)
	})
})
