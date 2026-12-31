import {
	getVisiblePropertyDefinitions,
	isEmptyPropertyValue,
	type PropertyDefinition,
	TAGS_PROPERTY_DEFINITION,
} from "@pitaya/properties"

import { AUTOMATIC_TYPES } from "@/features/properties/propertyPresentation"
import type { NoteProperties } from "@/features/properties/useNoteProperties"

type VisibilitySource = Pick<
	NoteProperties,
	"persistedMeta" | "resolvedMeta" | "revealedKeys" | "schema" | "sharedDefinitions"
>

/** The notes of one database keep the same rows in the same order, also those without a value. */
export function visiblePropertyDefinitions(properties: VisibilitySource): PropertyDefinition[] {
	const { persistedMeta, resolvedMeta, revealedKeys, schema, sharedDefinitions } = properties
	const revealedIds = new Set(
		[TAGS_PROPERTY_DEFINITION, ...schema.properties]
			.filter((definition) => revealedKeys.has(definition.key))
			.map((definition) => definition.id),
	)
	const own = getVisiblePropertyDefinitions({
		properties: schema.properties,
		persistedMeta,
		resolvedMeta,
		revealedDefinitionIds: revealedIds,
	})
	const shared = sharedDefinitions.filter(
		(definition) =>
			!definition.hideWhenEmpty ||
			revealedKeys.has(definition.key) ||
			!isEmptyPropertyValue(persistedMeta[definition.key]),
	)
	const sharedKeys = new Set(shared.map((definition) => definition.key))
	return [...shared, ...own.filter((definition) => !sharedKeys.has(definition.key))].filter(
		(definition) => !AUTOMATIC_TYPES.has(definition.type),
	)
}
