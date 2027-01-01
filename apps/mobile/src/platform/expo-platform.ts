import type { Platform } from "@pitaya/platform"

import { appApi } from "./app"
import { appearanceApi } from "./appearance"
import { appUpdatesApi } from "./appUpdates"
import { clipboardApi } from "./clipboard"
import { collabApi } from "./collab"
import { deviceApi } from "./device"
import { dialogApi } from "./dialog"
import { documentImportApi } from "./documentImport"
import { fsApi } from "./fs"
import { httpApi } from "./http"
import { noteIndexApi } from "./noteIndex"
import { noteStampsApi } from "./properties"
import { notificationsApi } from "./notifications"
import { accountApi, devicesApi, membersApi } from "./serverApi"
import { sharesApi, templateSharesApi } from "./shares"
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
	collab: collabApi,
	device: deviceApi,
	devices: devicesApi,
	dialog: dialogApi,
	documentImport: documentImportApi,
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
	templateShares: templateSharesApi,
	vault: vaultApi,
	window: windowApi,
	menu: { setCommands: async () => {}, setItemStates: async () => {} },
}
