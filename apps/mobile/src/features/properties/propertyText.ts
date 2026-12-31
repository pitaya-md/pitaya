import { type PropertyDefinition, resolveTextPropertyDraft } from "@pitaya/properties"

import type { NoteProperties } from "@/features/properties/useNoteProperties"

export function propertyDraft(value: unknown): string {
	if (value === undefined || value === null) return ""
	return Array.isArray(value) ? value.map(String).join(", ") : String(value)
}

/** Returns what is wrong with the text, or null once it is on its way to the note. */
export function commitPropertyText(
	properties: NoteProperties,
	definition: PropertyDefinition,
	draft: string,
): string | null {
	const resolution = resolveTextPropertyDraft(definition.type, draft)
	if (resolution.kind === "invalid") return resolution.message
	if (resolution.kind === "remove") void properties.clearValue(definition)
	else void properties.setValue(definition, resolution.value)
	return null
}
