import type { StatusTone } from "@/components/ui/StatusPill"
import type {
	DatabaseCell,
	DatabaseColumn,
	DatabasePage,
	DatabaseRow,
	DatabaseViewKind,
} from "@/platform/databases"
import type { MobileColors } from "@/theme/themeLook"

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

export function optionTone(color: string): StatusTone {
	if (color.startsWith("#")) return "default"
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

const LEAST_CARD_WIDTH = 160
const MOST_CARD_VALUES = 3

/** At least two cards beside each other, and more where there is room. */
export function galleryCardWidth(room: number, gap: number): number {
	const columns = Math.max(2, Math.floor((room + gap) / (LEAST_CARD_WIDTH + gap)))
	return Math.floor((room - gap * (columns - 1)) / columns)
}

/** The first values of a note, as on the desktop: what is empty or not checked says nothing. */
export function shownCells(
	{ columns, cover }: Pick<DatabasePage, "columns" | "cover">,
	row: DatabaseRow,
): { key: string; cell: DatabaseCell }[] {
	return columns
		.flatMap(({ key, kind }, place) => {
			const cell = row.cells[place]
			const isOff =
				kind === "checkbox" && cell !== "empty" && "text" in cell && cell.text === "No"
			return cell === "empty" || isOff || key === cover ? [] : [{ cell, key }]
		})
		.slice(0, MOST_CARD_VALUES)
}

function tintColor(tint: string, colors: MobileColors): string {
	switch (tint) {
		case "amber":
			return colors.warning
		case "green":
			return colors.success
		case "purple":
			return colors.violet
		default:
			return colors.pink
	}
}

/** The color of the name, from 26% to 10%, behind a card without a picture. */
export function coverGradient(tint: string, colors: MobileColors): string {
	const color = tintColor(tint, colors)
	const isHex = /^#[\da-f]{6}$/i.test(color)
	return `linear-gradient(135deg, ${isHex ? `${color}42` : color}, ${isHex ? `${color}1a` : color})`
}
