import { getPlatform, type NativeNotificationRequest } from "@/platform"

export type CoreNotification = Omit<NativeNotificationRequest, "source">

export async function sendCoreNotification(notification: CoreNotification): Promise<boolean> {
	const result = await getPlatform().notifications.send({
		...notification,
		source: "core",
	})
	return result.delivered
}
