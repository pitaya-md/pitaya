import { initPlatform, type Platform } from "@pitaya/platform"
import { beforeEach, describe, expect, it, vi } from "vitest"

import { createThemeLoader } from "@/features/themes/themeLoader"
import { createThemeSheet } from "@/features/themes/themeSheet"
import { createThemeStore, type ThemeStorage } from "@/features/themes/themeStore"
import { BUILTIN_LOOKS } from "@/theme/themeLook"
import type { AppearanceSettings } from "@/platform/settings"

const defaultAppearance: AppearanceSettings = {
	theme: "default",
	themeOptions: {},
	colorscheme: "system",
	accentColor: "#fb7185",
	uiFontFamily: "System Default",
	editorFontFamily: "System Default",
	headingFontFamily: "System Default",
	editorFontSize: 16,
	lineHeight: 1.57,
}
const themesDir = "/mobile-vaults/v1/.pitaya/themes"
const files = new Map<string, string>()
const core = vi.hoisted(() => ({ asked: [] as Record<string, unknown>[] }))

/** Stands for the core: the stylesheets of these tests hold only the color of the background. */
vi.mock("@/platform/themes", async () => {
	const { BUILTIN_LOOKS: looks } = await import("@/theme/themeLook")
	return {
		async readThemeManifest(source: string) {
			return JSON.parse(source)
		},
		async resolveTheme(
			appearance: string,
			theme: { manifest: string; light: string; dark: string } | null,
		) {
			core.asked.push(JSON.parse(appearance))
			if (!theme) return JSON.stringify(looks)
			const { name } = JSON.parse(theme.manifest)
			const look = (scheme: "light" | "dark") => {
				if (theme[scheme] === "broken") throw new Error("The core failed.")
				const colors = { ...looks[scheme].colors, background: theme[scheme] }
				return { ...looks[scheme], name: `${name}-${scheme}`, colors }
			}
			return JSON.stringify({ light: look("light"), dark: look("dark") })
		},
	}
})

function installTheme(name: string, css = { light: "#fff1c7", dark: "#1d2021" }): void {
	const manifest = { name, displayName: name.toUpperCase(), light: "light.css", dark: "dark.css" }
	files.set(`${themesDir}/${name}/pitaya.json`, JSON.stringify(manifest))
	files.set(`${themesDir}/${name}/light.css`, css.light)
	files.set(`${themesDir}/${name}/dark.css`, css.dark)
}

function createStorage(saved: unknown = null): ThemeStorage & { saved: unknown } {
	return {
		saved,
		read() {
			return this.saved
		},
		write(snapshot) {
			this.saved = snapshot
		},
	}
}

function launch(storage = createStorage(), systemScheme: "light" | "dark" = "light") {
	const store = createThemeStore()
	store.restore(storage, systemScheme)
	const loader = createThemeLoader(store)
	const open = (appearance: Partial<AppearanceSettings>) =>
		loader.open(themesDir, { ...defaultAppearance, ...appearance })
	const background = () => store.getState().palette.colors.background
	const sheet = () => createThemeSheet(store.getState())
	return { store, loader, open, background, sheet, storage }
}

const paperBackground = BUILTIN_LOOKS.light.colors.background
const inkBackground = BUILTIN_LOOKS.dark.colors.background

beforeEach(() => {
	files.clear()
	core.asked.length = 0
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

describe("the theme of the vault", () => {
	it("reaches native screens and WebViews together and follows light and dark", async () => {
		installTheme("warm")
		const app = launch()
		await app.open({ theme: "warm" })
		expect(app.background()).toBe("#fff1c7")
		expect(app.sheet()).toMatchObject({ name: "warm-light", scheme: "light" })
		expect(app.sheet().css).toContain("#fff1c7")

		app.store.dispatch({ type: "systemSchemeChanged", scheme: "dark" })
		expect(app.background()).toBe("#1d2021")
		expect(app.sheet()).toMatchObject({ name: "warm-dark", scheme: "dark" })

		await app.open({ theme: "warm", colorscheme: "light" })
		expect(app.background()).toBe("#fff1c7")
	})

	it("starts with what the last launch showed and never shows the built-in theme", async () => {
		installTheme("warm")
		const first = launch()
		await first.open({ theme: "warm", colorscheme: "dark" })

		const next = launch(createStorage(first.storage.saved))
		const shown = [next.background()]
		next.store.subscribe(() => shown.push(next.background()))
		await next.open({ theme: "warm", colorscheme: "dark" })

		expect(new Set(shown)).toEqual(new Set(["#1d2021"]))
	})

	it("ends at the last of many changes without resolving each of them", async () => {
		installTheme("warm")
		installTheme("cold", { light: "#eef4ff", dark: "#10141c" })
		const app = launch()
		void app.open({ theme: "warm" })
		for (let size = 13; size < 23; size++) void app.open({ theme: "cold", editorFontSize: size })
		await app.open({ theme: "cold", editorFontSize: 23 })
		expect(app.background()).toBe("#eef4ff")
		expect(core.asked.length).toBeLessThan(4)
		expect(core.asked.at(-1)).toMatchObject({ theme: "cold", editorFontSize: 23 })
	})

	it("does not come back when the vault closes while it is read", async () => {
		installTheme("warm")
		const app = launch()
		const opening = app.open({ theme: "warm" })
		app.loader.close()
		await opening
		expect(app.background()).toBe(paperBackground)
	})

	it("reads an updated theme again", async () => {
		installTheme("warm")
		const app = launch()
		await app.open({ theme: "warm" })
		installTheme("warm", { light: "#ffeeee", dark: "#1d2021" })
		await app.loader.reload()
		expect(app.background()).toBe("#ffeeee")
	})

	it("gives way to the built-in theme, and says why", async () => {
		installTheme("warm")
		const app = launch()
		await app.open({ theme: "warm" })

		installTheme("warm", { light: "#fff1c7", dark: "broken" })
		await app.loader.reload()
		expect(app.background()).toBe(paperBackground)
		expect(app.sheet()).toMatchObject({ name: "paper", css: "" })
		expect(app.store.getState().problem).toBe("WARM was not applied. The core failed.")

		files.clear()
		await app.loader.reload()
		expect(app.store.getState().families.map((family) => family.name)).toEqual(["default"])
		expect(app.store.getState().problem).toBe('The theme "warm" is not installed in this vault.')
	})

	it.each([
		["of another version", { colorscheme: "dark", json: '{"light":{},"dark":{}}' }],
		["damaged", { colorscheme: "dark", json: "{" }],
		["unknown", 3],
		["missing", null],
	])("starts with the built-in theme when the saved one is %s", (_name, saved) => {
		expect(launch(createStorage(saved), "dark").background()).toBe(inkBackground)
	})
})
