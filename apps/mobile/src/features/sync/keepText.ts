import { dismissToast, getToast, showToast } from "@/features/feedback/toastStore"
import { noteCache } from "@/notes/noteCache"
import { getPlatform } from "@/platform"
import { getNoteTitle } from "@/utils/paths"

const AGAIN_MS = 5000

/** Holds a text that is nowhere else, until the history of its note has it or the person copies it. */
export function keepText(filePath: string, text: string): void {
	let isCopied = false
	let toast: number | null = null

	async function copy() {
		await getPlatform().clipboard.writeText(text)
		isCopied = true
	}

	async function keep() {
		if (isCopied) return
		try {
			await getPlatform().fs.keepNoteVersion?.(filePath, text, "external")
		} catch (error) {
			console.error("[history] a version was not kept:", { error, path: filePath })
			// It can wait behind another toast.
			toast = getToast()
				? toast
				: showToast(`What you wrote in “${getNoteTitle(filePath)}” is not saved.`, {
						action: { label: "Copy text", onPress: () => void copy().catch(console.error) },
						duration: Number.POSITIVE_INFINITY,
					})
			setTimeout(keep, AGAIN_MS)
			return
		}
		if (toast !== null) dismissToast(toast)
		noteCache.tellTextSetAside(filePath)
	}

	void keep()
}
