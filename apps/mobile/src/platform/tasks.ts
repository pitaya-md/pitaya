import type { TasksSettings } from "@pitaya/settings"

import { askCoreNow } from "./core"
import { askVault, toCorePath } from "./coreVaults"

/** What the tasks of a vault are, as the core says it. Paths are relative to the vault. */
export interface Task {
	/** Stays the same while the task keeps its title. */
	id: string
	path: string
	/** Counts from zero, from the start of the file. */
	line: number
	/** The whole line. */
	source: string
	title: string
	isDone: boolean
	isLate: boolean
	day: string | null
	time: string | null
	repeat: string | null
	reminder: string | null
	/** The name of its note. */
	place: string
}

export interface TaskSection {
	title: string
	tasks: Task[]
}

export interface TaskLists {
	/** What is late, due and completed today. */
	today: TaskSection[]
	/** A section for each day. */
	upcoming: TaskSection[]
	undated: TaskSection[]
	/** How many are late or due today. */
	dueCount: number
}

/** One answer in a form. Dates are `2026-10-05`, times `09:30` and repetitions `every 3 days`. */
export type TaskAnswer =
	| { due: string | null }
	| { time: string | null }
	| { repeat: string | null }
	/** `none`, `morning`, or how many minutes before. */
	| { remind: string }

/** What a form shows after its answers. */
export interface TaskForm {
	title: string
	/** Whether the text of a new task says when. */
	saysWhen: boolean
	due: string | null
	day: string | null
	time: string | null
	repeat: string | null
	repeatLabel: string | null
	/** As in `TaskAnswer`, or `custom` when it was written by hand. */
	remind: string
	remindLabel: string | null
}

export type TaskChange =
	| "toggle"
	| "delete"
	| { save: { title: string; isDone: boolean; answers: TaskAnswer[] } }
	/** The line from before a change. */
	| { undo: string }

export interface ChangedTask {
	/** The whole note. */
	text: string
	line: number
	source: string
	before: string
	/** When a task that repeats comes again. */
	nextDay: string | null
}

export interface TaskReminder {
	id: string
	/** On the clock of the phone, without a time zone. */
	at: string
	title: string
	body: string
	/** The note of the task. `null` for the digest of a day. */
	path: string | null
}

const pad = (value: number) => String(value).padStart(2, "0")

export function toLocalDate(date: Date): string {
	return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`
}

function toLocalTime(date: Date): string {
	const clock = [date.getHours(), date.getMinutes(), date.getSeconds()].map(pad)
	return `${toLocalDate(date)}T${clock.join(":")}`
}

const today = () => toLocalDate(new Date())

export async function readTaskLists(vaultPath: string): Promise<TaskLists> {
	const vault = await toCorePath(vaultPath)
	return JSON.parse(await askVault(vault, (core, location) => core.taskLists(location, today())))
}

/** The messages that come next, and those of the last hours. */
export async function planReminders(
	vaultPath: string,
	settings: TasksSettings,
): Promise<TaskReminder[]> {
	const vault = await toCorePath(vaultPath)
	const now = toLocalTime(new Date())
	return JSON.parse(
		await askVault(vault, (core, location) =>
			core.planReminders(location, now, JSON.stringify(settings)),
		),
	)
}

/** `source` is the line of a task that is there, and `text` is what the person typed. */
export function readTaskForm(
	source: string | null,
	text: string,
	answers: TaskAnswer[],
	settings: TasksSettings,
): TaskForm {
	return JSON.parse(
		askCoreNow((core) =>
			core.readTaskForm(source, text, JSON.stringify(answers), today(), JSON.stringify(settings)),
		),
	)
}

/** `null` when the task is gone or is another one by now. */
export function changeTask(
	text: string,
	task: { line: number; source: string },
	change: TaskChange,
	settings: TasksSettings,
): ChangedTask | null {
	const changed = askCoreNow((core) =>
		core.changeTask(
			text,
			task.line,
			task.source,
			JSON.stringify(change),
			today(),
			JSON.stringify(settings),
		),
	)
	return changed ? JSON.parse(changed) : null
}

/** The text of the inbox with one more task. `null` when the text names no task. */
export function addTask(
	inbox: string,
	text: string,
	answers: TaskAnswer[],
	settings: TasksSettings,
): string | null {
	return askCoreNow((core) =>
		core.addTask(inbox, text, JSON.stringify(answers), today(), JSON.stringify(settings)),
	)
}

/** The buttons of a message about a task. */
export function reminderActions(): { id: string; label: string }[] {
	return JSON.parse(askCoreNow((core) => core.reminderActions()))
}

/** The note after a button of a message. `null` when its task is not as the message said anymore. */
export function answerReminder(
	text: string,
	reminder: string,
	action: string,
	settings: TasksSettings,
): string | null {
	return askCoreNow((core) =>
		core.answerReminder(text, reminder, action, toLocalTime(new Date()), JSON.stringify(settings)),
	)
}
