import { getErrorMessage } from "@pitaya/core"
import { getPlatform } from "@pitaya/platform"
import { parseCommunityThemeManifest, type ThemeFamily } from "@pitaya/theme"

import {
	type BySchemes,
	communityThemeName,
	DEFAULT_THEME_FAMILY,
	type ThemeChoice,
} from "@/features/themes/themeModel"
import type { ThemeStore } from "@/features/themes/themeStore"

interface CommunityTheme {
	family: ThemeFamily
	sheetPaths: BySchemes<string>
}

const manifestFile = "pitaya.json"
/** What themes had before. Vaults have some that were made of themes of Obsidian. */
const earlierManifestFile = "manifest.json"

function readThemeManifest(root: string): Promise<string> {
	const { fs } = getPlatform()
	return fs
		.readFile(`${root}/${manifestFile}`)
		.catch((error: unknown) =>
			fs.readFile(`${root}/${earlierManifestFile}`).catch(() => Promise.reject(error)),
		)
}

async function readCommunityTheme(root: string): Promise<CommunityTheme | null> {
	try {
		const manifest = parseCommunityThemeManifest(await readThemeManifest(root))
		if (manifest.name === DEFAULT_THEME_FAMILY) {
			throw new Error(`"${DEFAULT_THEME_FAMILY}" is the name of the built-in theme`)
		}
		return {
			family: {
				name: manifest.name,
				displayName: manifest.displayName,
				darkTheme: communityThemeName(manifest.name, "dark"),
				lightTheme: communityThemeName(manifest.name, "light"),
			},
			sheetPaths: {
				dark: `${root}/${manifest.colorschemes.dark}`,
				light: `${root}/${manifest.colorschemes.light}`,
			},
		}
	} catch (error) {
		console.warn("[Community theme skipped]", { root, error })
		return null
	}
}

async function readCommunityThemes(themesDir: string): Promise<CommunityTheme[]> {
	const entries = await getPlatform()
		.fs.listDir(themesDir)
		.catch(() => [])
	const themes = await Promise.all(
		entries
			.filter((entry) => entry.isDir && !entry.name.startsWith("."))
			.map((entry) => readCommunityTheme(`${themesDir}/${entry.name}`)),
	)
	return themes.filter((theme): theme is CommunityTheme => theme !== null)
}

async function readSheets(paths: BySchemes<string>): Promise<BySchemes<string>> {
	const { fs } = getPlatform()
	const [light, dark] = await Promise.all([fs.readFile(paths.light), fs.readFile(paths.dark)])
	return { light, dark }
}

/** Reads a vault's themes into the store. Only the chosen theme's CSS is read. */
export function createThemeLoader(store: ThemeStore) {
	let themesDir: string | null = null
	let themes: Promise<CommunityTheme[]> = Promise.resolve([])
	let requested: string | null = null
	let revision = 0

	async function loadChosen(): Promise<void> {
		const { family } = store.getState().choice
		if (requested === family) return
		requested = family
		const current = ++revision
		const installed = await themes
		if (current !== revision) return
		store.dispatch({ type: "familiesRead", families: installed.map((theme) => theme.family) })
		if (family === DEFAULT_THEME_FAMILY) return
		const theme = installed.find((candidate) => candidate.family.name === family)
		if (!theme) {
			const problem = `The theme "${family}" is not installed in this vault.`
			store.dispatch({ type: "sourceUnavailable", problem })
			return
		}
		const { displayName } = theme.family
		try {
			const sheets = await readSheets(theme.sheetPaths)
			if (current !== revision) return
			store.dispatch({
				type: "sourceRead",
				source: { revision: current, family, displayName, sheets },
			})
		} catch (error) {
			if (current !== revision) return
			const problem = `${displayName} was not applied. ${getErrorMessage(error)}`
			store.dispatch({ type: "sourceUnavailable", problem })
		}
	}

	return {
		open(directory: string, choice: ThemeChoice): Promise<void> {
			store.dispatch({ type: "chosen", choice })
			if (directory !== themesDir) {
				themesDir = directory
				themes = readCommunityThemes(directory)
				requested = null
			}
			return loadChosen()
		},
		reload(): Promise<void> {
			if (!themesDir) return Promise.resolve()
			themes = readCommunityThemes(themesDir)
			requested = null
			return loadChosen()
		},
		close(): void {
			revision++
			themesDir = null
			requested = null
			store.dispatch({ type: "vaultClosed" })
		},
	}
}
