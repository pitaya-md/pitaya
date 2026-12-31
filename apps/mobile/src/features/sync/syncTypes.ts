import { Platform } from "react-native"

export const DEVICE_LABEL = Platform.OS === "ios" ? "iPhone" : "phone"

export const CURRENT_DEVICE_NAME = Platform.OS === "ios" ? "iPhone" : "Android"

export interface SyncDevice {
	id: string
	name: string
	lastSyncedLabel: string
	isCurrent: boolean
}

export interface LinkedRemoteVault {
	id: string
	name: string
	serverLabel: string
	role: string
	memberCount: number
}

export interface ExcludedPathEntry {
	value: string
	kind: "Folder" | "File" | "Pattern"
}
