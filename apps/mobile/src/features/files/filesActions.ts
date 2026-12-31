import { getErrorMessage, useVaultStore } from "@pitaya/core"

import { toast } from "@/features/feedback/useToast"

export async function refreshVaultFiles(setRefreshing: (value: boolean) => void): Promise<void> {
	setRefreshing(true)
	try {
		await useVaultStore.getState().refreshFiles()
	} catch (error) {
		toast(getErrorMessage(error))
	} finally {
		setRefreshing(false)
	}
}
