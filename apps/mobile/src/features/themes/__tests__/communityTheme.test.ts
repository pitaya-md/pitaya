import { initPlatform, type Platform } from "@pitaya/platform"
import { DEFAULT_APPEARANCE_SETTINGS } from "@pitaya/settings"
import { inkTheme, paperTheme, THEME_COLOR_VARIABLES } from "@pitaya/theme"
import { beforeEach, describe, expect, it, vi } from "vitest"

import { createThemeLoader } from "@/features/themes/communityThemes"
import { createThemeSheet } from "@/features/themes/themeSheet"
import { createThemeStore, type ThemeStorage } from "@/features/themes/themeStore"
import { createMobileColors } from "@/theme/colors"

const themesDir = "/mobile-vaults/v1/.pitaya/themes"
const files = new Map<string, string>()

function installTheme(name: string, css = { light: "/* light */", dark: "/* dark */" }): void {
	const manifest = {
		id: name,
		name,
		displayName: name.toUpperCase(),
		author: "Test",
		version: "1.0.0",
		colorschemes: { light: "light.css", dark: "dark.css" },
	}
	files.set(`${themesDir}/${name}/manifest.json`, JSON.stringify(manifest))
	files.set(`${themesDir}/${name}/light.css`, css.light)
	files.set(`${themesDir}/${name}/dark.css`, css.dark)
}

function resolved(light: string, dark: string) {
	const fill = (color: string) =>
		Object.fromEntries(THEME_COLOR_VARIABLES.map((variable) => [variable, color]))
	return { light: fill(light), dark: fill(dark) }
}

function createStorage(initial: string | null = null): ThemeStorage & { content: string | null } {
	return {
		content: initial,
		read() {
			return this.content === null ? null : JSON.parse(this.content)
		},
		write(snapshot) {
			this.content = snapshot
		},
	}
}

function launch(storage = createStorage(), systemScheme: "light" | "dark" = "light") {
	const store = createThemeStore()
	store.restore(storage, systemScheme)
	const loader = createThemeLoader(store)
	const answerWebView = (colors: unknown) => {
		const { selection } = store.getState()
		if (selection.kind !== "community") throw new Error("The WebView was not asked for colors")
		store.dispatch({ type: "colorsResolved", revision: selection.source.revision, colors })
	}
	const background = () => createMobileColors(store.getState().theme).background
	const sheet = () => createThemeSheet(store.getState(), { ...DEFAULT_APPEARANCE_SETTINGS })
	return { store, loader, answerWebView, background, sheet, storage }
}

const paperBackground = createMobileColors(paperTheme).background
const inkBackground = createMobileColors(inkTheme).background

beforeEach(() => {
	files.clear()
	vi.spyOn(console, "warn").mockImplementation(() => {})
	initPlatform({
		fs: {
			async readFile(path: string) {
				const content = files.get(path)
				if (content === undefined) throw new Error(`Missing ${path}`)
				return content
			},
			async listDir(path: string) {
				const names = new Set(
					[...files.keys()]
						.filter((file) => file.startsWith(`${path}/`))
						.map((file) => file.slice(path.length + 1).split("/")[0] ?? ""),
				)
				return [...names].map((name) => ({ name, path: `${path}/${name}`, isDir: true }))
			},
		},
	} as unknown as Platform)
})

