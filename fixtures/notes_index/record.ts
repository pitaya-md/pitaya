// Records what the TypeScript apps do with each input. The Rust crate and Vitest both compare
// themselves with the recorded files.
import { extractNoteMetadata } from "../../packages/core/src/indexing/noteMetadataIndex"
import { extractHeadings, findActiveHeadingIndex } from "../../packages/core/src/notes/outline"
import { normalizeBookmarksDocument } from "../../packages/core/src/stores/bookmarksStore"
import { selectBacklinks } from "../../packages/core/src/stores/linksStore"
import { createWikiLinkResolver } from "../../packages/core/src/utils/links"
import { buildTagTree } from "../../packages/core/src/utils/tagHierarchy"
import { extractFrontmatterBody } from "../../packages/properties/src/frontmatter"
import { groupTasks } from "../../packages/tasks/src/buckets"
import { locateTaskLine, parseTasks } from "../../packages/tasks/src/parse"
import type { Task } from "../../packages/tasks/src/types"
import type { Inputs } from "./inputs"

const VAULT = "/vault"

const inVault = (path: string) => `${VAULT}/${path}`
const relative = (path: string | null) => path && path.slice(VAULT.length + 1)

function resolver(files: string[]) {
	const entries = files.map((file) => ({
		name: file.slice(file.lastIndexOf("/") + 1),
		path: inVault(file),
		isDir: false,
	}))
	return createWikiLinkResolver(entries as never, VAULT)
}

/** The links of a note, with lines counted from the start of the file as the Rust crate does. */
function noteLinks(content: string) {
	const body = extractFrontmatterBody(content)
	const bodyStart = content.slice(0, content.length - body.length).split("\n").length - 1
	const { links } = extractNoteMetadata("", content)
	return links.map((link) => ({ ...link, line: link.line + bodyStart }))
}

const recorders: { [Name in keyof Inputs]: (input: Inputs[Name][number]) => unknown } = {
	resolve: ({ files, targets }) => {
		const resolve = resolver(files)
		return targets.map((target) => relative(resolve(target)))
	},
	notes: ({ content }) => ({
		links: noteLinks(content),
		tags: extractNoteMetadata("", content).tags,
		tasks: parseTasks("", content).map((task) => ({
			title: task.title,
			done: task.status === "done",
			due: task.due ?? null,
			time: task.time ?? null,
			reminder: task.reminder ?? null,
			repeat: task.repeat ?? null,
			doneDate: task.doneDate ?? null,
			line: task.line,
			raw: task.raw,
		})),
	}),
	outlines: ({ body, lines }) => {
		const headings = extractHeadings(body)
		return { headings, active: lines.map((line) => findActiveHeadingIndex(headings, line)) }
	},
	backlinks: ({ notes, targets }) => {
		const outgoing = Object.fromEntries(
			Object.entries(notes).map(([path, content]) => [inVault(path), noteLinks(content)]),
		)
		const resolve = resolver(Object.keys(notes))
		return targets.map((target) =>
			selectBacklinks(outgoing, inVault(target), resolve).map(({ sourcePath, links }) => ({
				source: relative(sourcePath),
				lines: links.map((link) => link.line),
			})),
		)
	},
	tags: ({ notes }) => {
		const filePaths = new Map<string, string[]>()
		for (const [path, content] of Object.entries(notes)) {
			for (const tag of extractNoteMetadata("", content).tags) {
				filePaths.set(tag, [...(filePaths.get(tag) ?? []), path])
			}
		}
		const entries = [...filePaths].map(([tag, paths]) => ({ tag, color: null, filePaths: paths }))
		type Node = ReturnType<typeof buildTagTree>[number]
		const strip = ({ tag, name, count, children }: Node): object => ({
			tag,
			name,
			count,
			children: children.map(strip),
		})
		return buildTagTree(entries).map(strip)
	},
	tasks: ({ notes, today }) => {
		const tasks = Object.entries(notes).flatMap(([path, content]) => parseTasks(path, content))
		const place = (task: Task) => `${task.path}:${task.line}`
		return Object.fromEntries(
			Object.entries(groupTasks(tasks, today)).map(([name, group]) => [name, group.map(place)]),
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
