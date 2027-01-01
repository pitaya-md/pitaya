import { getErrorMessage } from "@pitaya/core"
import { getPlatform } from "@pitaya/platform"
import { type AppearanceSettings, DEFAULT_APPEARANCE_SETTINGS } from "@pitaya/settings"

import {
	BUILTIN_THEME,
	DEFAULT_THEME_FAMILY,
	type ResolvedTheme,
	type ThemeFamily,
} from "@/features/themes/themeState"
import type { ThemeStore } from "@/features/themes/themeStore"
import { readThemeManifest, resolveTheme } from "@/platform/themes"

interface InstalledTheme extends ThemeFamily {
	manifest: string
	sheetPaths: { light: string; dark: string }
}

interface ThemeRequest {
	directory: string
	appearance: AppearanceSettings
}

/** Themes that were made of ones of Obsidian can still have the earlier file. */
function readManifestFile(root: string): Promise<string> {
	const { fs } = getPlatform()
	return fs
		.readFile(`${root}/pitaya.json`)
		.catch((error: unknown) =>
			fs.readFile(`${root}/manifest.json`).catch(() => Promise.reject(error)),
		)
}

async function readInstalledTheme(root: string): Promise<InstalledTheme | null> {
	try {
		const manifest = await readManifestFile(root)
		const { dark, displayName, light, name } = await readThemeManifest(manifest)
		if (name === DEFAULT_THEME_FAMILY) {
			throw new Error(`"${DEFAULT_THEME_FAMILY}" is the name of the built-in theme`)
		}
		const sheetPaths = { light: `${root}/${light}`, dark: `${root}/${dark}` }
		return { name, displayName, manifest, sheetPaths }
	} catch (error) {
		console.warn("[Community theme skipped]", { root, error })
		return null
	}
}

async function readInstalledThemes(directory: string): Promise<InstalledTheme[]> {
	const entries = await getPlatform()
		.fs.listDir(directory)
		.catch(() => [])
	const themes = await Promise.all(
		entries
			.filter((entry) => entry.isDir && !entry.name.startsWith("."))
			.map((entry) => readInstalledTheme(`${directory}/${entry.name}`)),
	)
	return themes.filter((theme): theme is InstalledTheme => theme !== null)
}

/** The defaults here differ from those of the core, where a default leaves the choice to the theme. */
function chosenAppearance(appearance: AppearanceSettings): string {
	const defaults: Record<string, unknown> = DEFAULT_APPEARANCE_SETTINGS
	const chosen = Object.entries(appearance).filter(([key, value]) => value !== defaults[key])
	return JSON.stringify(Object.fromEntries(chosen))
}

async function resolveBuiltin(
	appearance: AppearanceSettings,
	problem: string | null,
): Promise<ResolvedTheme> {
	const chosen = chosenAppearance(appearance)
	try {
		const json = await resolveTheme(chosen, null)
		return { json, appearance: chosen, manifest: null, sheets: null, problem }
	} catch (error) {
		console.warn("[Settings of the theme not applied]", error)
		return { ...BUILTIN_THEME, problem }
	}
}

async function resolveInstalled(
	{ manifest, sheetPaths }: InstalledTheme,
	appearance: AppearanceSettings,
): Promise<ResolvedTheme> {
	const { fs } = getPlatform()
	const [light, dark] = await Promise.all([
		fs.readFile(sheetPaths.light),
		fs.readFile(sheetPaths.dark),
	])
	const chosen = chosenAppearance(appearance)
	const json = await resolveTheme(chosen, { manifest, light, dark })
	return { json, appearance: chosen, manifest, sheets: { light, dark }, problem: null }
}

async function resolveChosen(
	installed: readonly InstalledTheme[],
	appearance: AppearanceSettings,
): Promise<ResolvedTheme> {
	if (appearance.theme === DEFAULT_THEME_FAMILY) return resolveBuiltin(appearance, null)
	const theme = installed.find((candidate) => candidate.name === appearance.theme)
	if (!theme) {
		const problem = `The theme "${appearance.theme}" is not installed in this vault.`
		return resolveBuiltin(appearance, problem)
	}
	try {
		return await resolveInstalled(theme, appearance)
	} catch (error) {
		const problem = `${theme.displayName} was not applied. ${getErrorMessage(error)}`
		return resolveBuiltin(appearance, problem)
	}
}

/** Keeps the store at the theme that the settings of the open vault ask for. */
export function createThemeLoader(store: ThemeStore) {
	let wanted: ThemeRequest | null = null
	let settled: ThemeRequest | null = null
	let themes: Promise<InstalledTheme[]> = Promise.resolve([])
	let following: Promise<void> | null = null

	/** One theme at a time, so a slider that moves does not leave a queue behind. */
	async function follow(): Promise<void> {
		while (wanted && wanted !== settled) {
			const request = wanted
			const installed = await themes
			const theme = await resolveChosen(installed, request.appearance)
			settled = request
			const isCurrent =
				wanted?.directory === request.directory &&
				wanted.appearance.theme === request.appearance.theme
			if (!isCurrent) continue
			store.dispatch({ type: "familiesRead", families: installed })
			store.dispatch({ type: "themeResolved", theme })
		}
	}

	function request(next: ThemeRequest): Promise<void> {
		wanted = next
		following ??= follow().finally(() => {
			following = null
		})
		return following
	}

	return {
		open(directory: string, appearance: AppearanceSettings): Promise<void> {
			store.dispatch({ type: "colorschemeChosen", colorscheme: appearance.colorscheme })
			if (directory === wanted?.directory && appearance === wanted.appearance) {
				return following ?? Promise.resolve()
			}
			if (directory !== wanted?.directory) themes = readInstalledThemes(directory)
			return request({ directory, appearance })
		},
		reload(): Promise<void> {
			if (!wanted) return Promise.resolve()
			themes = readInstalledThemes(wanted.directory)
			return request({ ...wanted })
		},
		close(): void {
			wanted = null
			settled = null
			store.dispatch({ type: "vaultClosed" })
		},
	}
}
