import type { RemoteVaultInfo, ServerCapabilities } from "@pitaya/platform"

type RawRecord = Record<string, unknown>

export type SubscriptionStatusKind =
	| "active"
	| "cancelled"
	| "disabled"
	| "expired"
	| "none"
	| "pending"
	| "unknown"

export interface SubscriptionStatus {
	status: SubscriptionStatusKind
	entitled: boolean
	currentPeriodStart: string | null
	currentPeriodEnd: string | null
	entitlementExpiresAt: string | null
	billingCycle: string | null
	planProductId: string | null
}

export interface DeviceEntry {
	id: string
	deviceName: string
	deviceType: string
	lastSeenAt: string | null
	createdAt: string
	revoked: boolean
	isCurrent: boolean | null
}

export interface InvitePreview {
	vaultName: string
	inviterName: string
	role: string
	expiresAt: string
}

export interface AcceptInviteResult {
	id: string
	name: string
	description: string | null
	ownerId: string
	role: string
	createdAt: string
	updatedAt: string
}

const SUBSCRIPTION_STATUS_KINDS: readonly SubscriptionStatusKind[] = [
	"active",
	"cancelled",
	"disabled",
	"expired",
	"none",
	"pending",
]

export function toRecord(value: unknown): RawRecord {
	return value && typeof value === "object" && !Array.isArray(value) ? (value as RawRecord) : {}
}

export function toItems(payload: unknown, key: string): unknown[] {
	if (Array.isArray(payload)) return payload
	const wrapped = toRecord(payload)[key]
	return Array.isArray(wrapped) ? wrapped : []
}

export function optionalString(value: unknown): string | null {
	return typeof value === "string" && value.trim() ? value.trim() : null
}

function requiredString(value: unknown, fallback = ""): string {
	return optionalString(value) ?? fallback
}

function optionalNumber(value: unknown): number | null {
	return typeof value === "number" && Number.isFinite(value) ? value : null
}

function stringList(value: unknown): string[] {
	return Array.isArray(value)
		? value.filter((item): item is string => typeof item === "string")
		: []
}

export function absoluteUrl(serverUrl: string, value: unknown): string | null {
	const path = optionalString(value)
	if (!path) return null
	return /^https?:\/\//.test(path) ? path : `${serverUrl}${path}`
}

export function mapRemoteVault(payload: unknown): RemoteVaultInfo {
	const raw = toRecord(payload)
	return {
		id: requiredString(raw.id),
		name: requiredString(raw.name, "Untitled vault"),
		description: optionalString(raw.description),
		icon: optionalString(raw.icon),
		ownerId: requiredString(raw.owner_id),
		role: requiredString(raw.role, "unknown"),
		memberCount: optionalNumber(raw.member_count),
		hasKey: raw.has_key === true,
		allowedEmailDomains: stringList(raw.allowed_email_domains),
		allowGuests: raw.allow_guests !== false,
		allowPublicLinks: raw.allow_public_links !== false,
		storageUsedBytes: optionalNumber(raw.storage_used_bytes) ?? 0,
		storageQuotaBytes: optionalNumber(raw.storage_quota_bytes),
		createdAt: requiredString(raw.created_at),
		updatedAt: requiredString(raw.updated_at),
	}
}

export function mapRemoteVaults(payload: unknown): RemoteVaultInfo[] {
	return toItems(payload, "vaults").map(mapRemoteVault)
}

export function mapInvitePreview(payload: unknown): InvitePreview {
	const raw = toRecord(payload)
	return {
		vaultName: requiredString(raw.vault_name),
		inviterName: requiredString(raw.inviter_name),
		role: requiredString(raw.role, "unknown"),
		expiresAt: requiredString(raw.expires_at),
	}
}

export function mapAcceptedInvite(payload: unknown): AcceptInviteResult {
	const vault = mapRemoteVault(payload)
	return {
		id: vault.id,
		name: vault.name,
		description: vault.description,
		ownerId: vault.ownerId,
		role: vault.role,
		createdAt: vault.createdAt,
		updatedAt: vault.updatedAt,
	}
}

export function mapDevice(payload: unknown): DeviceEntry {
	const raw = toRecord(payload)
	return {
		id: requiredString(raw.id),
		deviceName: requiredString(raw.device_name, "Unnamed device"),
		deviceType: requiredString(raw.device_type, "unknown"),
		lastSeenAt: optionalString(raw.last_seen_at),
		createdAt: requiredString(raw.created_at),
		revoked: raw.revoked === true,
		isCurrent: typeof raw.is_current === "boolean" ? raw.is_current : null,
	}
}

export function mapDevices(payload: unknown): DeviceEntry[] {
	return toItems(payload, "devices").map(mapDevice)
}

export function mapCapabilities(payload: unknown): ServerCapabilities {
	const raw = toRecord(payload)
	const features = toRecord(raw.features)
	const limits = toRecord(raw.limits)
	return {
		version: requiredString(raw.version, "unknown"),
		tenancyMode: raw.tenancy_mode === "multi" ? "multi" : "single",
		features: {
			collab: features.collab === true,
			avatars: features.avatars === true,
			guests: features.guests === true,
			publicLinks: features.public_links === true,
			email: features.email === true,
			emailVerification: features.email_verification === true,
			passwordReset: features.password_reset === true,
			subscription: features.subscription === true,
			registrationMode: requiredString(features.registration_mode, "open"),
			vaultCreation: requiredString(features.vault_creation, "everyone"),
		},
		limits: {
			maxFileSize: optionalNumber(limits.max_file_size) ?? 0,
			maxUploadBytes: optionalNumber(limits.max_upload_bytes) ?? 0,
			avatarMaxBytes: optionalNumber(limits.avatar_max_bytes) ?? 0,
			batchMaxItems: optionalNumber(limits.batch_max_items) ?? 0,
			batchMaxBytes: optionalNumber(limits.batch_max_bytes) ?? 0,
			maxConcurrentUploads: optionalNumber(limits.max_concurrent_uploads_per_user) ?? 0,
		},
	}
}

function mapSubscriptionStatusKind(value: unknown): SubscriptionStatusKind {
	const state = optionalString(value)?.toLowerCase()
	return SUBSCRIPTION_STATUS_KINDS.find((candidate) => candidate === state) ?? "unknown"
}

export function mapSubscriptionStatus(payload: unknown): SubscriptionStatus {
	const raw = toRecord(payload)
	return {
		status: mapSubscriptionStatusKind(raw.status),
		entitled: raw.entitled === true,
		currentPeriodStart: optionalString(raw.current_period_start),
		currentPeriodEnd: optionalString(raw.current_period_end),
		entitlementExpiresAt: optionalString(raw.entitlement_expires_at),
		billingCycle: optionalString(raw.billing_cycle),
		planProductId: optionalString(raw.plan_product_id),
	}
}
