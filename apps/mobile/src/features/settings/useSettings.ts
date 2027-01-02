import { useSyncExternalStore } from "react"

import type { AppSettings } from "@/platform/settings"
import { changeSettings, getSettings, subscribeSettings } from "@/platform/settingsState"
import { reportAppError } from "@/utils/reportAppError"

/** `select` returns a part of the settings, not a new object. */
export function useSettings<T>(select: (settings: AppSettings) => T): T {
	const getSnapshot = () => select(getSettings())
	return useSyncExternalStore(subscribeSettings, getSnapshot, getSnapshot)
}

/** For a control on a screen, which has nothing to do when the change is not saved. */
export function updateSetting<
	Section extends keyof AppSettings,
	Key extends keyof AppSettings[Section],
>(section: Section, key: Key, value: AppSettings[Section][Key]): void {
	changeSettings({ [section]: { [key]: value } }).catch((cause: unknown) =>
		reportAppError({
			operation: "update-setting",
			source: "mobile-settings",
			cause,
			userMessage: "Unable to save this setting.",
		}),
	)
}
