import { activeServerUrl } from "./activeServer"
import type { Platform } from "./index"
import { getServerDeviceId } from "./session"

export const deviceApi = {
	getDeviceId: () => getServerDeviceId(activeServerUrl()),
} satisfies Platform["device"]
