import * as ExpoClipboard from "expo-clipboard"

import type { Platform } from "./index"

export const clipboardApi = {
	readText: () => ExpoClipboard.getStringAsync(),
	writeText: async (text) => {
		await ExpoClipboard.setStringAsync(text)
	},
} satisfies Platform["clipboard"]
