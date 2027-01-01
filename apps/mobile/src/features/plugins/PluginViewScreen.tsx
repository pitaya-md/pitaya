import { Stack, useLocalSearchParams } from "expo-router"
import { useMemo } from "react"
import { ScrollView, StyleSheet, Text } from "react-native"

import { PluginView } from "@/features/plugins/PluginView"
import { pluginViews, usePlugins } from "@/features/plugins/pluginsStore"
import { useMobileColors } from "@/hooks/useMobileColors"

export function PluginViewScreen() {
	const { viewKey } = useLocalSearchParams<{ viewKey?: string }>()
	const plugins = usePlugins((store) => store.plugins)
	const view = useMemo(
		() => pluginViews(plugins).find(({ key }) => key === viewKey),
		[plugins, viewKey],
	)
	const { colors } = useMobileColors()

	return (
		<ScrollView
			contentContainerStyle={styles.content}
			contentInsetAdjustmentBehavior="automatic"
			keyboardShouldPersistTaps="handled"
			style={{ backgroundColor: colors.background }}
		>
			<Stack.Screen options={{ title: view?.label ?? "Plugin" }} />
			{view ? (
				<PluginView key={view.key} plugin={view.plugin} view={view.id} />
			) : (
				<Text style={[styles.message, { color: colors.secondaryLabel }]}>
					This plugin view is not available. Enable its plugin in Settings.
				</Text>
			)}
		</ScrollView>
	)
}

const styles = StyleSheet.create({
	content: {
		gap: 12,
		padding: 16,
	},
	message: {
		fontSize: 15,
		lineHeight: 20,
		textAlign: "center",
	},
})
