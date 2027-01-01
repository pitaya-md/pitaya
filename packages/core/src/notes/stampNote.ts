import { getPlatform, type NoteWrite } from "@pitaya/platform"

/** A text that cannot be stamped, such as one with broken frontmatter, is written as it is. */
export async function stampNote(path: string, text: string, write: NoteWrite): Promise<string> {
	if (write === "saved" && !text.startsWith("---")) return text
	try {
		return await getPlatform().noteStamps.stamp(path, text, write)
	} catch (error) {
		console.warn("[notes] a note was not stamped:", error)
		return text
	}
}
