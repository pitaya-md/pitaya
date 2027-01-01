import { isClockTime, isIsoDate } from "./dates"
import { formatRepeat, parseRepeat } from "./recurrence"
import type { TaskFields, TaskPatch, TaskReminder } from "./types"

const TASK_LINE_PATTERN =
	/^((?:[ \t]*>[ \t]?)*[ \t]*(?:[-*+]|\d{1,9}[.)])[ \t]+)\[([ xX])\](?:[ \t]+(.*))?$/
const BLOCK_ID_PATTERN = /(\s+\^[A-Za-z0-9-]+)\s*$/
const DUE_TOKEN = /📅️?\s*(\d{4}-\d{2}-\d{2})(?:\s+(\d{2}:\d{2}))?/u
const REMINDER_TOKEN = /⏰️?\s*(?:(\d{4}-\d{2}-\d{2})\s+)?(\d{2}:\d{2})/u
const REPEAT_TOKEN =
	/🔁️?\s*((?:every\s+(?:\d+\s+)?(?:day|week|month|year)s?(?:\s+on\s+the\s+\d{1,2}(?:st|nd|rd|th)?)?|daily|weekly|monthly|yearly)(?:\s+when\s+done)?)(?![\p{L}\p{N}])/iu
const DONE_TOKEN = /✅️?\s*(\d{4}-\d{2}-\d{2})/u

type TokenKind = "due" | "reminder" | "repeat" | "done"

const TOKEN_ORDER: readonly TokenKind[] = ["due", "reminder", "repeat", "done"]

interface TokenSpan {
	start: number
	end: number
}

interface ParsedTaskLine {
	prefix: string
	marker: string
	text: string
	blockId: string
	spans: Partial<Record<TokenKind, TokenSpan>>
	fields: TaskFields
}

function maskSpan(masked: string, span: TokenSpan): string {
	return `${masked.slice(0, span.start)}${" ".repeat(span.end - span.start)}${masked.slice(span.end)}`
}

function parseTaskLineParts(line: string): ParsedTaskLine | null {
	const lineMatch = TASK_LINE_PATTERN.exec(line)
	if (!lineMatch) return null
	const body = lineMatch[3] ?? ""
	const blockMatch = BLOCK_ID_PATTERN.exec(body)
	const text = blockMatch ? body.slice(0, blockMatch.index) : body
	const marker = lineMatch[2] ?? " "
	const fields: TaskFields = { status: marker === " " ? "open" : "done", title: "" }
	const spans: ParsedTaskLine["spans"] = {}
	let masked = text

	const take = (kind: TokenKind, match: RegExpExecArray) => {
		const span = { start: match.index, end: match.index + match[0].length }
		spans[kind] = span
		masked = maskSpan(masked, span)
	}

	const dueMatch = DUE_TOKEN.exec(masked)
	if (dueMatch?.[1] && isIsoDate(dueMatch[1]) && (!dueMatch[2] || isClockTime(dueMatch[2]))) {
		fields.due = dueMatch[1]
		if (dueMatch[2]) fields.time = dueMatch[2]
		take("due", dueMatch)
	}

	const reminderMatch = REMINDER_TOKEN.exec(masked)
	if (
		reminderMatch?.[2] &&
		isClockTime(reminderMatch[2]) &&
		(!reminderMatch[1] || isIsoDate(reminderMatch[1]))
	) {
		const reminder: TaskReminder = { time: reminderMatch[2] }
		if (reminderMatch[1] && reminderMatch[1] !== fields.due) reminder.date = reminderMatch[1]
		fields.reminder = reminder
		take("reminder", reminderMatch)
	}

	const repeatMatch = REPEAT_TOKEN.exec(masked)
	const repeat = repeatMatch?.[1] ? parseRepeat(repeatMatch[1]) : undefined
	if (repeatMatch && repeat) {
		fields.repeat = repeat
		take("repeat", repeatMatch)
	}

	const doneMatch = DONE_TOKEN.exec(masked)
	if (doneMatch?.[1] && isIsoDate(doneMatch[1])) {
		fields.doneDate = doneMatch[1]
		take("done", doneMatch)
	}

	fields.title = masked.replace(/\s+/g, " ").trim()
	return {
		prefix: lineMatch[1] ?? "",
		marker,
		text,
		blockId: blockMatch?.[1] ?? "",
		spans,
		fields,
	}
}

