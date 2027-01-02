export interface AccountDevice {
	id: string
	name: string
	lastSeenAt: string | null
	isRevoked: boolean
	isThisOne: boolean
}

export interface Devices {
	list(): Promise<AccountDevice[]>
}
