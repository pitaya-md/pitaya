// Records what the TypeScript of the phone does with each input. The Rust crate and Vitest both
// compare themselves with the recorded files. The other files here are only for the crate.
import { extractHeadings, findActiveHeadingIndex } from "../../packages/core/src/notes/outline"
import { normalizeBookmarksDocument } from "../../packages/core/src/stores/bookmarksStore"
import { groupTasks } from "../../packages/tasks/src/buckets"
import { locateTaskLine, parseTaskLine } from "../../packages/tasks/src/parse"
import type { Task } from "../../packages/tasks/src/types"
import type { Inputs } from "./inputs"

const VAULT = "/vault"

function readTasks(path: string, content: string): Task[] {
	return content.split("\n").flatMap((raw, line) => {
		const fields = parseTaskLine(raw)
		return fields?.title ? [{ ...fields, id: `${path}:${line}`, path, line, raw }] : []
	})
}

export const recorders: { [Name in keyof Inputs]: (input: Inputs[Name][number]) => unknown } = {
	outlines: ({ body, lines }) => {
		const headings = extractHeadings(body)
		return { headings, active: lines.map((line) => findActiveHeadingIndex(headings, line)) }
	},
	tasks: ({ notes, today }) => {
		const tasks = Object.entries(notes).flatMap(([path, content]) => readTasks(path, content))
		return Object.fromEntries(
			Object.entries(groupTasks(tasks, today)).map(([name, group]) => [
				name,
				group.map((task) => task.id),
			]),
		)
	},
	locate: ({ content, line, raw }) =>
		locateTaskLine(content.split("\n"), { path: "", line, raw }),
	bookmarks: ({ document }) => normalizeBookmarksDocument(VAULT, document, 1000),
}

export function record(name: string, input: unknown): unknown {
	const recorder = recorders[name as keyof Inputs] as ((input: unknown) => unknown) | undefined
	if (!recorder) throw new Error(`Nothing records ${name}`)
	return JSON.parse(JSON.stringify(recorder(input)))
}
