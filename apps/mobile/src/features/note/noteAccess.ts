import { useSyncExternalStore } from "react"

import { canWriteVaultPath, useAccessStore } from "@/stores/accessStore"
import { useSyncStore } from "@/stores/syncStore"
import { useVaultStore } from "@/stores/vaultStore"
import { toVaultRelativePath } from "@/utils/paths"

/** Whether the vault takes changes to a note. One that stays out of sync is free. */
export function canEditNote(filePath: string | null | undefined): boolean {
	if (!filePath || canWriteVaultPath(filePath)) return true
	const vaultPath = useVaultStore.getState().vault?.path
	const path = vaultPath ? toVaultRelativePath(filePath, vaultPath) : null
	return path !== null && useSyncStore.getState().isPathExcluded(path)
}

function subscribe(listener: () => void): () => void {
	const unsubscribes = [
		useAccessStore.subscribe(listener),
		useSyncStore.subscribe(listener),
		useVaultStore.subscribe(listener),
	]
	return () => {
		for (const unsubscribe of unsubscribes) unsubscribe()
	}
}

export function useCanEditNote(filePath: string | null | undefined): boolean {
	return useSyncExternalStore(subscribe, () => canEditNote(filePath))
}
