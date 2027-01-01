import { registerCommands } from "@pitaya/commands"
import { initPlatform } from "@pitaya/platform"

import { registerMobileAppCommands } from "@/bootstrap/appCommands"
import { installMobileCrypto } from "@/bootstrap/crypto"
import { createNoteCommands } from "@/features/editor/noteCommands"
import { noteEditors } from "@/features/editor/noteEditors"
import { restoreMobileTheme } from "@/features/themes/themeSync"
import { expoPlatform } from "@/platform/expo-platform"

let initialized = false

export function initializeMobileHost(): void {
	if (initialized) return
	initialized = true
	installMobileCrypto()
	initPlatform(expoPlatform)
	restoreMobileTheme()
	registerMobileAppCommands()
	registerCommands(createNoteCommands(noteEditors.run))
}
