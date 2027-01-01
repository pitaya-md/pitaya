import type { ServerCapabilities } from "@pitaya/platform"

type RawRecord = Record<string, unknown>

export function toRecord(value: unknown): RawRecord {
	return value && typeof value === "object" && !Array.isArray(value) ? (value as RawRecord) : {}
}

function optionalString(value: unknown): string | null {
	return typeof value === "string" && value.trim() ? value.trim() : null
}

function requiredString(value: unknown, fallback = ""): string {
	return optionalString(value) ?? fallback
}

function optionalNumber(value: unknown): number | null {
	return typeof value === "number" && Number.isFinite(value) ? value : null
}

export function absoluteUrl(serverUrl: string, value: unknown): string | null {
	const path = optionalString(value)
	if (!path) return null
	return /^https?:\/\//.test(path) ? path : `${serverUrl}${path}`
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
