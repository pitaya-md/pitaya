import { useEffect } from "react"

import type { ColorScheme } from "@/theme/themeLook"
import { PitayaNative } from "../../modules/pitaya-native"

/** React Native colors the bar once, when the app opens, so a later change of theme needs this. */
export function useSystemNavigationBar(scheme: ColorScheme): void {
	useEffect(() => {
		PitayaNative?.setNavigationBarDark?.(scheme === "dark").catch((error: unknown) => {
			console.error("[Pitaya Mobile] navigation bar color failed", error)
		})
	}, [scheme])
}
