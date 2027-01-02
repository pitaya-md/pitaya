import { useVaultStore } from "@pitaya/core"
import { Stack } from "expo-router"
import { ActivityIndicator, StyleSheet, Text, View } from "react-native"

import { SharedItemsHost } from "@/features/capture/SharedItemsHost"
import { ToastHost } from "@/features/feedback/ToastHost"
import { FileExplorerHost } from "@/features/file-explorer/FileExplorerHost"
import {
	formSheetOptions,
	fullScreenFormOptions,
	fullScreenOrSheetOptions,
} from "@/features/navigation/sheetPresentation"
import { useStartHold } from "@/features/onboarding/startHold"
import { PluginModalHost } from "@/features/plugins/PluginModalHost"
import { WorkspaceHost } from "@/features/workspace/WorkspaceHost"
import { useMobileColors } from "@/hooks/useMobileColors"
import { useMobileRuntime } from "@/hooks/useMobileRuntime"

const NESTED_STACK = { headerShown: false }

export function AppGate() {
	const { ready } = useMobileRuntime()
	const { colors, scheme } = useMobileColors()
	const vault = useVaultStore((state) => state.vault)
	const holdingStart = useStartHold()
	const inVault = vault !== null && !holdingStart

	if (!ready) {
		return (
			<View style={[styles.loading, { backgroundColor: colors.background }]}>
				<ActivityIndicator color={colors.tint} />
				<Text style={[styles.loadingText, { color: colors.secondaryLabel }]}>Opening Pitaya</Text>
			</View>
		)
	}

	return (
		<>
			<Stack
				screenOptions={{
					contentStyle: { backgroundColor: colors.background },
					statusBarStyle: scheme === "dark" ? "light" : "dark",
				}}
			>
				<Stack.Protected guard={!inVault}>
					<Stack.Screen name="start" options={{ headerShown: false }} />
				</Stack.Protected>
				<Stack.Protected guard={inVault}>
					<Stack.Screen
						name="(tabs)"
						options={{
							contentStyle: { backgroundColor: colors.groupedBackground },
							headerShown: false,
						}}
					/>
					<Stack.Screen name="settings" options={{ headerShown: false }} />
					<Stack.Screen name="vault-switcher" options={formSheetOptions("large")} />
					<Stack.Screen name="add-vault" options={fullScreenOrSheetOptions("large", NESTED_STACK)} />
					<Stack.Screen name="find-note" options={fullScreenOrSheetOptions("large")} />
					<Stack.Screen name="properties" options={formSheetOptions([0.55, 0.92], NESTED_STACK)} />
					<Stack.Screen name="note-icon" options={fullScreenOrSheetOptions([0.65, 1])} />
					<Stack.Screen name="outline" options={formSheetOptions("medium")} />
					<Stack.Screen name="comments" options={fullScreenOrSheetOptions([0.65, 1])} />
					<Stack.Screen name="people" options={formSheetOptions("large")} />
					<Stack.Screen name="quick-add" options={formSheetOptions("medium")} />
					<Stack.Screen name="save-shared" options={formSheetOptions([0.7, 1])} />
					<Stack.Screen name="sign-in" options={formSheetOptions("large")} />
					<Stack.Screen name="sync" options={formSheetOptions("medium")} />
					<Stack.Screen name="plugin-modal" options={formSheetOptions("large")} />
					<Stack.Screen name="shared-note" options={formSheetOptions("large")} />
					<Stack.Screen name="public-template" options={formSheetOptions("medium")} />
					<Stack.Screen name="export" options={fullScreenOrSheetOptions("medium")} />
					<Stack.Screen name="task" options={fullScreenOrSheetOptions("large")} />
					<Stack.Screen
						name="from-template"
						options={fullScreenOrSheetOptions("large", NESTED_STACK)}
					/>
					<Stack.Screen name="insert-template" options={formSheetOptions("large")} />
					<Stack.Screen name="import" options={fullScreenOrSheetOptions("large", NESTED_STACK)} />
					<Stack.Screen
						name="share-template"
						options={fullScreenOrSheetOptions("large", NESTED_STACK)}
					/>
					<Stack.Screen name="db-view-options" options={formSheetOptions("medium")} />
					<Stack.Screen name="db-new" options={fullScreenFormOptions()} />
					<Stack.Screen name="tabs" options={fullScreenFormOptions()} />
				</Stack.Protected>
				<Stack.Screen name="invite" options={formSheetOptions("medium")} />
			</Stack>
			{inVault ? <WorkspaceHost /> : null}
			{inVault ? <SharedItemsHost /> : null}
			{inVault ? <PluginModalHost /> : null}
			{inVault ? <FileExplorerHost /> : null}
			<ToastHost />
		</>
	)
}

const styles = StyleSheet.create({
	loading: {
		alignItems: "center",
		flex: 1,
		gap: 12,
		justifyContent: "center",
	},
	loadingText: {
		fontSize: 14,
		fontWeight: "600",
		letterSpacing: 0,
		lineHeight: 20,
	},
})
