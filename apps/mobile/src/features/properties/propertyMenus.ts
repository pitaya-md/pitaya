import {
	allowsMultipleValues,
	getPropertyValueList,
	getSortedPropertyOptions,
	type PropertyDefinition,
	serializePropertyDate,
} from "@pitaya/properties"

import type { MenuGroup, MenuItem } from "@/components/ui/menuTypes"
import { getBaseType } from "@/features/properties/propertyPresentation"
import { presentPropertyRoute } from "@/features/properties/propertyRoutes"
import type { NoteProperties } from "@/features/properties/useNoteProperties"
import { triggerSelectionHaptic } from "@/utils/haptics"

const MENU_OPTION_LIMIT = 12

const DATE_SHORTCUTS = [
	{ days: 0, label: "Today" },
	{ days: 1, label: "Tomorrow" },
	{ days: 7, label: "In a week" },
]

export type PropertyEditor = "checkbox" | "menu" | "sheet" | "text"

/** A menu closes after each choice, so many options or many values take the sheet. */
export function propertyEditor(definition: PropertyDefinition): PropertyEditor {
	switch (getBaseType(definition)) {
		case "checkbox":
			return "checkbox"
		case "date":
			return "menu"
		case "select": {
			const count = definition.options?.length ?? 0
			const fits = count > 0 && count <= MENU_OPTION_LIMIT
			return fits && !allowsMultipleValues(definition) ? "menu" : "sheet"
		}
		case "person":
		case "tags":
			return "sheet"
		default:
			return "text"
	}
}

function dateFromToday(days: number): string {
	const date = new Date()
	date.setDate(date.getDate() + days)
	return serializePropertyDate(date)
}

export function buildValueMenu(
	properties: NoteProperties,
	definition: PropertyDefinition,
): MenuGroup[] {
	const { filePath } = properties
	if (!filePath) return []
	const isDate = getBaseType(definition) === "date"
	const current = getPropertyValueList(properties.resolvedMeta[definition.key]).map(String)
	const choices: { label: string; value: string }[] = isDate
		? DATE_SHORTCUTS.map(({ days, label }) => ({ label, value: dateFromToday(days) }))
		: getSortedPropertyOptions(definition).map(({ id, label }) => ({ label, value: id }))
	const clear: MenuItem = {
		icon: { name: "close", sf: "xmark" },
		key: "clear",
		label: "Clear",
		onPress: () => void properties.clearValue(definition),
	}
	return [
		choices.map(({ label, value }) => ({
			checked: current.includes(value),
			key: `value-${value}`,
			label,
			onPress: () => {
				triggerSelectionHaptic()
				void properties.setValue(definition, value)
			},
		})),
		[
			isDate
				? {
						icon: { name: "calendar", sf: "calendar" },
						key: "date",
						label: "Choose a date…",
						onPress: () => presentPropertyRoute(filePath, "date", { key: definition.key }),
					}
				: {
						icon: { name: "plus", sf: "plus" },
						key: "option",
						label: "New option…",
						onPress: () => presentPropertyRoute(filePath, "select", { key: definition.key }),
					},
			...(current.length > 0 ? [clear] : []),
		],
	]
}
