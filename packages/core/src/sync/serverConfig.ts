import type { SyncConfig } from "@pitaya/platform"

declare global {
	var __PITAYA_SYNC_SERVER_URL__: string | undefined
	var __PITAYA_BILLING_URL__: string | undefined
}

export const DEFAULT_CLOUD_SYNC_SERVER_URL = normalizeServerUrl(
	globalThis.__PITAYA_SYNC_SERVER_URL__ || "https://api.pitaya.software",
)
export const DEFAULT_SELF_HOSTED_SYNC_SERVER_URL = "http://localhost:8080"
export const DEFAULT_SYNC_SERVER_URL = DEFAULT_CLOUD_SYNC_SERVER_URL

export const BILLING_URL = normalizeServerUrl(
	globalThis.__PITAYA_BILLING_URL__ || "https://pitaya.software/pricing",
)

export function normalizeServerUrl(serverUrl: string): string {
	return serverUrl.trim().replace(/\/+$/, "")
}

export function resolveSyncServerUrl(config: Pick<SyncConfig, "selfHosted" | "serverUrl">): string {
	if (config.selfHosted) {
		return normalizeServerUrl(config.serverUrl || DEFAULT_SELF_HOSTED_SYNC_SERVER_URL)
	}
	return DEFAULT_CLOUD_SYNC_SERVER_URL
}

/** What the settings of a vault say to sync with the server at an address. */
export function syncServerConfig(serverUrl: string): Pick<SyncConfig, "selfHosted" | "serverUrl"> {
	const url = normalizeServerUrl(serverUrl)
	return { selfHosted: url !== DEFAULT_CLOUD_SYNC_SERVER_URL, serverUrl: url }
}

export function requiresCloudEntitlement(config: Pick<SyncConfig, "selfHosted">): boolean {
	return !config.selfHosted
}

export const CLOUD_SERVER_LABEL = "Pitaya Cloud"

export function describeServerUrl(serverUrl: string): string {
	try {
		return new URL(serverUrl).host || "Self-hosted"
	} catch {
		return "Self-hosted"
	}
}

export function getSyncServerLabel(config: Pick<SyncConfig, "selfHosted" | "serverUrl">): string {
	return config.selfHosted ? describeServerUrl(resolveSyncServerUrl(config)) : CLOUD_SERVER_LABEL
}
