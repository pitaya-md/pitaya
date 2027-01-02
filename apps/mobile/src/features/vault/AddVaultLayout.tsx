import { Stack, useGlobalSearchParams } from "expo-router"

import { useStackScreenOptions } from "@/features/navigation/useStackScreenOptions"
import type { AddVaultPath } from "@/features/vault/addVaultState"
import { VaultFlowProvider } from "@/features/vault/VaultFlowProvider"
import { useVaultStore } from "@/stores/vaultStore"

const START_VALUES = new Set<string>(["choose", "create", "open", "download"])

function first(value: string | string[] | undefined): string | undefined {
	return Array.isArray(value) ? value[0] : value
}

export function AddVaultLayout() {
	const params = useGlobalSearchParams<{ start?: string; remoteVaultId?: string }>()
	const screenOptions = useStackScreenOptions()
	const recentCount = useVaultStore((state) => state.recentVaults.length)
	const start = first(params.start) ?? "choose"
	const path = START_VALUES.has(start) ? (start as AddVaultPath | "choose") : "choose"

	return (
		<VaultFlowProvider
			base="/add-vault"
			isFirst={recentCount === 0}
			remoteId={first(params.remoteVaultId) ?? null}
			start={path}
		>
			<Stack screenOptions={screenOptions}>
				<Stack.Screen name="index" options={{ title: "Add vault" }} />
				<Stack.Screen name="name" options={{ title: "New vault" }} />
				<Stack.Screen name="folder" options={{ title: "" }} />
				<Stack.Screen name="sync" options={{ title: "Sync" }} />
				<Stack.Screen name="remote" options={{ title: "Remote vault" }} />
				<Stack.Screen name="keys" options={{ title: "" }} />
				<Stack.Screen name="scheme" options={{ title: "" }} />
				<Stack.Screen name="protection" options={{ title: "" }} />
				<Stack.Screen name="get" options={{ title: "" }} />
				<Stack.Screen name="waiting" options={{ title: "" }} />
				<Stack.Screen name="download" options={{ title: "" }} />
			</Stack>
		</VaultFlowProvider>
	)
}
