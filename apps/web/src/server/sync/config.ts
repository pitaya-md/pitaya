const defaultSiteUrl = "https://pitaya.software"
const defaultSyncUrl = "https://api.pitaya.software"

export interface SyncRuntimeEnv {
	PITAYA_BILLING_COMPLETION_URL?: string
	PITAYA_BILLING_RETURN_URL?: string
	PITAYA_SYNC_URL?: string
	SITE_URL?: string
}

export function normalizeHttpBaseUrl(value: string, fallback: string) {
	const rawValue = value.trim() || fallback

	try {
		const url = new URL(rawValue)
		if (url.protocol !== "http:" && url.protocol !== "https:") {
			throw new Error("URL must use http or https.")
		}
		url.hash = ""
		url.search = ""
		return url.toString().replace(/\/+$/, "")
	} catch {
		return fallback
	}
}

export function getSyncBaseUrl(env: SyncRuntimeEnv = process.env) {
	return normalizeHttpBaseUrl(env.PITAYA_SYNC_URL ?? "", defaultSyncUrl)
}

export function getSiteBaseUrl(env: SyncRuntimeEnv = process.env) {
	return normalizeHttpBaseUrl(env.SITE_URL ?? "", defaultSiteUrl)
}

export function getBillingReturnUrl(env: SyncRuntimeEnv = process.env) {
	const configuredReturnUrl = env.PITAYA_BILLING_RETURN_URL?.trim()
	if (configuredReturnUrl) return configuredReturnUrl

	return `${getSiteBaseUrl(env)}/billing/cancelled`
}

export function getBillingCompletionUrl(env: SyncRuntimeEnv = process.env) {
	const configuredCompletionUrl = env.PITAYA_BILLING_COMPLETION_URL?.trim()
	if (configuredCompletionUrl) return configuredCompletionUrl

	return `${getSiteBaseUrl(env)}/billing/success`
}
