// Records what the TypeScript apps extract from each note, so that the Rust parser is tested
// against them. Run with `bun crates/markdown/tests/fixtures/generate.ts` after `bun install`.
import { extractHeadings } from "../../../../packages/core/src/notes/outline"
import { collectNoteTags } from "../../../../packages/core/src/utils/frontmatter"
import {
	extractFrontmatterBody,
	parseFrontmatter,
} from "../../../../packages/properties/src/frontmatter"
import { extractWikiLinks } from "../../../../packages/core/src/utils/wikiLinks"
import { parseTasks } from "../../../../packages/tasks/src/parse"

export function extract(source: string) {
	let properties: Record<string, unknown> | null = {}
	let body = extractFrontmatterBody(source)
	try {
		const parsed = parseFrontmatter(source)
		properties = parsed.meta
		body = parsed.body
	} catch {
		properties = null
	}
	const bodyLine = source.slice(0, source.length - body.length).split("\n").length - 1
	return {
		body,
		properties,
		tags: collectNoteTags(properties, body),
		links: extractWikiLinks(body).map(({ target, alias, line }) => ({
			target,
			alias,
			line: line + bodyLine,
		})),
		headings: extractHeadings(body).map(({ level, text, line }) => ({
			level,
			text,
			line: line + bodyLine,
		})),
		tasks: parseTasks("note.md", source).map((task) => ({
			line: task.line,
			raw: task.raw,
			status: task.status,
			title: task.title,
			due: task.due ?? null,
			time: task.time ?? null,
			reminder: task.reminder ? { date: null, ...task.reminder } : null,
			repeat: task.repeat ? { dayOfMonth: null, whenDone: false, ...task.repeat } : null,
			doneDate: task.doneDate ?? null,
		})),
	}
}

if (import.meta.main) {
	const directory = new URL(".", import.meta.url)
	const notes: string[] = await Bun.file(new URL("notes.json", directory)).json()
	const recorded = notes.map((source) => ({ source, expected: extract(source) }))
	await Bun.write(
		new URL("notes.expected.json", directory),
		`${JSON.stringify(recorded, null, "\t")}\n`,
	)
}
