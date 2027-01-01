import type { ThemeManifest } from "../../modules/pitaya-core"
import { askCore } from "./core"

export interface ThemeFiles {
	manifest: string
	light: string
	dark: string
}

export function readThemeManifest(source: string): Promise<ThemeManifest> {
	return askCore((core) => core.readThemeManifest(source))
}

/** Both variants as JSON, with what `appearance` of `app.json`, also JSON, changes in them. */
export function resolveTheme(appearance: string, files: ThemeFiles | null): Promise<string> {
	return askCore((core) =>
		files
			? core.communityThemes(appearance, files.manifest, files.light, files.dark)
			: core.builtinThemes(appearance),
	)
}
