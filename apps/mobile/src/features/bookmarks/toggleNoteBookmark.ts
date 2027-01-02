import { toggleBookmark } from "@/features/bookmarks/bookmarksStore"
import { toast } from "@/features/feedback/useToast"
import { getErrorMessage } from "@/utils/reportAppError"

export async function toggleNoteBookmark(filePath: string): Promise<void> {
	try {
		const { bookmarked } = await toggleBookmark(filePath)
		toast(bookmarked ? "Bookmarked" : "Removed bookmark")
	} catch (error) {
		toast(getErrorMessage(error))
	}
}
