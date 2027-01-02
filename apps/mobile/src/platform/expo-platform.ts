import { appApi } from "./app"
import { appearanceApi } from "./appearance"
import { appUpdatesApi } from "./appUpdates"
import { clipboardApi } from "./clipboard"
import { deviceApi } from "./device"
import { dialogApi } from "./dialog"
import { fsApi } from "./fs"
import { httpApi } from "./http"
import type { Platform } from "./index"
import { noteIndexApi } from "./noteIndex"
import { notificationsApi } from "./notifications"
import { noteStampsApi } from "./properties"
import { accountApi, devicesApi, membersApi } from "./serverApi"
import { sharesApi } from "./shares"
import { storageApi } from "./storage"
import { syncApi } from "./sync"
import { vaultApi } from "./vault"
import { windowApi } from "./window"

export const expoPlatform: Platform = {
	app: appApi,
	appearance: appearanceApi,
	appUpdates: appUpdatesApi,
	account: accountApi,
	capabilities: [
		"notifications",
		"notifications:sounds",
		"notifications:actions",
		"notifications:schedule",
	],
	clipboard: clipboardApi,
	device: deviceApi,
	devices: devicesApi,
	dialog: dialogApi,
	font: {
		listSystemFonts: async () => [],
	},
	fs: fsApi,
	http: httpApi,
	members: membersApi,
	shares: sharesApi,
	noteIndex: noteIndexApi,
	noteStamps: noteStampsApi,
	notifications: notificationsApi,
	storage: storageApi,
	sync: syncApi,
	vault: vaultApi,
	window: windowApi,
	menu: { setCommands: async () => {}, setItemStates: async () => {} },
}
