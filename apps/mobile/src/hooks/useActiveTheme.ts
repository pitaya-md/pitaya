import type { Theme } from "@pitaya/theme"
import { useSyncExternalStore } from "react"

import { themeStore } from "@/features/themes/themeStore"

const getActiveTheme = () => themeStore.getState().theme

export function useActiveTheme(): Theme {
	return useSyncExternalStore(themeStore.subscribe, getActiveTheme)
}
