import { useEffect, useSyncExternalStore } from "react"
import { Appearance } from "react-native"

import { themeStore } from "@/features/themes/themeStore"

const getColorschemeChoice = () => themeStore.getState().choice.colorscheme

export function useThemeColorScheme(): void {
	const colorscheme = useSyncExternalStore(themeStore.subscribe, getColorschemeChoice)

	useEffect(() => {
		Appearance.setColorScheme?.(colorscheme === "system" ? "unspecified" : colorscheme)
	}, [colorscheme])
}
