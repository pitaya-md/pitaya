import { Platform } from "react-native"
import { useSafeAreaInsets } from "react-native-safe-area-context"

import { useTabBarHidden } from "@/features/navigation/tabBarVisibility"

export const TAB_BAR_HEIGHT = 62
export const TAB_BAR_MARGIN = 14

export function useTabBarSpace(): number {
	const insets = useSafeAreaInsets()
	const hidden = useTabBarHidden()
	if (Platform.OS === "ios" || hidden) return 0
	return Math.max(insets.bottom, TAB_BAR_MARGIN) + TAB_BAR_HEIGHT
}
