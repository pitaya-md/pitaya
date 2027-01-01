import { useVaultStore } from "@pitaya/core"
import { getPlatform, type NotificationActivation } from "@pitaya/platform"
import { joinPath, VAULT_FILES } from "@pitaya/platform/utils"
import { useSettingsStore } from "@pitaya/settings"
import { AppState } from "react-native"

import { openNote } from "@/features/navigation/routes"
import { answerTaskReminder } from "@/features/today/taskActions"
import { getTasks, refreshTasks, subscribeTasks } from "@/features/today/tasksStore"
import { planReminders, reminderActions, type TaskReminder } from "@/platform/tasks"

const PLAN_DELAY_MS = 500
const PLAN_AGAIN_MS = 30 * 60 * 1000

function toRequest(reminder: TaskReminder, silent: boolean) {
	return {
		body: reminder.body,
		fireAt: new Date(reminder.at).getTime(),
		id: reminder.id,
		silent,
		title: reminder.title,
		...(reminder.path && {
			actions: reminderActions(),
			payload: { kind: "task", path: reminder.path },
		}),
	}
}

/** A vault whose tasks were not read yet must not lose the messages that it already has. */
async function planAgain(): Promise<void> {
	const { vaultPath } = getTasks()
	if (!vaultPath) return
	const settings = useSettingsStore.getState().settings.tasks
	const reminders = await planReminders(vaultPath, settings)
	if (getTasks().vaultPath !== vaultPath) return
	const requests = reminders.map((reminder) => toRequest(reminder, !settings.sound))
	await getPlatform().notifications.schedule?.(vaultPath, requests)
}

async function answer({ actionId, notificationId, payload, scope }: NotificationActivation) {
	const path = payload?.kind === "task" ? payload.path : null
	if (typeof path !== "string" || scope !== useVaultStore.getState().vault?.path) return
	if (actionId) await answerTaskReminder(path, notificationId, actionId)
	else if (path !== VAULT_FILES.taskInbox) openNote(joinPath(scope, path))
}

export function startTaskReminders(): () => void {
	const { notifications } = getPlatform()
	let timer: ReturnType<typeof setTimeout> | null = null
	const planSoon = () => {
		if (timer) clearTimeout(timer)
		timer = setTimeout(() => {
			timer = null
			planAgain().catch((error) => console.warn("[tasks] the reminders were not set:", error))
		}, PLAN_DELAY_MS)
	}
	const waiting: NotificationActivation[] = []
	const answerWaiting = () => {
		if (!getTasks().vaultPath) return
		for (const activation of waiting.splice(0)) {
			answer(activation).catch((error) =>
				console.warn("[tasks] a reminder was not answered:", error),
			)
		}
	}
	const unsubscribes = [
		subscribeTasks(() => {
			planSoon()
			answerWaiting()
		}),
		useSettingsStore.subscribe((state, previous) => {
			if (state.settings.tasks !== previous.settings.tasks) planSoon()
		}),
		notifications.onActivation?.((activation) => {
			waiting.push(activation)
			answerWaiting()
		}),
	]
	const interval = setInterval(planSoon, PLAN_AGAIN_MS)
	// The day, or what Android allows, may have changed while the app was away.
	const appState = AppState.addEventListener("change", (state) => {
		if (state !== "active") return
		void refreshTasks()
		planSoon()
	})
	return () => {
		if (timer) clearTimeout(timer)
		clearInterval(interval)
		appState.remove()
		for (const unsubscribe of unsubscribes) unsubscribe?.()
	}
}
