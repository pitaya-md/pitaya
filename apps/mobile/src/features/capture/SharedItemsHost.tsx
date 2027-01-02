import { useEffect } from "react"

import { getSharedItems, nextSharedItem, useSharedItems } from "@/features/capture/sharedItems"
import { presentSheet } from "@/features/navigation/routes"
import { useVaultStore } from "@/stores/vaultStore"

/** What was offered since the app started, by vault. The rest waits on the start screen. */
const offered = new Set<string>()

/** Asks where a shared item goes as soon as a vault is open. */
export function SharedItemsHost() {
	const vaultPath = useVaultStore((state) => state.vault?.path)
	const itemId = useSharedItems((state) => nextSharedItem(state)?.id)

	useEffect(() => {
		if (!vaultPath || !itemId) return
		const offer = `${vaultPath}:${itemId}`
		if (offered.has(offer)) return
		offered.add(offer)
		if (!getSharedItems().isShown) presentSheet("save-shared")
	}, [itemId, vaultPath])

	return null
}
