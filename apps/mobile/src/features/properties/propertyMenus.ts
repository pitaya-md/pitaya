import type { MenuGroup, MenuItem } from "@/components/ui/menuTypes"
import { presentPropertyRoute } from "@/features/properties/propertyRoutes"
import type { NoteProperties } from "@/features/properties/useNoteProperties"
import type { NoteProperty } from "@/platform/properties"
import { toLocalDate } from "@/platform/tasks"
import { triggerSelectionHaptic } from "@/utils/haptics"

const MENU_OPTION_LIMIT = 12

const DATE_SHORTCUTS = [
	{ days: 0, label: "Today" },
	{ days: 1, label: "Tomorrow" },
	{ days: 7, label: "In a week" },
]

export type PropertyEditor = "checkbox" | "menu" | "sheet" | "text"

/** A menu closes after each choice, so many options or many values take the sheet. */
export function propertyEditor({ base, holdsMany, options }: NoteProperty): PropertyEditor {
	switch (base) {
		case "checkbox":
			return "checkbox"
		case "date":
			return "menu"
		case "select": {
			const count = options.length
			const fits = count > 0 && count <= MENU_OPTION_LIMIT
			return fits && !holdsMany ? "menu" : "sheet"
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
	return toLocalDate(date)
}

export function buildValueMenu(properties: NoteProperties, property: NoteProperty): MenuGroup[] {
	const { filePath } = properties
	if (!filePath) return []
	const isDate = property.base === "date"
	const current = isDate ? [property.day] : property.values.map(({ id }) => id)
	const choices: { label: string; value: string }[] = isDate
		? DATE_SHORTCUTS.map(({ days, label }) => ({ label, value: dateFromToday(days) }))
		: property.options.map(({ id, label }) => ({ label, value: id }))
	const clear: MenuItem = {
		icon: { name: "close", sf: "xmark" },
		key: "clear",
		label: "Clear",
		onPress: () => void properties.clear(property),
	}
	return [
		choices.map(({ label, value }) => ({
			checked: current.includes(value),
			key: `value-${value}`,
			label,
			onPress: () => {
				triggerSelectionHaptic()
				void properties.edit(property, isDate || current.includes(value) ? { set: value } : { choose: value })
			},
		})),
		[
			isDate
				? {
						icon: { name: "calendar", sf: "calendar" },
						key: "date",
						label: "Choose a date…",
						onPress: () => presentPropertyRoute(filePath, "date", { key: property.key }),
					}
				: {
						icon: { name: "plus", sf: "plus" },
						key: "option",
						label: "New option…",
						onPress: () => presentPropertyRoute(filePath, "select", { key: property.key }),
					},
			...(property.text ? [clear] : []),
		],
	]
}
