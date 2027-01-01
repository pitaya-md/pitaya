import { isCustomPropertyColor, type PropertyColor } from "@pitaya/properties"

import type { StatusTone } from "@/components/ui/StatusPill"
import type { DatabaseColumn, DatabaseViewKind } from "@/platform/databases"

export const DATABASE_VIEW_OPTIONS: { label: string; value: DatabaseViewKind }[] = [
	{ label: "Table", value: "table" },
	{ label: "Board", value: "board" },
	{ label: "Calendar", value: "calendar" },
	{ label: "Gallery", value: "gallery" },
]

const LONG_DATE = new Intl.DateTimeFormat("en-US", {
	day: "numeric",
	month: "short",
	weekday: "short",
})

const COLUMN_WIDTHS: Record<string, number> = {
	checkbox: 88,
	date: 104,
	number: 88,
	person: 112,
	select: 92,
	status: 104,
	tags: 120,
}

export function optionTone(color: PropertyColor | undefined): StatusTone {
	if (isCustomPropertyColor(color)) return "default"
	switch (color) {
		case "green":
			return "done"
		case "amber":
			return "review"
		case "gray":
			return "backlog"
		case "red":
			return "error"
		default:
			return "progress"
	}
}

export function firstName(name: string): string {
	return name.trim().split(/\s+/u)[0] ?? name
}

export function formatDayHeading(day: string): string {
	return LONG_DATE.format(new Date(`${day}T00:00:00`))
}

export function columnWidth({ kind }: DatabaseColumn): number {
	return COLUMN_WIDTHS[kind] ?? 140
}

export function noteCountLabel(count: number): string {
	return `${count} ${count === 1 ? "note" : "notes"}`
}
