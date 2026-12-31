// Records what the TypeScript apps do with each input. The Rust crate and Vitest both compare
// themselves with the recorded files.
import { useTemplateStore } from "../../packages/core/src/stores/templateStore"
import {
	createCustomValueExpression,
	createFileNamePattern,
	createNoteTemplateBundle,
	createTemplateBodyFromNote,
	formatTemplateDate,
	getFileNameParts,
	getTemplateGroups,
	getTemplateValueGroups,
	getTemplateValueLabel,
	isValidCustomValueName,
	parseCustomValueExpression,
	readNoteTemplateBundle,
	renderTemplate,
	splitTemplateSegments,
	type TemplateDefinition,
	type TemplateRenderContext,
	validateTemplateManifest,
} from "../../packages/core/src/templates"
import { createDefaultFrontmatter } from "../../packages/core/src/utils/frontmatter"
import { parseFrontmatter, serializeFrontmatter } from "../../packages/properties/src/frontmatter"
import type { Inputs } from "./inputs"

process.env.TZ = "UTC"

const NOW = "2026-10-05T09:07:03.000Z"
const VAULT = { name: "My vault", path: "/home/My vault" }

/** The value, or nothing when the function refuses the input. */
async function attempt<T>(run: () => T | Promise<T>): Promise<{ value: T } | { refused: true }> {
	try {
		return { value: await run() }
	} catch {
		return { refused: true }
	}
}

function context(customPlaceholders?: Record<string, string>): TemplateRenderContext {
	return {
		now: new Date(NOW),
		vault: VAULT,
		note: { title: "Ação plan  a,b", fileName: "acao.md", folder: "Work" },
		template: { id: "t", name: "Meeting note" },
		customPlaceholders,
	}
}

function definition(id: string, fields: Partial<TemplateDefinition>): TemplateDefinition {
	return {
		id,
		name: id,
		bodyPath: `${id}.md`,
		targetFolderPattern: "",
		fileNamePattern: "",
		createdAt: NOW,
		updatedAt: NOW,
		...fields,
	}
}

const recorders: { [Name in keyof Inputs]: (input: Inputs[Name][number]) => unknown } = {
	renders: ({ source, custom }) => attempt(() => renderTemplate(source, context(custom)).value),
	dates: ({ now, pattern }) => formatTemplateDate(new Date(now), pattern),
	menus: ({ custom, labels, names }) => ({
		groups: getTemplateValueGroups(context(custom)).map(({ label, options }) => ({
			label,
			options,
		})),
		labels: labels.map(getTemplateValueLabel),
		names: names.map(isValidCustomValueName),
	}),
	customValues: ({ expression }) => {
		const spec = parseCustomValueExpression(expression)
		return spec && { spec, expression: createCustomValueExpression(spec) }
	},
	segments: ({ source }) => {
		const parts = getFileNameParts(source)
		return {
			segments: splitTemplateSegments(source),
			fileNameParts: parts,
			fileNamePattern: parts && createFileNamePattern(parts),
		}
	},
	manifests: ({ document }) => attempt(() => validateTemplateManifest(document)),
	groups: ({ query, recent, team, templates }) =>
		getTemplateGroups(templates as TemplateDefinition[], { includeRecent: recent, showTeam: team, query }).map((group) => ({
			id: group.id,
			label: group.label,
			templates: group.templates.map((template) => template.id),
		})),
	outlines: ({ source }) => {
		const { meta, body } = parseFrontmatter(source)
		const properties = Object.fromEntries(Object.keys(meta).map((key) => [key, null]))
		return serializeFrontmatter(properties, createTemplateBodyFromNote(body))
	},
	previews: ({ template: { body, ...fields }, request }) => {
		useTemplateStore.setState({
			templates: [definition("t", fields)],
			remoteBodies: { t: body },
			loadedVaultPath: VAULT.path,
		})
		const input = { templateId: "t", now: new Date(NOW), ...request }
		return attempt(() => useTemplateStore.getState().previewNoteFromTemplate(VAULT, input))
	},
	dailyNotes: ({ now, title }) => {
		const frontmatter = createDefaultFrontmatter({
			created: new Date(now).toISOString(),
			tags: ["daily"],
			extraFields: { date: formatTemplateDate(new Date(now), "yyyy-MM-dd") },
		})
		return `${frontmatter}\n# ${title}\n\n`
	},
	noteBundles: ({ bundle }) => {
		const read = readNoteTemplateBundle(bundle)
		return read && { ...read, written: createNoteTemplateBundle(read.fields, read.body) }
	},
}

export async function record(name: string, input: unknown): Promise<unknown> {
	const recorder = recorders[name as keyof Inputs] as ((input: unknown) => unknown) | undefined
	if (!recorder) throw new Error(`Nothing records ${name}`)
	return JSON.parse(JSON.stringify(await recorder(input)))
}
