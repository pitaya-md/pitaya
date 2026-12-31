// Records what the TypeScript apps do with each input. The Rust crates and Vitest both compare
// themselves with the recorded files.
import { resolvePropertyActorValue } from "../../packages/properties/src/actors"
import { bucketRowsByDate, buildMonthGrid } from "../../packages/properties/src/database/calendar"
import {
	createDatabaseView,
	detectDatabaseNote,
	renameDatabaseOrderEntry,
	serializeDatabaseConfig,
} from "../../packages/properties/src/database/config"
import {
	getDatabaseRowTitle,
	getDatabaseViewNotePath,
	isDatabaseRowPath,
	isDatabaseViewNoteCandidate,
} from "../../packages/properties/src/database/paths"
import {
	getDatabaseAccentKey,
	getDatabaseFilterOperators,
	getDatabaseRowPreset,
	getDatabaseViewColumns,
	getPropertyBaseType,
	isDatabasePropertyReadOnly,
	queryDatabaseView,
	resolveDatabaseProperties,
} from "../../packages/properties/src/database/query"
import { createDatabaseRow } from "../../packages/properties/src/database/rows"
import {
	buildDatabaseFromPreset,
	createDatabasePresetFromConfig,
	DATABASE_PRESETS,
	parseDatabasePreset,
} from "../../packages/properties/src/database/templates"
import {
	changePropertyType,
	createPropertyDefinition,
	createPropertyOption,
	duplicatePropertyDefinition,
	getSortedPropertyOptions,
	removePropertyOption,
	validateVaultSchema,
} from "../../packages/properties/src/definitions"
import { getObservedPropertyDefinitions } from "../../packages/properties/src/discovery/observed"
import { suggestProperties } from "../../packages/properties/src/discovery/suggestions"
import {
	parseFrontmatter,
	removeFrontmatterValue,
	setFrontmatterValue,
} from "../../packages/properties/src/frontmatter"
import { getPropertyType } from "../../packages/properties/src/registry"
import { initializeProperties } from "../../packages/properties/src/runtime"
import type {
	PropertiesRuntime,
	PropertyDefinition,
	PropertyFactoryOptions,
	PropertyMap,
} from "../../packages/properties/src/types"
import {
	getPropertyValueHref,
	resolveTextPropertyDraft,
	togglePropertyValue,
} from "../../packages/properties/src/values"
import {
	getHiddenPropertyDefinitions,
	getVisiblePropertyDefinitions,
} from "../../packages/properties/src/visibility"
import { toggleTaskLine } from "../../packages/tasks/src/actions"
import { applyTaskPatch } from "../../packages/tasks/src/parse"

function attempt<T>(run: () => T): T | null {
	try {
		return run()
	} catch {
		return null
	}
}

function createFactory(): PropertyFactoryOptions {
	let next = 0
	return {
		createId: () => `00000000-0000-4000-9000-${String(++next).padStart(12, "0")}`,
		now: () => new Date("2026-10-11T12:00:00.000Z"),
	}
}

function toRow({ path, source, mtime = 0 }: { path: string; source: string; mtime?: number }) {
	return createDatabaseRow(path, source, { mtime, size: source.length })
}

function describe(definition: PropertyDefinition) {
	return { key: definition.key, name: definition.name, type: definition.type }
}

function withTimeZone<T>(timeZone: string, run: () => T): T {
	const previous = Intl.DateTimeFormat().resolvedOptions().timeZone
	process.env.TZ = timeZone
	try {
		return run()
	} finally {
		process.env.TZ = previous
	}
}

type Recorder = (input: any) => unknown

