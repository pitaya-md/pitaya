import { type Href, router } from "expo-router"

import { toast, toastWithUndo } from "@/features/feedback/useToast"
import { refreshTasks } from "@/features/today/tasksStore"
import { mutateNote } from "@/notes/mutateNote"
import { noteCache } from "@/notes/noteCache"
import { getSettings } from "@/platform/settingsState"
import {
	addTask,
	answerReminder,
	type ChangedTask,
	changeTask,
	type Task,
	type TaskAnswer,
	type TaskChange,
} from "@/platform/tasks"
import { assertVaultPathWritable } from "@/stores/accessStore"
import { useVaultStore } from "@/stores/vaultStore"
import { joinPath, VAULT_FILES } from "@/utils/paths"
import { reportAppError } from "@/utils/reportAppError"

const NOT_UPDATED = "Pitaya could not update this task. The note may have changed or be read-only."
const NOT_DELETED = "Pitaya could not delete this task. The note may have changed or be read-only."

export function openQuickAdd(): void {
	router.push("/quick-add" as Href)
}

/**
 * `path` is relative to the vault. The tasks are read again once the note is on the disk, also when
 * nothing changed or the note is gone, because then the list showed something old.
 */
async function changeNote(
	path: string,
	change: (text: string) => string,
	options?: { allowMissing: boolean },
): Promise<void> {
	const vaultPath = useVaultStore.getState().vault?.path
	if (!vaultPath) throw new Error("No vault is open")
	const notePath = joinPath(vaultPath, path)
	assertVaultPathWritable(notePath)
	try {
		await mutateNote(notePath, change, options)
		await noteCache.flush(notePath).catch((error: unknown) => {
			console.warn("[tasks] a note is not on the disk yet:", error)
		})
	} finally {
		await refreshTasks()
	}
}

const tasksSettings = () => getSettings().tasks

type KnownTask = Pick<Task, "line" | "path" | "source">

/** `null` when the task is gone or is another one by now. */
async function change(task: KnownTask, what: TaskChange): Promise<ChangedTask | null> {
	const changes: (ChangedTask | null)[] = []
	await changeNote(task.path, (text) => {
		const changed = changeTask(text, task, what, tasksSettings())
		changes.push(changed)
		return changed?.text ?? text
	})
	return changes.at(-1) ?? null
}

async function report(operation: string, userMessage: string, work: () => Promise<void>) {
	try {
		await work()
	} catch (cause) {
		await reportAppError({ cause, operation, source: "tasks", userMessage })
	}
}

function gone(task: Task): Error {
	return new Error(`${task.path} does not have this task anymore`)
}

export function toggleTask(task: Task): Promise<void> {
	return report("toggle-task", NOT_UPDATED, async () => {
		const changed = await change(task, "toggle")
		if (!changed) throw gone(task)
		if (task.isDone) return
		const message = changed.nextDay
			? `“${task.title}” done · next ${changed.nextDay}`
			: `Checked off in ${task.place}.md`
		const undo = { line: changed.line, path: task.path, source: changed.source }
		toastWithUndo(message, () => {
			void report("undo-task-edit", NOT_UPDATED, async () => {
				if (!(await change(undo, { undo: changed.before }))) throw gone(task)
			})
		})
	})
}

export function saveTask(
	task: Task,
	title: string,
	isDone: boolean,
	answers: TaskAnswer[],
): Promise<void> {
	return report("update-task", NOT_UPDATED, async () => {
		const save = { answers, isDone, title: title.trim() || task.title }
		if (!(await change(task, { save }))) throw gone(task)
	})
}

export function deleteTask(task: Task): Promise<void> {
	return report("delete-task", NOT_DELETED, async () => {
		if (!(await change(task, "delete"))) throw gone(task)
		toast("Task deleted")
	})
}

export async function addToInbox(text: string, answers: TaskAnswer[]): Promise<boolean> {
	try {
		await changeNote(
			VAULT_FILES.taskInbox,
			(inbox) => addTask(inbox, text, answers, tasksSettings()) ?? inbox,
			{ allowMissing: true },
		)
		return true
	} catch (error) {
		console.warn("[tasks] a task was not added:", error)
		return false
	}
}

/** A button of a message about a task of this note. Nothing happens when the task changed since. */
export async function answerTaskReminder(
	path: string,
	reminder: string,
	action: string,
): Promise<void> {
	await changeNote(path, (text) => answerReminder(text, reminder, action, tasksSettings()) ?? text)
}
