// @vitest-environment jsdom
import { describe, expect, it } from "vitest"

import { applyThemeSheet } from "@/features/themes/themeDom"
import { createThemeSheet } from "@/features/themes/themeSheet"
import { createThemeState } from "@/features/themes/themeState"

const sheet = createThemeSheet(createThemeState(null, "dark"))

describe("a theme inside a WebView", () => {
	it("keeps what the core settled on over the CSS of the theme, and replaces the last theme", () => {
		applyThemeSheet(document, {
			...sheet,
			name: "warm-dark",
			classes: ["option-wide"],
			variables: { "--editor-font-size": "18px" },
			css: "body { --editor-font-size: 30px; --own: 3px }",
		})
		const read = (name: string) => getComputedStyle(document.body).getPropertyValue(name)
		expect(document.body.className).toBe("theme-warm-dark option-wide")
		expect(read("--editor-font-size")).toBe("18px")
		expect(read("--own")).toBe("3px")

		applyThemeSheet(document, sheet)
		expect(document.body.className).toBe("theme-ink")
		expect(document.body.dataset.themeScheme).toBe("dark")
		expect(read("--own")).toBe("")
		expect(read("--bg-primary")).toBe(sheet.variables["--bg-primary"])
		expect(document.head.querySelectorAll("style")).toHaveLength(1)
	})
})
