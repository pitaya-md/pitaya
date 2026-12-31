export interface RemoteVaultInfo {
	id: string
	name: string
	description: string | null
	icon: string | null
	ownerId: string
	role: string
	memberCount: number | null
	hasKey: boolean
	allowedEmailDomains: string[]
	allowGuests: boolean
	allowPublicLinks: boolean
	storageUsedBytes: number
	storageQuotaBytes: number | null
	createdAt: string
	updatedAt: string
}

export interface SyncConfig {
	enabled: boolean
	remoteVaultId: string | null
	selfHosted: boolean
	serverUrl: string | null
	offlineMode: boolean
	selfHostedEnvironment: Record<string, string>
}
