import type { IsoDate } from "./types"

const ISO_DATE_PATTERN = /^(\d{4})-(\d{2})-(\d{2})$/
const CLOCK_TIME_PATTERN = /^([01]\d|2[0-3]):([0-5]\d)$/

function pad(value: number): string {
	return String(value).padStart(2, "0")
}

export function isIsoDate(value: string): boolean {
	const match = ISO_DATE_PATTERN.exec(value)
	if (!match) return false
	const date = parseIsoDate(value)
	return date.getMonth() === Number(match[2]) - 1 && date.getDate() === Number(match[3])
}

export function isClockTime(value: string): boolean {
	return CLOCK_TIME_PATTERN.test(value)
}

export function parseIsoDate(value: IsoDate): Date {
	const [year, month, day] = value.split("-").map(Number)
	return new Date(year ?? 1970, (month ?? 1) - 1, day ?? 1)
}

export function toIsoDate(date: Date): IsoDate {
	return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`
}

export function addDays(date: IsoDate, days: number): IsoDate {
	const value = parseIsoDate(date)
	value.setDate(value.getDate() + days)
	return toIsoDate(value)
}

export function addMonths(date: IsoDate, months: number, dayOfMonth?: number): IsoDate {
	const value = parseIsoDate(date)
	const targetDay = dayOfMonth ?? value.getDate()
	value.setDate(1)
	value.setMonth(value.getMonth() + months)
	const lastDay = new Date(value.getFullYear(), value.getMonth() + 1, 0).getDate()
	value.setDate(Math.min(targetDay, lastDay))
	return toIsoDate(value)
}

export function daysBetween(from: IsoDate, to: IsoDate): number {
	const start = parseIsoDate(from)
	const end = parseIsoDate(to)
	return Math.round((end.getTime() - start.getTime()) / 86_400_000)
}
