import { getPlatform } from "@pitaya/platform"
import { isMarkdownPath } from "@pitaya/platform/utils"

export type VersionReason = "external" | "restore"

/** Keeps a text that a note loses without a write. Never holds or fails what it is called for. */
export function keepNoteVersion(path: string, text: string, reason: VersionReason): void {
	if (!isMarkdownPath(path) || !text.trim()) return
	getPlatform()
		.fs.keepNoteVersion?.(path, text, reason)
		.catch((error) => console.error("[history] a version was not kept:", { error, path }))
}
