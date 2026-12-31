import { describe, expect, it } from "vitest"
import {
	generateCSSVariables,
	inkTheme,
	parseThemeColors,
	THEME_COLOR_VARIABLES,
	withThemeColors,
} from "../index"

function distinctColors(): Record<string, string> {
	return Object.fromEntries(
		THEME_COLOR_VARIABLES.map((variable, index) => [
			variable,
			`#${(index + 1).toString(16).padStart(6, "0")}`,
		]),
	)
}

describe("theme colors", () => {
	it("puts every color on the token that generates the same variable", () => {
		const input = distinctColors()
		const parsed = parseThemeColors(input)
		if (!parsed.ok) throw new Error(parsed.invalid.join())

		const tokens = withThemeColors(inkTheme, parsed.colors)

		expect(tokens.semantic.bg.primary).toBe(input["--bg-primary"])
		expect(tokens.component.sidebarGuide).toBe(input["--sidebar-tree-guide"])
		expect(generateCSSVariables({ ...inkTheme, tokens })).toMatchObject(input)
		expect(tokens.sizing).toEqual(inkTheme.tokens.sizing)
	})

	it.each([
		["a named color", "red"],
		["short hex", "#fff"],
		["a function", "rgb(1, 2, 3)"],
		["trailing CSS", "#ffffff;}"],
		["a trailing newline", "#ffffff\n"],
		["a number", 7],
		["nothing", undefined],
	])("rejects the whole set when one value is %s", (_name, value) => {
		expect(parseThemeColors({ ...distinctColors(), "--bg-hover": value })).toEqual({
			ok: false,
			invalid: ["--bg-hover"],
		})
	})

	it("ignores keys it does not know and rejects input that is not an object", () => {
		const parsed = parseThemeColors({ ...distinctColors(), "--unknown": "url(x)" })
		expect(parsed.ok && "--unknown" in parsed.colors).toBe(false)
		expect(parsed.ok).toBe(true)
		expect(parseThemeColors("#ffffff").ok).toBe(false)
		expect(parseThemeColors(null).ok).toBe(false)
	})
})
