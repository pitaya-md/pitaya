import { useSyncExternalStore } from "react"

import type { ThemeFamily } from "@/features/themes/themeState"
import { themeStore } from "@/features/themes/themeStore"

const getFamilies = () => themeStore.getState().families

const getProblem = () => themeStore.getState().problem ?? undefined

export function useThemeFamilies(): readonly ThemeFamily[] {
	return useSyncExternalStore(themeStore.subscribe, getFamilies)
}

export function useThemeProblem(): string | undefined {
	return useSyncExternalStore(themeStore.subscribe, getProblem)
}
