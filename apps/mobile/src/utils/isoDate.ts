/** A day on the calendar of the person, as `YYYY-MM-DD`. */
type IsoDate = string

function pad(value: number): string {
	return String(value).padStart(2, "0")
}

export function parseIsoDate(value: IsoDate): Date {
	const [year, month, day] = value.split("-").map(Number)
	return new Date(year ?? 1970, (month ?? 1) - 1, day ?? 1)
}

export function toIsoDate(date: Date): IsoDate {
	return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`
}

/** The same day, or `dayOfMonth`, some months away. In a month that is shorter it is the last one. */
export function addMonths(date: IsoDate, months: number, dayOfMonth?: number): IsoDate {
	const value = parseIsoDate(date)
	const day = dayOfMonth ?? value.getDate()
	value.setDate(1)
	value.setMonth(value.getMonth() + months)
	const lastDay = new Date(value.getFullYear(), value.getMonth() + 1, 0).getDate()
	value.setDate(Math.min(day, lastDay))
	return toIsoDate(value)
}
