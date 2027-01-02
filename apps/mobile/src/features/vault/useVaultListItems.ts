import { useEffect, useMemo, useState } from "react"
import { Platform } from "react-native"

import { type ServerVault, useServerVaults } from "@/features/vault/serverVaults"
import { useVaultStore } from "@/stores/vaultStore"
import { loadVaultListItems, type VaultListItem } from "@/vault/addVault"

export const DEVICE_LABEL = Platform.OS === "ios" ? "iPhone" : "phone"

export interface VaultListData {
	items: VaultListItem[]
	remoteOnly: ServerVault[]
	/** Every vault of the account, also those that are here. */
	serverVaults: ServerVault[]
	loading: boolean
	refresh: () => void
}

export function useVaultListItems(): VaultListData {
	const recentVaults = useVaultStore((state) => state.recentVaults)
	const { refresh: refreshServerVaults, vaults } = useServerVaults()
	const [loaded, setLoaded] = useState<{ items: VaultListItem[]; source: unknown } | null>(null)
	const [generation, setGeneration] = useState(0)

	useEffect(() => {
		let cancelled = false
		void loadVaultListItems(recentVaults).then((items) => {
			if (!cancelled) setLoaded({ items, source: recentVaults })
		})
		return () => {
			cancelled = true
		}
	}, [recentVaults, generation])

	const items = useMemo(() => loaded?.items ?? [], [loaded])
	const loading = loaded?.source !== recentVaults

	const remoteOnly = useMemo(() => {
		const linked = new Set(items.map((item) => item.remoteVaultId).filter(Boolean))
		return vaults.filter((remote) => !linked.has(remote.id))
	}, [items, vaults])

	return {
		items,
		loading,
		refresh: () => {
			setGeneration((value) => value + 1)
			void refreshServerVaults()
		},
		remoteOnly,
		serverVaults: vaults,
	}
}
