import { ensureAppDirectory } from "./appStorage"
import type { Platform } from "./index"

export const storageApi = {
	getAppDataDir: async () => ensureAppDirectory(),
} satisfies Platform["storage"]
