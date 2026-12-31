import type { ThemeFamily } from "@pitaya/theme"
import { useSyncExternalStore } from "react"

import { themeStore } from "@/features/themes/themeStore"

const getFamilies = () => themeStore.getState().families

const getProblem = () => {
	const { selection } = themeStore.getState()
	return selection.kind === "builtin" ? (selection.problem ?? undefined) : undefined
}

export function useThemeFamilies(): readonly ThemeFamily[] {
	return useSyncExternalStore(themeStore.subscribe, getFamilies)
}

export function useThemeProblem(): string | undefined {
	return useSyncExternalStore(themeStore.subscribe, getProblem)
}
