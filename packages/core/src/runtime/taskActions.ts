import { useSettingsStore } from "@pitaya/settings"
import {
	detectReminderPreset,
	formatRelativeDay,
	type QuickAddResult,
	resolveReminderPreset,
	type Task,
	type TaskReminder,
	taskSourceName,
	toIsoDate,
} from "@pitaya/tasks"
import { type TaskLineEdit, useTasksStore } from "../stores/tasksStore"
import { reportAppError } from "../utils/reportAppError"

export function getTaskSource(task: Task, inboxPath: string | null): string {
	return taskSourceName(task.path, inboxPath ?? undefined)
}

const REMINDER_PRESET_LABELS: Record<string, string> = {
	at: "At time",
	"5": "5 min before",
	"15": "15 min before",
	"60": "1 hour before",
}

export function describeTaskReminder(
	task: Task,
	untimedReminderTime: string,
	today: string,
): string {
	if (!task.reminder) return ""
	const preset = detectReminderPreset(task, untimedReminderTime)
	if (preset === "morning") return `Morning of, ${task.reminder.time}`
	if (preset && preset !== "custom") return REMINDER_PRESET_LABELS[preset] ?? task.reminder.time
	if (task.reminder.date && task.reminder.date !== task.due) {
		return `${formatRelativeDay(task.reminder.date, today)} ${task.reminder.time}`
	}
	return task.reminder.time
}

function reportTaskError(operation: string, error: unknown): void {
	void reportAppError({
		operation,
		source: "tasks",
		cause: error,
		userMessage: "Pitaya could not update this task. The note may have changed or be read-only.",
	})
}

export async function toggleTaskWithUndo(
	task: Task,
	inboxPath: string | null,
	onUndoable: (message: string, edit: TaskLineEdit) => void,
): Promise<void> {
	try {
		const edit = await useTasksStore.getState().toggleTask(task)
		if (!edit || task.status === "done") return
		const today = toIsoDate(new Date())
		const message = edit.nextDue
			? `“${task.title}” done · next ${formatRelativeDay(edit.nextDue, today)}`
			: `Checked off in ${getTaskSource(task, inboxPath)}`
		onUndoable(message, edit)
	} catch (error) {
		reportTaskError("toggle-task", error)
	}
}

export async function revertTaskEditSafely(edit: TaskLineEdit): Promise<void> {
	try {
		await useTasksStore.getState().revertTaskEdit(edit)
	} catch (error) {
		reportTaskError("undo-task-edit", error)
	}
}

/** `reminder` replaces the one of the settings, and `null` adds the task without one. */
export async function addTaskFromQuickAdd(
	parsed: QuickAddResult,
	reminder?: TaskReminder | null,
): Promise<boolean> {
	if (!parsed.title) return false
	const settings = useSettingsStore.getState().settings.tasks
	const usualReminder =
		parsed.due && parsed.time
			? resolveReminderPreset(
					settings.defaultReminder,
					parsed.due,
					parsed.time,
					settings.untimedReminderTime,
				)
			: undefined
	try {
		const edit = await useTasksStore.getState().addTask({
			status: "open",
			title: parsed.title,
			due: parsed.due,
			time: parsed.time,
			repeat: parsed.repeat,
			reminder: reminder === undefined ? usualReminder : (reminder ?? undefined),
		})
		return edit !== null
	} catch (error) {
		reportTaskError("add-task", error)
		return false
	}
}
