import type { AppearanceSettings } from "@pitaya/settings"
import type { ThemeFamily } from "@pitaya/theme"

import type { SettingsOption } from "@/features/settings/settingsControlTypes"
import { DEFAULT_THEME_FAMILY } from "@/features/themes/themeModel"

type ColorSchemeSetting = AppearanceSettings["colorscheme"]

export const COLOR_SCHEME_LABELS: Record<ColorSchemeSetting, string> = {
	dark: "Dark",
	light: "Light",
	system: "System",
}

export const COLOR_SCHEME_OPTIONS: SettingsOption<ColorSchemeSetting>[] = [
	{ label: COLOR_SCHEME_LABELS.light, value: "light" },
	{ label: COLOR_SCHEME_LABELS.dark, value: "dark" },
	{ label: COLOR_SCHEME_LABELS.system, value: "system" },
]

export function themeFamilyOptions(families: readonly ThemeFamily[]): SettingsOption<string>[] {
	return families.map((family) => ({ label: family.displayName, value: family.name }))
}

export function selectedThemeFamily(families: readonly ThemeFamily[], theme: string): string {
	return families.some((family) => family.name === theme) ? theme : DEFAULT_THEME_FAMILY
}
