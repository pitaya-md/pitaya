import { appApi } from "./app"
import { clipboardApi } from "./clipboard"
import { deviceApi } from "./device"
import { dialogApi } from "./dialog"
import { fsApi } from "./fs"
import type { Platform } from "./index"
import { noteIndexApi } from "./noteIndex"
import { notificationsApi } from "./notifications"
import { noteStampsApi } from "./properties"
import { accountApi, devicesApi, membersApi } from "./serverApi"
import { sharesApi } from "./shares"
import { storageApi } from "./storage"
import { syncApi } from "./sync"
import { vaultApi } from "./vault"

export const expoPlatform: Platform = {
	app: appApi,
	account: accountApi,
	clipboard: clipboardApi,
	device: deviceApi,
	devices: devicesApi,
	dialog: dialogApi,
	fs: fsApi,
	members: membersApi,
	shares: sharesApi,
	noteIndex: noteIndexApi,
	noteStamps: noteStampsApi,
	notifications: notificationsApi,
	storage: storageApi,
	sync: syncApi,
	vault: vaultApi,
}
