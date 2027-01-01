import { Alert, Platform } from "react-native"

import {
	loadNotificationPermission,
	requestNotificationPermission,
} from "@/features/notifications/notificationsAdapter"
import {
	ensureAppDirectory,
	joinUri,
	readAppStorageJson,
	writeAppStorageJson,
} from "@/platform/appStorage"
import { askToRemindOnTime, canRemindOnTime } from "@/platform/notifications"

const PLATFORM_NAME = Platform.OS === "ios" ? "iOS" : "Android"
const PROMPT_TITLE = "Get reminded on time"
const PROMPT_BODY = `Pitaya only notifies you for tasks with ⏰, the daily digest and, if you want, when someone mentions you. ${PLATFORM_NAME} asks you next.`
const ON_TIME_TITLE = "Reminders at the exact time"
const ON_TIME_BODY =
	"Android can show a reminder up to an hour late. To get it on time, allow Pitaya to set alarms and reminders."

/** What a new reminder already asked for. Later the settings have both. */
interface Asked {
	notifications?: true
	onTime?: true
}

const askedFile = () => joinUri(ensureAppDirectory(), "reminder-prompts.json")

function confirm(title: string, body: string): Promise<boolean> {
	return new Promise((resolve) => {
		Alert.alert(
			title,
			body,
			[
				{ onPress: () => resolve(false), style: "cancel", text: "Not now" },
				{ onPress: () => resolve(true), text: "Continue" },
			],
			{ cancelable: true, onDismiss: () => resolve(false) },
		)
	})
}

export async function promptNotificationPermission(): Promise<boolean> {
	if (!(await confirm(PROMPT_TITLE, PROMPT_BODY))) return false
	return (await requestNotificationPermission()) === "granted"
}

async function askOnce(): Promise<void> {
	const asked = (await readAppStorageJson<Asked>(askedFile())) ?? {}
	let isAllowed = (await loadNotificationPermission()) === "granted"
	if (!isAllowed && !asked.notifications) {
		asked.notifications = true
		await writeAppStorageJson(askedFile(), asked)
		isAllowed = await promptNotificationPermission()
	}
	if (!isAllowed || asked.onTime || (await canRemindOnTime())) return
	await writeAppStorageJson(askedFile(), { ...asked, onTime: true })
	if (await confirm(ON_TIME_TITLE, ON_TIME_BODY)) await askToRemindOnTime()
}

/** After a person set a reminder: asks once for each thing that it needs to show, and on time. */
export function askForReminders(): void {
	askOnce().catch((error) => console.warn("[notifications] the access was not asked for:", error))
}
