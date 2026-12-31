import { getErrorMessage, useVaultStore } from "@pitaya/core"

import { toast } from "@/features/feedback/useToast"
import { openNote } from "@/features/navigation/routes"
import { triggerSelectionHaptic } from "@/utils/haptics"

function uniqueNoteName(siblingNames: ReadonlySet<string>): string {
	if (!siblingNames.has("untitled.md")) return "Untitled"
	let index = 2
	while (siblingNames.has(`untitled ${index}.md`)) index++
	return `Untitled ${index}`
}

export async function createNoteIn(
	parentPath: string,
	siblingNames: ReadonlySet<string>,
): Promise<void> {
	triggerSelectionHaptic()
	try {
		openNote(await useVaultStore.getState().createFile(parentPath, uniqueNoteName(siblingNames)))
	} catch (error) {
		toast(getErrorMessage(error))
	}
}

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
