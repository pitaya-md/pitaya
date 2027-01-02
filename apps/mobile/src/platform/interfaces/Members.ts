export interface VaultMember {
	userId: string
	email: string
	displayName: string
	avatarUrl: string | null
	role: string
	joinedAt: string | null
}

export type EffectiveAccessLevel = "none" | "view" | "edit"

export interface EffectiveAccessRule {
	path: string
	level: EffectiveAccessLevel
}

export interface EffectiveAccess {
	all: boolean
	base: EffectiveAccessLevel
	rules: EffectiveAccessRule[]
}

export interface VaultGroup {
	id: string
	name: string
	memberIds: string[]
}

/** An invitation that nobody accepted yet. */
export interface VaultInvite {
	id: string
	email: string
	role: string
	expiresAt: string | null
}

export interface InvitePreview {
	vaultName: string
	inviterName: string | null
	role: string
}

/** Someone who has a note open for live editing. `path` is relative to the vault. */
export interface VaultPresence {
	userId: string
	path: string
	canWrite: boolean
}

export interface VaultPeople {
	members: VaultMember[]
	groups: VaultGroup[]
	/** Empty for those who do not manage the vault. */
	invites: VaultInvite[]
	presence: VaultPresence[]
}

export type GivenRole = "admin" | "editor" | "viewer" | "guest"

export interface Members {
	getPeople(vaultId: string): Promise<VaultPeople>
	setRole(vaultId: string, userId: string, role: GivenRole): Promise<void>
	remove(vaultId: string, userId: string): Promise<void>
	createGroup(vaultId: string, name: string): Promise<VaultGroup>
	deleteGroup(vaultId: string, groupId: string): Promise<void>
	cancelInvite(vaultId: string, inviteId: string): Promise<void>
}