describe("a community theme on native screens", () => {
	it("shows the colors the WebView resolved and follows light and dark", async () => {
		installTheme("warm", { light: "light css", dark: "dark css" })
		const app = launch()
		await app.loader.open(themesDir, { family: "warm", colorscheme: "system" })
		expect(app.sheet()).toMatchObject({ css: "light css", scheme: "light" })
		expect(app.background()).toBe(paperBackground)

		app.answerWebView(resolved("#fff1c7", "#1d2021"))
		expect(app.background()).toBe("#fff1c7")
		expect(app.sheet()).toMatchObject({ name: "warm-light", css: "light css" })

		app.store.dispatch({ type: "systemSchemeChanged", scheme: "dark" })
		expect(app.background()).toBe("#1d2021")
		expect(app.sheet()).toMatchObject({ name: "warm-dark", scheme: "dark", css: "dark css" })

		await app.loader.open(themesDir, { family: "warm", colorscheme: "light" })
		expect(app.background()).toBe("#fff1c7")
	})

	it("starts with the last resolved colors and never shows the built-in theme", async () => {
		installTheme("warm")
		const first = launch()
		await first.loader.open(themesDir, { family: "warm", colorscheme: "dark" })
		first.answerWebView(resolved("#fff1c7", "#1d2021"))

		const next = launch(createStorage(first.storage.content), "light")
		const shown = [next.background()]
		next.store.subscribe(() => shown.push(next.background()))
		await next.loader.open(themesDir, { family: "warm", colorscheme: "dark" })
		next.answerWebView(resolved("#fff1c7", "#1d2021"))

		expect(new Set(shown)).toEqual(new Set(["#1d2021"]))
	})

	it("starts in the saved color scheme with the built-in theme", async () => {
		const first = launch()
		await first.loader.open(themesDir, { family: "default", colorscheme: "dark" })
		expect(launch(createStorage(first.storage.content), "light").background()).toBe(inkBackground)
	})

	it("returns to the built-in theme, and says why, when a value is invalid", async () => {
		installTheme("warm", { light: "light css", dark: "dark css" })
		const app = launch()
		await app.loader.open(themesDir, { family: "warm", colorscheme: "light" })
		app.answerWebView(resolved("#fff1c7", "#1d2021"))

		const colors = resolved("#fff1c7", "#1d2021")
		colors.dark["--bg-hover"] = "red;} body { display: none"
		app.answerWebView(colors)

		expect(app.background()).toBe(paperBackground)
		expect(app.sheet()).toMatchObject({ name: "paper", css: "" })
		expect(app.store.getState().selection).toEqual({
			kind: "builtin",
			problem: "WARM was not applied. These variables are not valid colors: --bg-hover (dark).",
		})
		expect(launch(createStorage(app.storage.content)).background()).toBe(paperBackground)
	})

	it("returns to the built-in theme when the theme is removed", async () => {
		installTheme("warm")
		const app = launch()
		await app.loader.open(themesDir, { family: "warm", colorscheme: "light" })
		app.answerWebView(resolved("#fff1c7", "#1d2021"))

		files.clear()
		await app.loader.reload()

		expect(app.background()).toBe(paperBackground)
		expect(app.store.getState().families.map((family) => family.name)).toEqual(["default"])
		expect(app.store.getState().selection).toMatchObject({
			problem: 'The theme "warm" is not installed in this vault.',
		})
	})

	it("returns to the built-in theme when a stylesheet cannot be read", async () => {
		installTheme("warm")
		files.delete(`${themesDir}/warm/dark.css`)
		const app = launch()
		await app.loader.open(themesDir, { family: "warm", colorscheme: "light" })
		expect(app.store.getState().selection.kind).toBe("builtin")
	})

	it("ignores colors resolved from CSS that has been replaced", async () => {
		installTheme("warm")
		installTheme("cold")
		const app = launch()
		await app.loader.open(themesDir, { family: "warm", colorscheme: "light" })
		const { selection } = app.store.getState()
		const stale = selection.kind === "community" ? selection.source.revision : -1
		await app.loader.open(themesDir, { family: "cold", colorscheme: "light" })

		app.store.dispatch({
			type: "colorsResolved",
			revision: stale,
			colors: resolved("#fff1c7", "#1d2021"),
		})

		expect(app.background()).toBe(paperBackground)
	})

	it("keeps the current colors on screen while an updated theme is resolved", async () => {
		installTheme("warm")
		const app = launch()
		await app.loader.open(themesDir, { family: "warm", colorscheme: "light" })
		app.answerWebView(resolved("#fff1c7", "#1d2021"))

		installTheme("warm", { light: "new light", dark: "new dark" })
		await app.loader.reload()
		expect(app.background()).toBe("#fff1c7")
		expect(app.sheet().css).toBe("new light")

		app.answerWebView(resolved("#ffeeee", "#1d2021"))
		expect(app.background()).toBe("#ffeeee")
	})

	it.each([
		["damaged colors", { choice: { family: "warm", colorscheme: "dark" }, colors: { dark: {} } }],
		["an unknown shape", { choice: 3 }],
		["nothing", null],
	])("starts with the built-in theme when the saved file holds %s", (_name, saved) => {
		const background = launch(createStorage(JSON.stringify(saved)), "dark").background()
		expect(background).toBe(inkBackground)
	})
})
