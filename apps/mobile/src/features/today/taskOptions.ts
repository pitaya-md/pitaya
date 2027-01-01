import type { ChoiceOption } from "@/features/today/taskFormTypes"

export const NONE = "none"

export const timeChoices: ChoiceOption[] = [
	{ label: "None", value: NONE },
	{ label: "9:00", value: "09:00" },
	{ label: "13:00", value: "13:00" },
	{ label: "17:00", value: "17:00" },
]

export const repeatChoices: ChoiceOption[] = [
	{ label: "None", value: NONE },
	{ label: "Daily", value: "every day" },
	{ label: "Weekly", value: "every week" },
	{ label: "Monthly", value: "every month" },
	{ label: "Every 3 days", value: "every 3 days" },
]

export const remindChoices: ChoiceOption[] = [
	{ label: "None", value: NONE },
	{ label: "At time", value: "0" },
	{ label: "15 min before", value: "15" },
	{ label: "Morning of", value: "morning" },
]

/** A task can have what no choice offers, such as a time of its own. */
export function withCurrent(choices: ChoiceOption[], value: string, label: string): ChoiceOption[] {
	const isOffered = choices.some((choice) => choice.value === value)
	return isOffered ? choices : [...choices, { label, value }]
}
