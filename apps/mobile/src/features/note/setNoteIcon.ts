import { assertVaultPathWritable, getErrorMessage, mutateNote } from "@pitaya/core"

import { toast } from "@/features/feedback/useToast"
import { editProperty } from "@/platform/properties"

const KEY = "icon"

/** `null` takes the icon away. */
export async function setNoteIcon(filePath: string, icon: string | null): Promise<void> {
	try {
		assertVaultPathWritable(filePath)
		await mutateNote(filePath, (text) => editProperty(filePath, text, KEY, { set: icon }))
	} catch (error) {
		toast(getErrorMessage(error))
	}
}
