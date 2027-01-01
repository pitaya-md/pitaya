import type { ViewStyle } from "react-native"

import builtinThemes from "@/theme/builtinThemes.json"

export type ColorScheme = "light" | "dark"
export type BySchemes<T> = Record<ColorScheme, T>
export type MobileColors = Record<keyof typeof builtinThemes.light.colors, string>

/** One variant of a theme, as the Rust core answers it. */
export interface ThemeLook {
	name: string
	colors: MobileColors
	variables: Record<string, string>
	classes: string[]
	optionCss: string
}

/** What native screens draw with. */
export interface Palette {
	scheme: ColorScheme
	colors: MobileColors
	glass: Glass
	iconColors: { secondary: string; tint: string; label: string }
}

/** The core writes this file, so that the first screen has its colors before the core answers. */
export const BUILTIN_LOOKS: BySchemes<ThemeLook> = builtinThemes

function createGlass(colors: MobileColors) {
	return {
		control: {
			backgroundColor: colors.glassControl,
			boxShadow: `0 1px 2px ${colors.shadowNear}, 0 6px 20px -4px ${colors.shadowFar}`,
		},
		/** For the header, which cuts everything outside its buttons. */
		header: {
			backgroundColor: colors.fill,
		},
		menu: {
			backgroundColor: colors.glassMenu,
			boxShadow: `0 0 0 1px ${colors.glassHairline}, 0 18px 48px -8px ${colors.shadowDeep}`,
		},
		segment: {
			backgroundColor: colors.glassSegment,
			boxShadow: `0 2px 6px ${colors.shadow}`,
		},
	} satisfies Record<string, ViewStyle>
}

export type Glass = ReturnType<typeof createGlass>

export function createPalette(look: ThemeLook, scheme: ColorScheme): Palette {
	const { colors } = look
	return {
		scheme,
		colors,
		glass: createGlass(colors),
		iconColors: { secondary: colors.tertiaryLabel, tint: colors.tint, label: colors.label },
	}
}
