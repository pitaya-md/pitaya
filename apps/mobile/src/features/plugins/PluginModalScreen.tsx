import { router, Stack, useLocalSearchParams } from "expo-router"
import { useEffect } from "react"
import { Platform, ScrollView, StyleSheet } from "react-native"

import { HeaderIconButton } from "@/components/ui/HeaderIconButton"
import { readParam } from "@/features/history/useVersionHistory"
import { ShownPluginView } from "@/features/plugins/PluginView"
import { PluginText } from "@/features/plugins/PluginViewNodes"
import { forgetShown, getPlugins, usePlugins } from "@/features/plugins/pluginsStore"
import { useMobileColors } from "@/hooks/useMobileColors"
import { hidePluginView } from "@/platform/plugins"

const IS_IOS = Platform.OS === "ios"

function close(): void {
	if (router.canGoBack()) router.back()
}

export function PluginModalScreen() {
	const params = useLocalSearchParams<{ modalId?: string | string[] }>()
	const modalId = readParam(params.modalId)
	const modal = usePlugins(({ modals }) => modals.find(({ id }) => id === modalId))
	const { colors } = useMobileColors()
	const open = Boolean(modal)

	useEffect(() => {
		if (!open) close()
	}, [open])

	useEffect(
		() => () => {
			const left = getPlugins().modals.find(({ id }) => id === modalId)
			if (!left) return
			forgetShown(left.id)
			if (left.kind === "text") return
			hidePluginView(left.plugin, left.id).catch((error: unknown) =>
				console.error("[Plugin view]", error),
			)
		},
		[modalId],
	)

	if (!modal) return null

	return (
		<>
			<Stack.Screen
				options={{
					headerRight: IS_IOS
						? undefined
						: () => (
								<HeaderIconButton
									accessibilityLabel="Done"
									icon={{ name: "check", sf: "checkmark" }}
									onPress={close}
								/>
							),
					title: modal.title,
				}}
			/>
			{IS_IOS ? (
				<Stack.Toolbar placement="right">
					<Stack.Toolbar.Button onPress={close}>Done</Stack.Toolbar.Button>
				</Stack.Toolbar>
			) : null}
			<ScrollView
				contentContainerStyle={styles.content}
				contentInsetAdjustmentBehavior="automatic"
				keyboardShouldPersistTaps="handled"
				style={{ backgroundColor: colors.background }}
			>
				{modal.kind === "text" ? (
					<PluginText content={modal.content} />
				) : (
					<ShownPluginView plugin={modal.plugin} shown={modal.id} />
				)}
			</ScrollView>
		</>
	)
}

const styles = StyleSheet.create({
	content: {
		gap: 12,
		padding: 16,
	},
})
