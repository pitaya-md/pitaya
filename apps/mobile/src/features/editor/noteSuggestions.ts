import { suggestInNote } from "@/platform/noteIndex"
import type { NoteSuggestion } from "../../../modules/pitaya-core"
import type { TypedStart } from "../../../modules/pitaya-core/noteField"

interface Question {
	filePath: string
	typed: TypedStart
}

const listeners = new Set<() => void>()
const nothing: NoteSuggestion[] = []

let shown = nothing
/** What the person types now. */
let wanted: Question | null = null
let isAsking = false

function show(next: NoteSuggestion[]): void {
	if (next === shown) return
	shown = next
	for (const listener of listeners) listener()
}

async function find({ filePath, typed }: Question): Promise<NoteSuggestion[]> {
	try {
		const found = await suggestInNote(filePath, typed)
		return found.length > 0 ? found : nothing
	} catch (error) {
		console.warn("[Suggestions failed]", error)
		return nothing
	}
}

/** Asks one question at a time, so that they do not pile up in a large vault. */
async function answer(): Promise<void> {
	if (isAsking) return
	isAsking = true
	let answered: Question | null = null
	while (wanted && wanted !== answered) {
		answered = wanted
		const found = await find(answered)
		if (answered === wanted) show(found)
	}
	isAsking = false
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
	/** The last list of the same kind stays until the answer comes, so that it does not blink. */
	ask(filePath: string, typed: TypedStart): void {
		if (wanted?.filePath !== filePath || wanted.typed.kind !== typed.kind) show(nothing)
		wanted = { filePath, typed }
		void answer()
	},
	clear(): void {
		wanted = null
		show(nothing)
	},
}
