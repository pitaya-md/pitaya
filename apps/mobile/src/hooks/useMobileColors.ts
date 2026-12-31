import { useSyncExternalStore } from "react"

import { themeStore } from "@/features/themes/themeStore"
import type { Palette } from "@/theme/themeLook"

const getPalette = () => themeStore.getState().palette

export function useMobileColors(): Palette {
	return useSyncExternalStore(themeStore.subscribe, getPalette)
}
