import { useRoute } from "expo-router"
import { navigationRef } from "expo-router/build/global-state/navigationRef"
import { useEffect, useSyncExternalStore } from "react"

import { topTabRouteKey } from "@/features/navigation/routes"

const listeners = new Set<() => void>()
const routesWithoutTabBar = new Set<string>()

function notify(): void {
	for (const listener of listeners) listener()
}

function subscribe(listener: () => void): () => void {
	listeners.add(listener)
	const stopNavigation = navigationRef.addListener("state", listener)
	return () => {
		listeners.delete(listener)
		stopNavigation()
	}
}

function getHidden(): boolean {
	const key = topTabRouteKey()
	return key !== undefined && routesWithoutTabBar.has(key)
}

export function useTabBarHidden(): boolean {
	return useSyncExternalStore(subscribe, getHidden, getHidden)
}

/** Holds for the screen, so a sheet above it does not bring the tabs back. */
export function useHideTabBar(): void {
	const { key } = useRoute()
	useEffect(() => {
		routesWithoutTabBar.add(key)
		notify()
		return () => {
			routesWithoutTabBar.delete(key)
			notify()
		}
	}, [key])
}
