// Records what the TypeScript apps do with each input. The Rust crates and Vitest both compare
// themselves with the recorded files.
import { resolvePropertyActorValue } from "../../packages/properties/src/actors"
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
import {
	parseFrontmatter,
	removeFrontmatterValue,
	setFrontmatterValue,
} from "../../packages/properties/src/frontmatter"
import { getPropertyType } from "../../packages/properties/src/registry"
import type {
	PropertyDefinition,
	PropertyFactoryOptions,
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

function describe(definition: PropertyDefinition) {
	return { key: definition.key, name: definition.name, type: definition.type }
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
}

/** Runs a recorder and keeps only what JSON can store. */
export async function record(name: string, input: unknown): Promise<unknown> {
	const recorder = recorders[name]
	if (!recorder) throw new Error(`No recorder is named "${name}"`)
	return JSON.parse(JSON.stringify((await recorder(structuredClone(input))) ?? null))
}
