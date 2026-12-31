import { Stack } from "expo-router"
import type { ComponentProps } from "react"
import { Platform } from "react-native"

import { useMobileColors } from "@/hooks/useMobileColors"

/** On Android the bar follows the theme of the system, so the colors of the app are given to it. */
export function SearchBar(props: ComponentProps<typeof Stack.SearchBar>) {
	const { colors } = useMobileColors()
	const appColors =
		Platform.OS === "android"
			? {
					headerIconColor: colors.label,
					hintTextColor: colors.secondaryLabel,
					textColor: colors.label,
				}
			: null
	return <Stack.SearchBar {...appColors} {...props} />
}
