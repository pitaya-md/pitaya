import { Stack } from "expo-router"

import { useStackScreenOptions } from "@/features/navigation/useStackScreenOptions"
import { VaultFlowProvider } from "@/features/vault/VaultFlowProvider"
import { useVaultStore } from "@/stores/vaultStore"

export function StartLayout() {
	const screenOptions = useStackScreenOptions()
	const recentCount = useVaultStore((state) => state.recentVaults.length)

	return (
		<VaultFlowProvider base="/start" isFirst={recentCount === 0} remoteId={null} start="choose">
			<Stack screenOptions={{ ...screenOptions, headerLargeTitleEnabled: false }}>
				<Stack.Screen name="index" options={{ headerShown: false, title: "Pitaya" }} />
				<Stack.Screen name="local" options={{ title: "" }} />
				<Stack.Screen name="server" options={{ title: "" }} />
				<Stack.Screen name="browser" options={{ title: "" }} />
				<Stack.Screen name="invitation" options={{ title: "" }} />
				<Stack.Screen name="keys" options={{ title: "" }} />
				<Stack.Screen name="vaults" options={{ title: "" }} />
				<Stack.Screen name="name" options={{ title: "" }} />
				<Stack.Screen name="folder" options={{ title: "" }} />
				<Stack.Screen name="sync" options={{ title: "" }} />
				<Stack.Screen name="remote" options={{ title: "" }} />
				<Stack.Screen name="scheme" options={{ title: "" }} />
				<Stack.Screen name="protection" options={{ title: "" }} />
				<Stack.Screen name="get" options={{ title: "" }} />
				<Stack.Screen name="waiting" options={{ title: "" }} />
				<Stack.Screen name="download" options={{ gestureEnabled: false, title: "" }} />
			</Stack>
		</VaultFlowProvider>
	)
}
