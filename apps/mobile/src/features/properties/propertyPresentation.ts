import type { SymbolName } from "@/components/ui/Symbol"
import { usePlugins } from "@/features/plugins/pluginsStore"
import type { NoteProperty, PropertyBase } from "@/platform/properties"

export type PropertyRouteName =
	| "add"
	| "edit"
	| "value"
	| "select"
	| "tags"
	| "option"
	| "person"
	| "date"

export interface CreatableType {
	type: string
	/** The type whose controls show it. */
	base: PropertyBase
	label: string
	icon: SymbolName
}

const BUILT_IN_TYPES: CreatableType[] = [
	{ type: "text", base: "text", label: "Text", icon: { name: "text", sf: "textformat" } },
	{ type: "number", base: "number", label: "Number", icon: { name: "hash", sf: "number" } },
	{
		type: "select",
		base: "select",
		label: "Select",
		icon: { name: "circle-chevron-down", sf: "list.bullet.circle" },
	},
	{ type: "person", base: "person", label: "Person", icon: { name: "user", sf: "person" } },
	{ type: "date", base: "date", label: "Date", icon: { name: "calendar", sf: "calendar" } },
	{
		type: "checkbox",
		base: "checkbox",
		label: "Checkbox",
		icon: { name: "square-check", sf: "checkmark.square" },
	},
	{ type: "url", base: "url", label: "URL", icon: { name: "link", sf: "link" } },
	{ type: "email", base: "email", label: "Email", icon: { name: "mail", sf: "envelope" } },
	{ type: "phone", base: "phone", label: "Phone", icon: { name: "phone", sf: "phone" } },
]

export type AutomaticType = Omit<CreatableType, "base">

export const AUTOMATIC_CREATABLE: AutomaticType[] = [
	{ type: "created_time", label: "Created time", icon: { name: "clock", sf: "clock" } },
	{
		type: "created_by",
		label: "Created by",
		icon: { name: "circle-user", sf: "person.crop.circle" },
	},
	{
		type: "last_edited_time",
		label: "Last edited time",
		icon: { name: "history", sf: "clock.arrow.circlepath" },
	},
]

export const COLOR_OPTIONS: { color: string; label: string }[] = [
	{ color: "gray", label: "Gray" },
	{ color: "pink", label: "Rose" },
	{ color: "blue", label: "Blue" },
	{ color: "purple", label: "Violet" },
	{ color: "green", label: "Green" },
	{ color: "amber", label: "Yellow" },
	{ color: "red", label: "Red" },
	{ color: "teal", label: "Teal" },
]

const TAGS_ICON: SymbolName = { name: "tag", sf: "tag" }
const LOCK_ICON: SymbolName = { name: "lock", sf: "lock" }

export function propertyIcon({ base, kind }: NoteProperty): SymbolName {
	const automatic = AUTOMATIC_CREATABLE.find((item) => item.type === kind)
	if (automatic) return automatic.icon
	if (kind === "last_edited_by" || kind === "id") return LOCK_ICON
	if (base === "tags") return TAGS_ICON
	return iconOfBase(base)
}

function iconOfBase(base: string): SymbolName {
	return BUILT_IN_TYPES.find((item) => item.type === base)?.icon ?? BUILT_IN_TYPES[0].icon
}

/** The types that a person can choose, with those of the running plugins. */
export function useCreatableTypes(): CreatableType[] {
	const added = usePlugins((plugins) => plugins.propertyTypes)
	return [
		...BUILT_IN_TYPES,
		...added.map(({ base, kind, name }) => ({
			base: base as PropertyBase,
			icon: iconOfBase(base),
			label: name,
			type: kind,
		})),
	]
}

/** The screen that edits a value. A checkbox needs none. */
export function routeForBase(base: PropertyBase): PropertyRouteName | null {
	switch (base) {
		case "select":
		case "tags":
		case "person":
		case "date":
			return base
		case "checkbox":
			return null
		default:
			return "value"
	}
}