export function parseTaskLine(line: string): TaskFields | null {
	return parseTaskLineParts(line)?.fields ?? null
}

export function isTaskLine(line: string): boolean {
	return TASK_LINE_PATTERN.test(line)
}

function formatToken(kind: TokenKind, fields: TaskFields): string | null {
	switch (kind) {
		case "due":
			if (!fields.due) return null
			return fields.time ? `📅 ${fields.due} ${fields.time}` : `📅 ${fields.due}`
		case "reminder": {
			if (!fields.reminder) return null
			const date =
				fields.reminder.date && fields.reminder.date !== fields.due
					? `${fields.reminder.date} `
					: ""
			return `⏰ ${date}${fields.reminder.time}`
		}
		case "repeat":
			return fields.repeat ? `🔁 ${formatRepeat(fields.repeat)}` : null
		case "done":
			return fields.status === "done" && fields.doneDate ? `✅ ${fields.doneDate}` : null
	}
}

function formatTaskText(fields: TaskFields): string {
	const parts = fields.title ? [fields.title] : []
	for (const kind of TOKEN_ORDER) {
		const token = formatToken(kind, fields)
		if (token) parts.push(token)
	}
	return parts.join(" ")
}

function applyPatchToFields(fields: TaskFields, patch: TaskPatch): TaskFields {
	const next: TaskFields = { ...fields }
	for (const key of Object.keys(patch) as (keyof TaskPatch)[]) {
		const value = patch[key]
		if (value === null) {
			delete next[key as Exclude<keyof TaskFields, "status" | "title">]
		} else if (value !== undefined) {
			Object.assign(next, { [key]: value })
		}
	}
	if (!next.due) delete next.time
	if (next.reminder && !next.reminder.date && !next.due) delete next.reminder
	return next
}

function removeSpan(text: string, span: TokenSpan): string {
	let { start, end } = span
	while (start > 0 && /[ \t]/.test(text.charAt(start - 1))) start--
	if (start === 0) while (end < text.length && /[ \t]/.test(text.charAt(end))) end++
	return `${text.slice(0, start)}${text.slice(end)}`
}

function rewriteTaskText(parsed: ParsedTaskLine, next: TaskFields): string {
	if (next.title !== parsed.fields.title) return formatTaskText(next)
	let text = parsed.text
	const appended: string[] = []
	const edits = TOKEN_ORDER.flatMap((kind) => {
		const previousToken = formatToken(kind, parsed.fields)
		const nextToken = formatToken(kind, next)
		const span = parsed.spans[kind]
		if (previousToken === nextToken && (span || !nextToken)) return []
		if (!span) {
			if (nextToken) appended.push(nextToken)
			return []
		}
		return [{ span, token: nextToken }]
	}).sort((left, right) => right.span.start - left.span.start)
	for (const { span, token } of edits) {
		text = token
			? `${text.slice(0, span.start)}${token}${text.slice(span.end)}`
			: removeSpan(text, span)
	}
	if (appended.length === 0) return text
	const base = text.trimEnd()
	return base ? `${base} ${appended.join(" ")}` : appended.join(" ")
}

export function applyTaskPatch(line: string, patch: TaskPatch): string {
	const parsed = parseTaskLineParts(line)
	if (!parsed) return line
	const next = applyPatchToFields(parsed.fields, patch)
	const marker =
		next.status === parsed.fields.status ? parsed.marker : next.status === "done" ? "x" : " "
	const body = `${rewriteTaskText(parsed, next)}${parsed.blockId}`
	return body ? `${parsed.prefix}[${marker}] ${body}` : `${parsed.prefix}[${marker}]`
}
