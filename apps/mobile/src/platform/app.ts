import Constants from "expo-constants"
import * as Linking from "expo-linking"
import * as WebBrowser from "expo-web-browser"

import type { Platform } from "./index"

function getCurrentAppVersion(): Promise<string> {
	return Promise.resolve(Constants.expoConfig?.version ?? "0.0.0")
}

export const appApi = {
	getCurrentAppVersion,
	openExternalUrl: async (url) => {
		if (await Linking.canOpenURL(url)) {
			await Linking.openURL(url)
			return
		}

		await WebBrowser.openBrowserAsync(url)
	},
} satisfies Platform["app"]
