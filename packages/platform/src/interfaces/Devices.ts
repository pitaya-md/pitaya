export interface DeviceEntry {
	id: string
	deviceName: string
	deviceType: string
	lastSeenAt: string | null
	createdAt: string
	revoked: boolean
	isCurrent: boolean | null
}

export interface Devices {
	list(): Promise<DeviceEntry[]>
}
