export type IsoDate = string
export type ClockTime = string

export type RepeatUnit = "day" | "week" | "month" | "year"

export interface TaskRepeat {
	unit: RepeatUnit
	interval: number
	dayOfMonth?: number
	whenDone?: boolean
}

export interface TaskReminder {
	date?: IsoDate
	time: ClockTime
}

export type TaskStatus = "open" | "done"

export interface TaskFields {
	status: TaskStatus
	title: string
	due?: IsoDate
	time?: ClockTime
	reminder?: TaskReminder
	repeat?: TaskRepeat
	doneDate?: IsoDate
}

export type TaskPatch = Partial<{
	status: TaskStatus
	title: string
	due: IsoDate | null
	time: ClockTime | null
	reminder: TaskReminder | null
	repeat: TaskRepeat | null
	doneDate: IsoDate | null
}>