export const recorders: Record<string, Recorder> = {
	frontmatter({ source, key, value }) {
		const text = attempt(() =>
			value === undefined
				? removeFrontmatterValue(source, key)
				: setFrontmatterValue(source, key, value),
		)
		return text === null ? null : { text, properties: attempt(() => parseFrontmatter(text).meta) }
	},

	tasks({ line, today, patch }) {
		return patch ? applyTaskPatch(line, patch) : toggleTaskLine(line, today).line
	},

	values({ type, value }) {
		return getPropertyType(type)?.validate(value).valid
	},

	drafts({ type, draft }) {
		const resolution = resolveTextPropertyDraft(type, draft)
		return {
			kind: resolution.kind,
			value: resolution.kind === "set" ? resolution.value : undefined,
			link: getPropertyValueHref(type, draft),
		}
	},

	toggles({ definition, current, item }) {
		return togglePropertyValue(definition, current, item)
	},

	schemas({ schema }) {
		return attempt(() => JSON.stringify(validateVaultSchema(schema), null, "\t"))
	},

	definitions({ schema, action, id, name, type, option, color }) {
		const factory = createFactory()
		const definition = schema.properties.find((property: PropertyDefinition) => property.id === id)
		switch (action) {
			case "create":
				return createPropertyDefinition({ name, type, properties: schema.properties }, factory)
			case "duplicate":
				return duplicatePropertyDefinition(definition, schema, factory)
			case "change-type":
				return changePropertyType(definition, type)
			case "add-option":
				return createPropertyOption(option, definition.options, factory, color)
			case "remove-option":
				return removePropertyOption(definition, option)
			default:
				return getSortedPropertyOptions(definition).map((item) => item.label)
		}
	},

	actors({ context, value }) {
		const actor = resolvePropertyActorValue(context, value)
		return {
			kind: actor.kind,
			label: actor.kind === "unknown" ? null : actor.label,
			current: actor.kind === "unknown" ? false : actor.current,
		}
	},

	panels({ schema, source, revealed }) {
		const meta = parseFrontmatter(source).meta
		const observed = getObservedPropertyDefinitions(meta, schema)
		const properties = [...schema.properties, ...observed]
		const visible = getVisiblePropertyDefinitions({
			properties,
			persistedMeta: meta,
			resolvedMeta: meta,
			revealedDefinitionIds: new Set(
				revealed.map((key: string) =>
					key === "tags"
						? "00000000-0000-4000-8000-000000000001"
						: properties.find((property) => property.key === key)?.id,
				),
			),
		})
		return {
			observed: observed.map(describe),
			visible: visible.map((property) => property.key),
			hidden: getHiddenPropertyDefinitions(properties, visible).map((property) => property.key),
		}
	},

	async suggestions({ schema, sources, query }) {
		const notes = sources.map((source: string) => parseFrontmatter(source).meta)
		initializeProperties({
			files: { readFile: async () => JSON.stringify(schema) },
			noteIndex: { getNoteProperties: () => ({ version: 1, notes }) },
		} as unknown as PropertiesRuntime)
		return (await suggestProperties(query, "/vault")).map((property) => property.key)
	},

	rows(input) {
		const { mtime: _mtime, size: _size, ...row } = toRow(input)
		return row
	},

	paths({ path, folder }) {
		return {
			title: getDatabaseRowTitle(path),
			isFolderNote: isDatabaseViewNoteCandidate(path),
			isRow: isDatabaseRowPath(path, folder),
			folderNote: getDatabaseViewNotePath(folder),
		}
	},

	months({ year, month, weekStartsOn }) {
		return buildMonthGrid(year, month - 1, weekStartsOn).map(({ date, inMonth }) => ({
			date,
			inMonth,
		}))
	},

	configs({ source, rename, add }) {
		const { isDatabase, config, error } = detectDatabaseNote(source)
		if (!isDatabase) return null
		const views = add ? [...config.views, createDatabaseView(add, config.views)] : config.views
		const changed = { ...config, views }
		return {
			value: serializeDatabaseConfig(
				rename ? renameDatabaseOrderEntry(changed, rename[0], rename[1]) : changed,
			),
			hasError: error !== null,
		}
	},

	queries({ schema, rows: notes, config: source, context, timeZone, searches }) {
		const { config } = detectDatabaseNote(source)
		const rows = notes.map(toRow)
		const resolved = resolveDatabaseProperties(schema, rows, config)
		return withTimeZone(timeZone, () => ({
			properties: resolved.properties.map((property) => ({
				...describe(property),
				base: getPropertyBaseType(property),
				operators: getDatabaseFilterOperators(property),
				readOnly: isDatabasePropertyReadOnly(property.key, resolved),
			})),
			views: config.views.map((view) => {
				const { groups, rows: sorted } = queryDatabaseView(rows, view, resolved, context)
				const { byDate, undated } = bucketRowsByDate(sorted, view.date)
				return {
					rows: sorted.map((row) => row.title),
					groups: groups.map((group) => ({
						key: group.key,
						label: group.option || group.value === undefined ? group.label : String(group.value),
						rows: group.rows.map((row) => row.title),
						preset: getDatabaseRowPreset(view, group, context, resolved),
					})),
					days: view.type === "calendar" ? bucketTitles(byDate) : {},
					undated: view.type === "calendar" ? undated.map((row) => row.title) : [],
					columns: getDatabaseViewColumns(view, resolved).map((property) => property.key),
					accent: getDatabaseAccentKey(view, resolved) ?? null,
				}
			}),
			searches: searches.map((search: string) =>
				queryDatabaseView(rows, config.views[0], resolved, context, search).rows.map(
					(row) => row.title,
				),
			),
		}))
	},

	presets({ id, json, schema }) {
		const preset = json
			? parseDatabasePreset(json)
			: DATABASE_PRESETS.find((candidate) => candidate.id === id)
		if (!preset) return null
		const built = buildDatabaseFromPreset(schema, preset, createFactory())
		return {
			preset,
			schema: built.schema,
			changesSchema: built.schemaChanged,
			config: serializeDatabaseConfig(built.config),
			samples: built.samples,
			exported: createDatabasePresetFromConfig({
				id: "Copy",
				name: "Copy",
				hint: "A copy",
				config: built.config,
				schema: built.schema,
				rows: built.samples,
				includeSamples: true,
			}),
		}
	},
}

function bucketTitles(buckets: Map<string, { title: string }[]>): PropertyMap {
	return Object.fromEntries(
		[...buckets]
			.sort(([left], [right]) => (left < right ? -1 : 1))
			.map(([day, rows]) => [day, rows.map((row) => row.title)]),
	)
}

/** Runs a recorder and keeps only what JSON can store. */
export async function record(name: string, input: unknown): Promise<unknown> {
	const recorder = recorders[name]
	if (!recorder) throw new Error(`No recorder is named "${name}"`)
	return JSON.parse(JSON.stringify((await recorder(structuredClone(input))) ?? null))
}
