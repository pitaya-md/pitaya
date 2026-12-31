import {
	getPropertyType,
	isResolvedPropertyActor,
	type PropertyColor,
	type PropertyDefinition,
	parsePropertyDate,
	resolvePropertyOption,
} from "@pitaya/properties"

import type { SymbolName } from "@/components/ui/Symbol"
import { listVaultMembers } from "@/features/collab/collabAdapter"

export type PropertyRouteName =
	| "add"
	| "edit"
	| "value"
	| "select"
	| "tags"
	| "option"
	| "person"
	| "date"
	| "auto"

export const AUTOMATIC_TYPES = new Set([
	"created_time",
	"created_by",
	"last_edited_time",
	"last_edited_by",
	"id",
])

export interface CreatableType {
	type: string
	label: string
	icon: SymbolName
}

export const CREATABLE_TYPES: CreatableType[] = [
	{ type: "text", label: "Text", icon: { name: "text", sf: "textformat" } },
	{ type: "number", label: "Number", icon: { name: "hash", sf: "number" } },
	{
		type: "select",
		label: "Select",
		icon: { name: "circle-chevron-down", sf: "list.bullet.circle" },
	},
	{ type: "person", label: "Person", icon: { name: "user", sf: "person" } },
	{ type: "date", label: "Date", icon: { name: "calendar", sf: "calendar" } },
	{ type: "checkbox", label: "Checkbox", icon: { name: "square-check", sf: "checkmark.square" } },
	{ type: "url", label: "URL", icon: { name: "link", sf: "link" } },
	{ type: "email", label: "Email", icon: { name: "mail", sf: "envelope" } },
	{ type: "phone", label: "Phone", icon: { name: "phone", sf: "phone" } },
]

export const AUTOMATIC_CREATABLE: CreatableType[] = [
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

export const COLOR_OPTIONS: { color: PropertyColor; label: string }[] = [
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

export function getTypeIcon(type: string): SymbolName {
	const known = [...CREATABLE_TYPES, ...AUTOMATIC_CREATABLE].find((item) => item.type === type)
	if (known) return known.icon
	if (AUTOMATIC_TYPES.has(type)) return LOCK_ICON
	const baseType = getPropertyType(type)?.baseType
	if (baseType === "tags") return TAGS_ICON
	return CREATABLE_TYPES.find((item) => item.type === baseType)?.icon ?? CREATABLE_TYPES[0].icon
}

export function getTypeLabel(type: string): string {
	return getPropertyType(type)?.displayName ?? type
}

export function getBaseType(definition: PropertyDefinition): string {
	return getPropertyType(definition.type)?.baseType ?? definition.type
}

export function routeForDefinition(definition: PropertyDefinition): PropertyRouteName | null {
	if (AUTOMATIC_TYPES.has(definition.type)) return "auto"
	switch (getBaseType(definition)) {
		case "select":
			return "select"
		case "tags":
			return "tags"
		case "person":
			return "person"
		case "date":
			return "date"
		case "checkbox":
			return null
		default:
			return "value"
	}
}

export function getPropertyTags(value: unknown): string[] {
	const values = Array.isArray(value) ? value : typeof value === "string" ? [value] : []
	const seen = new Set<string>()
	const tags: string[] = []
	for (const item of values) {
		if (typeof item !== "string" && typeof item !== "number") continue
		const tag = String(item).trim().replace(/^#+/, "")
		const key = tag.toLocaleLowerCase()
		if (!tag || seen.has(key)) continue
		seen.add(key)
		tags.push(tag)
	}
	return tags
}

export function formatDate(value: unknown): string | null {
	const date = parsePropertyDate(value)
	if (date)
		return date.toLocaleDateString("en-US", { month: "short", day: "numeric", year: "numeric" })
	if (typeof value === "string" && !Number.isNaN(Date.parse(value))) {
		const parsed = new Date(value)
		return `${parsed.toLocaleDateString("en-US", { month: "short", day: "numeric", year: "numeric" })} at ${parsed.toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" })}`
	}
	return null
}

export function formatPropertyValue(definition: PropertyDefinition, value: unknown): string {
	if (value === undefined || value === null || value === "") return "Empty"
	if (Array.isArray(value) && value.length === 0) return "Empty"
	if (isResolvedPropertyActor(value)) return value.label
	const values = Array.isArray(value) ? value : [value]
	switch (getBaseType(definition)) {
		case "select":
			return values.map((item) => resolvePropertyOption(definition, item).label).join(", ")
		case "person": {
			const members = listVaultMembers()
			return values
				.map((item) => members.find((member) => member.id === item)?.name ?? String(item))
				.join(", ")
		}
		case "date":
			return formatDate(value) ?? String(value)
		case "checkbox":
			return value ? "Yes" : "No"
		default:
			return values.map(String).join(", ")
	}
}
