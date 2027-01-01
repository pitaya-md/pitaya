import { addDays, daysBetween } from "./dates"
import { applyTaskPatch, parseTaskLine } from "./parse"
import { nextOccurrence, nextOccurrenceAfter } from "./recurrence"
import type { IsoDate } from "./types"

export interface TaskCompletionResult {
	line: string
	nextDue?: IsoDate
}

export function toggleTaskLine(line: string, today: IsoDate): TaskCompletionResult {
	const fields = parseTaskLine(line)
	if (!fields) return { line }
	if (fields.status === "done") {
		return { line: applyTaskPatch(line, { status: "open", doneDate: null }) }
	}
	if (fields.repeat && (fields.due || fields.repeat.whenDone)) {
		const nextDue = fields.repeat.whenDone
			? nextOccurrence(today, fields.repeat)
			: nextOccurrenceAfter(fields.due ?? today, fields.repeat, today)
		const shift = daysBetween(fields.due ?? today, nextDue)
		const reminder = fields.reminder?.date
			? { ...fields.reminder, date: addDays(fields.reminder.date, shift) }
			: undefined
		return {
			line: applyTaskPatch(line, reminder ? { due: nextDue, reminder } : { due: nextDue }),
			nextDue,
		}
	}
	return { line: applyTaskPatch(line, { status: "done", doneDate: today }) }
}
