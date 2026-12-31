import { createContext, type ReactNode, useContext } from "react"
import { StyleSheet, View, type ViewStyle } from "react-native"

import { useMobileColors } from "@/hooks/useMobileColors"

export const HEADER_GLASS_MARGIN = 4

const InsideHeaderActions = createContext(false)

export function useHeaderButtonGlass(): ViewStyle | undefined {
	const { glass } = useMobileColors()
	return useContext(InsideHeaderActions)
		? undefined
		: { ...glass.header, margin: HEADER_GLASS_MARGIN }
}

export function HeaderActions({ children }: { children: ReactNode }) {
	const { glass } = useMobileColors()
	return (
		<InsideHeaderActions value={true}>
			<View style={[styles.actions, glass.header]}>{children}</View>
		</InsideHeaderActions>
	)
}

const styles = StyleSheet.create({
	actions: {
		alignItems: "center",
		borderRadius: 22,
		margin: HEADER_GLASS_MARGIN,
		flexDirection: "row",
		paddingHorizontal: 2,
	},
})
