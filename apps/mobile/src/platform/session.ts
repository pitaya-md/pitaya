import type { TokenProvider } from "@pitaya/sync-api"

import { askCore, CoreProblem, hasCore } from "./core"

const deviceIds = new Map<string, Promise<string>>()
const vaultKeys = new Map<string, Map<string, string>>()
const sessionEndListeners = new Set<(serverUrl: string) => void>()

/** What the server calls this phone. Tokens carry it too, so both have to come from the core. */
export function getServerDeviceId(serverUrl: string): Promise<string> {
	if (!hasCore) return Promise.resolve("expo-go")
	let deviceId = deviceIds.get(serverUrl)
	if (!deviceId) {
		deviceId = askCore((core) => core.deviceId(serverUrl))
		deviceIds.set(serverUrl, deviceId)
		deviceId.catch(() => deviceIds.delete(serverUrl))
	}
	return deviceId
}

/** In base64. `null` when this phone cannot open the vault. */
export async function loadVaultKey(serverUrl: string, vaultId: string): Promise<string | null> {
	const known = vaultKeys.get(serverUrl)?.get(vaultId)
	if (known) return known
	const keys = vaultKeys.get(serverUrl) ?? new Map<string, string>()
	vaultKeys.set(serverUrl, keys)
	const key = await askCore((core) => core.vaultKey(serverUrl, vaultId))
	if (key) keys.set(vaultId, key)
	return key
}

/** Call it when an account signs in or out, because both belong to the account. */
export function forgetSession(serverUrl: string): void {
	deviceIds.delete(serverUrl)
	vaultKeys.delete(serverUrl)
}

export function onSessionEnded(listener: (serverUrl: string) => void): () => void {
	sessionEndListeners.add(listener)
	return () => sessionEndListeners.delete(listener)
}

async function accessToken(serverUrl: string, refused: string | null): Promise<string | null> {
	try {
		return await askCore((core) => core.accessToken(serverUrl, refused))
	} catch (error) {
		if (!(error instanceof CoreProblem && error.kind === "signedOut")) throw error
		for (const listener of sessionEndListeners) listener(serverUrl)
		return null
	}
}

/** Only the core renews a session. */
export const sessionTokens: TokenProvider = {
	getAccessToken: (serverUrl) => accessToken(serverUrl, null),
	refreshAccessToken: accessToken,
}
