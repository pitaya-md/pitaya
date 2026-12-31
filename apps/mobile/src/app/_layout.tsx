import { ThemeProvider } from "expo-router/react-navigation"
import { StatusBar } from "expo-status-bar"
import { useMemo } from "react"
import { StyleSheet } from "react-native"
import { GestureHandlerRootView } from "react-native-gesture-handler"

import { initializeMobileHost } from "@/bootstrap/mobileHost"
import { AppGate } from "@/features/layout/AppGate"
import { useMobileColors } from "@/hooks/useMobileColors"
import { useSystemNavigationBar } from "@/hooks/useSystemNavigationBar"
import { useThemeColorScheme } from "@/hooks/useThemeColorScheme"
import { createNavigationTheme } from "@/theme/navigationTheme"

initializeMobileHost()

export default function RootLayout() {
	useThemeColorScheme()
	const palette = useMobileColors()
	const { colors, scheme } = palette
	useSystemNavigationBar(scheme)
	const navigationTheme = useMemo(() => createNavigationTheme(palette), [palette])

	return (
		<ThemeProvider value={navigationTheme}>
			<GestureHandlerRootView style={[styles.root, { backgroundColor: colors.background }]}>
				<AppGate />
				<StatusBar style={scheme === "dark" ? "light" : "dark"} />
			</GestureHandlerRootView>
		</ThemeProvider>
	)
}

const styles = StyleSheet.create({
	root: {
		flex: 1,
	},
})
