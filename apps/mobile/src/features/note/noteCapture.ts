import { toast } from "@/features/feedback/useToast"
import { openNote } from "@/features/navigation/routes"
import { mutateNote } from "@/notes/mutateNote"
import { noteCache } from "@/notes/noteCache"
import { getPlatform } from "@/platform"
import { useEditorStore } from "@/stores/editorStore"
import { getVaultIndex, useVaultStore } from "@/stores/vaultStore"
import { triggerSelectionHaptic } from "@/utils/haptics"
import { getErrorMessage, reportAppError } from "@/utils/reportAppError"

const awaitingCursor = new Set<string>()
const contentAtCreation = new Map<string, string>()

/** Creates a note and puts the cursor in it. Without a word it disappears when the person leaves. */
export async function captureNote(parentPath: string): Promise<void> {
	triggerSelectionHaptic()
	try {
		const filePath = await useVaultStore.getState().createFile(parentPath, "Untitled")
		contentAtCreation.set(filePath, await noteCache.read(filePath))
		requestCursor(filePath)
		const editor = useEditorStore.getState()
		if (editor.mode === "reading") editor.setMode("live-preview")
		openNote(filePath)
	} catch (error) {
		toast(getErrorMessage(error))
	}
}

export function requestCursor(filePath: string): void {
	awaitingCursor.add(filePath)
}

/** True once for each request. */
export function takeCursorRequest(filePath: string): boolean {
	return awaitingCursor.delete(filePath)
}

/**
 * Deleting is final, so this waits for the changes under way, and the note must be the same in
 * memory and on disk as when it was created.
 */
export async function discardUntouchedCapture(filePath: string): Promise<void> {
	const created = contentAtCreation.get(filePath)
	contentAtCreation.delete(filePath)
	awaitingCursor.delete(filePath)
	if (created === undefined || !getVaultIndex().has(filePath)) return
	try {
		await mutateNote(filePath, (content) => content)
		const [open, saved] = await Promise.all([
			noteCache.read(filePath),
			getPlatform().fs.readFile(filePath),
		])
		if (open !== created || saved !== created) return
		await useVaultStore.getState().deleteFile(filePath)
	} catch (cause) {
		await reportAppError({
			cause,
			operation: "discard-empty-note",
			source: "mobile-notes",
			userMessage: "Pitaya could not remove the empty note.",
		})
	}
}
