import { getPlatform, type NoteTask } from "@pitaya/platform"
import { joinPath, VAULT_FILES } from "@pitaya/platform/utils"
import {
	applyTaskPatch,
	createTaskLine,
	locateTaskLine,
	snoozeTaskLine,
	type Task,
	type TaskFields,
	type TaskPatch,
	type TaskRef,
	toggleTaskLine,
	toIsoDate,
} from "@pitaya/tasks"
import { create } from "zustand"
import { devtools } from "zustand/middleware"
import { noteCache } from "../noteCache"
import { mutateNote } from "../notes/mutateNote"
import { oneAtATime } from "../utils/oneAtATime"
import { assertVaultPathWritable } from "./accessStore"
import { useVaultStore } from "./vaultStore"

export interface TaskLineEdit {
	path: string
	line: number
	previous: string
	next: string
	nextDue?: string
}

export interface TasksState {
	/** Those of the inbox first. */
	tasks: readonly Task[]
	/** `null` until the tasks of the vault were read. */
	inboxPath: string | null

	/** Reads the tasks that the notes have on the disk now. */
	refresh: () => Promise<void>

	toggleTask: (task: TaskRef) => Promise<TaskLineEdit | null>
	updateTask: (task: TaskRef, patch: TaskPatch) => Promise<TaskLineEdit | null>
	snoozeTask: (task: TaskRef, until: Date) => Promise<TaskLineEdit | null>
	transformTask: (
		task: TaskRef,
		transform: (line: string) => string,
	) => Promise<TaskLineEdit | null>
	revertTaskEdit: (edit: TaskLineEdit) => Promise<void>
	addTask: (fields: TaskFields) => Promise<TaskLineEdit | null>
}

function toTasks(found: readonly NoteTask[]): Task[] {
	const occurrences = new Map<string, number>()
	return found.map((task) => {
		const key = `${task.path}::${task.title}`
		const occurrence = occurrences.get(key) ?? 0
		occurrences.set(key, occurrence + 1)
		return {
			id: `${key}::${occurrence}`,
			path: task.path,
			line: task.line,
			raw: task.source,
			status: task.isDone ? "done" : "open",
			title: task.title,
			due: task.due ?? undefined,
			time: task.time ?? undefined,
			reminder: task.reminder
				? { date: task.reminder.date ?? undefined, time: task.reminder.time }
				: undefined,
			repeat: task.repeat
				? {
						unit: task.repeat.unit,
						interval: task.repeat.interval,
						dayOfMonth: task.repeat.dayOfMonth ?? undefined,
						whenDone: task.repeat.whenDone || undefined,
					}
				: undefined,
			doneDate: task.done ?? undefined,
		}
	})
}

export const useTasksStore = create<TasksState>()(
	devtools(
		(set, get) => {
			/** The edit is already made, so a failure here must not look like a failed edit. */
			const readAgain = async (path: string) => {
				try {
					await noteCache.flush(path)
					await get().refresh()
				} catch (error) {
					console.warn("[tasks] the tasks were not read after an edit:", error)
				}
			}

			const rewriteTaskLine = async (
				ref: TaskRef,
				transform: (line: string) => { line: string; nextDue?: string },
			): Promise<TaskLineEdit | null> => {
				assertVaultPathWritable(ref.path)
				let edit: TaskLineEdit | null = null
				const mutation = await mutateNote(ref.path, (content) => {
					edit = null
					const lineBreak = content.includes("\r\n") ? "\r\n" : "\n"
					const lines = content.split(/\r?\n/)
					const index = locateTaskLine(lines, ref)
					const previous = lines[index]
					if (previous === undefined) return content
					const result = transform(previous)
					if (result.line === previous) return content
					lines[index] = result.line
					edit = {
						path: ref.path,
						line: index,
						previous,
						next: result.line,
						nextDue: result.nextDue,
					}
					return lines.join(lineBreak)
				})
				if (!mutation) return null
				await readAgain(ref.path)
				return edit
			}

			return {
				tasks: [],
				inboxPath: null,

				refresh: oneAtATime(async () => {
					const vaultPath = useVaultStore.getState().vault?.path
					if (!vaultPath) return
					const found = await getPlatform().noteIndex.tasks(vaultPath)
					if (useVaultStore.getState().vault?.path !== vaultPath) return
					const tasks = toTasks(found)
					const inboxPath = joinPath(vaultPath, VAULT_FILES.taskInbox)
					const isSame =
						get().inboxPath === inboxPath && JSON.stringify(get().tasks) === JSON.stringify(tasks)
					if (!isSame) set({ inboxPath, tasks })
				}),

				toggleTask: (task) =>
					rewriteTaskLine(task, (line) => toggleTaskLine(line, toIsoDate(new Date()))),

				updateTask: (task, patch) =>
					rewriteTaskLine(task, (line) => ({ line: applyTaskPatch(line, patch) })),

				snoozeTask: (task, until) =>
					rewriteTaskLine(task, (line) => ({ line: snoozeTaskLine(line, until) })),

				transformTask: (task, transform) =>
					rewriteTaskLine(task, (line) => ({ line: transform(line) })),

				revertTaskEdit: async (edit) => {
					await rewriteTaskLine({ path: edit.path, line: edit.line, raw: edit.next }, () => ({
						line: edit.previous,
					}))
				},

				addTask: async (fields) => {
					const vaultPath = useVaultStore.getState().vault?.path
					if (!vaultPath || !fields.title.trim()) return null
					const inboxPath = joinPath(vaultPath, VAULT_FILES.taskInbox)
					const line = createTaskLine(fields)
					let lineIndex = 0
					const mutation = await mutateNote(
						inboxPath,
						(content) => {
							const prefix =
								content.length === 0 || content.endsWith("\n") ? content : `${content}\n`
							lineIndex = prefix.split("\n").length - 1
							return `${prefix}${line}\n`
						},
						{ allowMissing: true },
					)
					if (!mutation) return null
					await readAgain(inboxPath)
					return { path: inboxPath, line: lineIndex, previous: "", next: line }
				},
			}
		},
		{ name: "tasksStore" },
	),
)

export function findTaskById({ tasks }: Pick<TasksState, "tasks">, id: string): Task | undefined {
	return tasks.find((task) => task.id === id)
}
