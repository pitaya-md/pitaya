export type TenancyMode = "single" | "multi"

export interface ServerFeatures {
	collab: boolean
	avatars: boolean
	guests: boolean
	publicLinks: boolean
	email: boolean
	emailVerification: boolean
	passwordReset: boolean
	subscription: boolean
	registrationMode: string
	vaultCreation: string
}

export interface ServerLimits {
	maxFileSize: number
	maxUploadBytes: number
	avatarMaxBytes: number
	batchMaxItems: number
	batchMaxBytes: number
	maxConcurrentUploads: number
}

export interface ServerCapabilities {
	version: string
	tenancyMode: TenancyMode
	features: ServerFeatures
	limits: ServerLimits
}

export interface CurrentUser {
	userId: string
	email: string
	displayName: string | null
}

export interface Account {
	/** Who is signed in on this server. */
	getUser(serverUrl: string): Promise<CurrentUser | null>
	getCapabilities(serverUrl: string): Promise<ServerCapabilities>
}
