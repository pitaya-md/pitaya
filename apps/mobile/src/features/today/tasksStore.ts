import { useSyncExternalStore } from "react"

import { useNoteIndexStore } from "@/notes/noteIndex"
import { readTaskLists, type Task, type TaskLists } from "@/platform/tasks"
import { useVaultStore } from "@/stores/vaultStore"
import { oneAtATime } from "@/utils/oneAtATime"

interface VaultTasks extends TaskLists {
	/** `null` until the tasks of the vault were read. */
	vaultPath: string | null
}

const noTasks: VaultTasks = { dueCount: 0, today: [], undated: [], upcoming: [], vaultPath: null }

const listeners = new Set<() => void>()
let current = noTasks

function show(tasks: VaultTasks): void {
	if (JSON.stringify(tasks) === JSON.stringify(current)) return
	current = tasks
	for (const listener of listeners) listener()
}

export function subscribeTasks(listener: () => void): () => void {
	listeners.add(listener)
	return () => {
		listeners.delete(listener)
	}
}

export function getTasks(): VaultTasks {
	return current
}

export function useTasks(): VaultTasks {
	return useSyncExternalStore(subscribeTasks, getTasks, getTasks)
}

const readTasks = oneAtATime(async () => {
	const vaultPath = useVaultStore.getState().vault?.path
	if (!vaultPath) return
	const lists = await readTaskLists(vaultPath)
	if (useVaultStore.getState().vault?.path === vaultPath) show({ ...lists, vaultPath })
})

/** Reads the tasks that the notes have on the disk now. */
export function refreshTasks(): Promise<void> {
	return readTasks().catch((error) => console.warn("[tasks] the tasks were not read:", error))
}

export function findTask({ today, undated, upcoming }: TaskLists, id: string): Task | undefined {
	const sections = [...today, ...upcoming, ...undated]
	return sections.flatMap((section) => section.tasks).find((task) => task.id === id)
}

export function startTasks(): () => void {
	const unsubscribes = [
		useVaultStore.subscribe((state, previous) => {
			if (state.vault?.path !== previous.vault?.path) show(noTasks)
		}),
		useNoteIndexStore.subscribe((state, previous) => {
			if (state.version !== previous.version) void refreshTasks()
		}),
	]
	return () => {
		for (const unsubscribe of unsubscribes) unsubscribe()
	}
}
