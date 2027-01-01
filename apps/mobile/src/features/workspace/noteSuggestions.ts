import { suggestInNote } from "@/platform/noteIndex"
import type { NoteSuggestion } from "../../../modules/pitaya-core"
import type { TypedStart } from "../../../modules/pitaya-core/noteField"

const listeners = new Set<() => void>()
const nothing: NoteSuggestion[] = []

let shown = nothing
let newest = 0

function show(next: NoteSuggestion[]): void {
	if (next === shown) return
	shown = next
	for (const listener of listeners) listener()
}

/** What can finish the text beside the cursor of the native editor. */
export const noteSuggestions = {
	getShown: () => shown,
	subscribe(listener: () => void): () => void {
		listeners.add(listener)
		return () => {
			listeners.delete(listener)
		}
	},
	/** The last list stays until the answer comes, so that the list does not blink. */
	async ask(filePath: string, typed: TypedStart): Promise<void> {
		const asked = ++newest
		try {
			const found = await suggestInNote(filePath, typed)
			if (asked === newest) show(found.length > 0 ? found : nothing)
		} catch (error) {
			console.warn("[Suggestions failed]", error)
			if (asked === newest) show(nothing)
		}
	},
	clear(): void {
		newest++
		show(nothing)
	},
}
