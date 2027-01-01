// Records what the TypeScript of the phone does with each input. The Rust crate and Vitest both
// compare themselves with the recorded files. The other files here are only for the crate.
import { extractHeadings, findActiveHeadingIndex } from "../../packages/core/src/notes/outline"
import { normalizeBookmarksDocument } from "../../packages/core/src/stores/bookmarksStore"
import type { Inputs } from "./inputs"

const VAULT = "/vault"

export const recorders: { [Name in keyof Inputs]: (input: Inputs[Name][number]) => unknown } = {
	outlines: ({ body, lines }) => {
		const headings = extractHeadings(body)
		return { headings, active: lines.map((line) => findActiveHeadingIndex(headings, line)) }
	},
	bookmarks: ({ document }) => normalizeBookmarksDocument(VAULT, document, 1000),
}

export function record(name: string, input: unknown): unknown {
	const recorder = recorders[name as keyof Inputs] as ((input: unknown) => unknown) | undefined
	if (!recorder) throw new Error(`Nothing records ${name}`)
	return JSON.parse(JSON.stringify(recorder(input)))
}
