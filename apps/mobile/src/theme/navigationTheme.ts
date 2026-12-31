import { DarkTheme, DefaultTheme, type Theme } from "expo-router/react-navigation"

import type { Palette } from "@/theme/themeLook"

export function createNavigationTheme({ colors, scheme }: Palette): Theme {
	const base = scheme === "dark" ? DarkTheme : DefaultTheme
	return {
		...base,
		colors: {
			...base.colors,
			background: colors.background,
			border: colors.separator,
			card: colors.background,
			notification: colors.destructive,
			primary: colors.tint,
			text: colors.label,
		},
	}
}
