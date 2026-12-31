import { File } from "expo-file-system"

import type { ThemeStorage } from "@/features/themes/themeStore"
import { atomicWriteAppStorageFile, ensureAppDirectory, joinUri } from "@/platform/appStorage"

let writes: Promise<void> = Promise.resolve()

function getSnapshotPath(): string {
	return joinUri(ensureAppDirectory(), "theme.json")
}

export const themeStorage: ThemeStorage = {
	read() {
		try {
			const file = new File(getSnapshotPath())
			return file.exists ? JSON.parse(file.textSync()) : null
		} catch (error) {
			console.warn("[Saved theme could not be read]", error)
			return null
		}
	},
	write(snapshot) {
		writes = writes
			.then(() => atomicWriteAppStorageFile(getSnapshotPath(), JSON.stringify(snapshot)))
			.catch((error: unknown) => console.error("[Theme could not be saved]", error))
	},
}
