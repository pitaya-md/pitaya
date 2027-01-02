import { toast } from "@/features/feedback/useToast"
import { useVaultStore } from "@/stores/vaultStore"
import { getErrorMessage } from "@/utils/reportAppError"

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
