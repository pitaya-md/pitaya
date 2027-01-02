import { askCore, CoreProblem, hasCore } from "./core"

const deviceIds = new Map<string, Promise<string>>()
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

/** Call it when an account signs in or out, because it belongs to the account. */
export function forgetSession(serverUrl: string): void {
	deviceIds.delete(serverUrl)
}

export function onSessionEnded(listener: (serverUrl: string) => void): () => void {
	sessionEndListeners.add(listener)
	return () => sessionEndListeners.delete(listener)
}

/** Only the core renews a session. This tells the app when it cannot. */
export async function checkSession(serverUrl: string): Promise<void> {
	try {
		await askCore((core) => core.accessToken(serverUrl, null))
	} catch (error) {
		if (!(error instanceof CoreProblem && error.kind === "signedOut")) throw error
		for (const listener of sessionEndListeners) listener(serverUrl)
	}
}
