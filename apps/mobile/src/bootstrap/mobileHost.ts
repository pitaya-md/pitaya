import { initializeCoreProperties } from "@pitaya/core"
import { initPlatform } from "@pitaya/platform"

import { registerMobileAppCommands } from "@/bootstrap/appCommands"
import { installMobileCrypto } from "@/bootstrap/crypto"
import { registerMobileMarketplace } from "@/bootstrap/marketplace"
import { restoreMobileTheme } from "@/features/themes/themeSync"
import { expoPlatform } from "@/platform/expo-platform"

let initialized = false

export function initializeMobileHost(): void {
	if (initialized) return
	initialized = true
	installMobileCrypto()
	initPlatform(expoPlatform)
	restoreMobileTheme()
	initializeCoreProperties({ createId: () => crypto.randomUUID(), deviceType: "mobile" })
	registerMobileAppCommands()
	registerMobileMarketplace()
}
