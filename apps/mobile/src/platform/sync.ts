import type {
	CollabFileSyncRole,
	EffectiveAccess,
	Platform,
	SyncPreferences,
} from "@pitaya/platform"
import { isPathOrDescendant } from "@pitaya/platform/utils"
import {
	decodeVek,
	type SyncCommand,
	SyncEngine,
	syncDbPath,
	syncRuntime,
	type VaultRef,
	type WorkerMethods,
} from "@pitaya/sync-engine"
import { AppState, type AppStateStatus } from "react-native"

import { activeServerUrl } from "./activeServer"
import { accountApi } from "./serverApi"
import { getServerDeviceId, loadVaultKey, sessionTokens } from "./session"
import { onLocalFileChange } from "./syncSignals"

type SyncEvents = Parameters<ConstructorParameters<typeof SyncEngine>[0]["emit"]>
type StartCommand = Extract<SyncCommand, { type: "start" }>
const RESTART_MS = 30_000

type Listener = (payload: never) => void

const listeners = new Map<string, Set<Listener>>()
let access: EffectiveAccess | null = null
let preferences: SyncPreferences | null = null
let activeStart: StartCommand | null = null
let suspended = false
let deviceId = ""
let restartTimer: ReturnType<typeof setTimeout> | undefined
const collabRoles = new Map<string, CollabFileSyncRole>()

function on<T>(event: SyncEvents[0], listener: (payload: T) => void): () => void {
	let set = listeners.get(event)
	if (!set) {
		set = new Set()
		listeners.set(event, set)
	}
	set.add(listener as Listener)
	return () => set.delete(listener as Listener)
}

/** The key comes from the server, and the engine gives up without it, such as in an app that opens offline. */
function startAgainLater(): void {
	clearTimeout(restartTimer)
	const start = activeStart
	restartTimer = setTimeout(() => {
		if (start && start === activeStart && !suspended) engine.dispatch(start)
	}, RESTART_MS)
}

const engine = new SyncEngine({
	deviceId: () => deviceId,
	emit: (name, payload) => {
		if (name === "sync-access-changed") access = payload as EffectiveAccess | null
		for (const listener of listeners.get(name) ?? [])
			(listener as (value: unknown) => void)(payload)
	},
	tokens: sessionTokens,
	loadVek: async (vaultId) => {
		try {
			const encoded = await loadVaultKey(activeServerUrl(), vaultId)
			return encoded ? decodeVek(encoded) : null
		} catch (error) {
			startAgainLater()
			throw error
		}
	},
})

function request<K extends keyof WorkerMethods & string>(
	method: K,
	args: WorkerMethods[K]["args"],
): Promise<WorkerMethods[K]["result"]> {
	return engine.handleRequest({ method, args } as Parameters<
		SyncEngine["handleRequest"]
	>[0]) as Promise<WorkerMethods[K]["result"]>
}

async function vaultRef(vaultId: string, vaultPath: string): Promise<VaultRef> {
	const serverUrl = activeServerUrl()
	deviceId = await getServerDeviceId(serverUrl)
	return { vaultId, vaultPath, serverUrl }
}

function hasSyncDb(vaultPath: string): boolean {
	return syncRuntime().fs.existsSync(syncDbPath(vaultPath))
}

onLocalFileChange((path, deleted) => {
	if (!activeStart || suspended || !isPathOrDescendant(path, activeStart.vaultPath)) return
	engine.dispatch(deleted ? { type: "localFileDeleted", path } : { type: "localFileChanged", path })
})

AppState.addEventListener("change", (state: AppStateStatus) => {
	if (!activeStart) return
	if (state === "background" && !suspended) {
		suspended = true
		engine.dispatch({ type: "stop" })
	} else if (state === "active" && suspended) {
		suspended = false
		engine.dispatch(activeStart)
	}
})

export function setCollabFileRole(path: string, role: CollabFileSyncRole | null): void {
	if (role) collabRoles.set(path, role)
	else if (!collabRoles.delete(path)) return
	engine.dispatch({ type: "setCollabRole", path, role })
}

export const syncApi = {
	isVaultOpen: async (vaultId) => (await loadVaultKey(activeServerUrl(), vaultId)) !== null,
	downloadVersion: async (vaultId, vaultPath, filePath, version) =>
		await request("downloadVersion", {
			vault: await vaultRef(vaultId, vaultPath),
			filePath,
			version,
		}),
	forceSyncFile: async (path) => engine.dispatch({ type: "forceSyncFile", path }),
	getAccess: async () => access,
	getKeyTrustIssues: async (vaultId) =>
		activeStart ? await request("getKeyTrustIssues", { vaultId }) : [],
	getConflicts: async (_vaultId, vaultPath) =>
		hasSyncDb(vaultPath) ? await request("getConflicts", { vaultPath }) : [],
	getNoteMetadata: async (vaultPath, filePath) =>
		hasSyncDb(vaultPath) ? await request("getNoteMetadata", { vaultPath, filePath }) : null,
	getVersionHistory: async (vaultId, vaultPath, filePath) =>
		await request("getVersionHistory", { vault: await vaultRef(vaultId, vaultPath), filePath }),
	listDeletedFiles: async (vaultId, vaultPath) =>
		await request("listDeletedFiles", { vault: await vaultRef(vaultId, vaultPath) }),
	onAccessChanged: (listener) => on("sync-access-changed", listener),
	onConflict: (listener) => on("sync-conflict", listener),
	onFileEvent: (listener) => on("sync-file-event", listener),
	onInitialSyncComplete: (listener) => on("sync-initial-complete", listener),
	onInitialSyncProgress: (listener) => on("sync-initial-progress", listener),
	onKeyTrustIssue: (listener) => on("sync-key-trust-issue", listener),
	onStateChanged: (listener) => on("sync-state-changed", listener),
	onSyncLog: (listener) => on("sync-log", listener),
	onVaultAccessDenied: (listener) => on("sync-vault-access-denied", listener),
	onVekRequired: (listener) => on("sync-vek-required", listener),
	resolveConflict: async (path, resolution) =>
		engine.dispatch({ type: "resolveConflict", path, resolution }),
	restoreDeletedFile: async (vaultId, vaultPath, filePath) => {
		await request("restoreDeletedFile", { vault: await vaultRef(vaultId, vaultPath), filePath })
	},
	restoreVersion: async (vaultId, vaultPath, filePath, version) => {
		await request("restoreVersion", {
			vault: await vaultRef(vaultId, vaultPath),
			filePath,
			version,
		})
	},
	start: async (vaultId, vaultPath, serverUrl, requiresEntitlement) => {
		const [user, id] = await Promise.all([
			accountApi.getUser(serverUrl),
			getServerDeviceId(serverUrl),
		])
		deviceId = id
		const userId = user?.userId ?? null
		activeStart = { type: "start", vaultId, vaultPath, serverUrl, requiresEntitlement, userId }
		suspended = false
		if (preferences) engine.dispatch({ type: "updateSyncPreferences", preferences })
		for (const [path, role] of collabRoles) engine.dispatch({ type: "setCollabRole", path, role })
		engine.dispatch(activeStart)
	},
	stop: async () => {
		activeStart = null
		access = null
		suspended = false
		collabRoles.clear()
		engine.dispatch({ type: "stop" })
	},
	trustMemberKey: async (vaultId, userId, fingerprint) => {
		if (!activeStart) throw new Error("Start sync for this vault before verifying member keys.")
		await request("trustMemberKey", { vaultId, userId, fingerprint })
	},
	updateSyncPreferences: async (next) => {
		preferences = { ...next, excludedPaths: [...next.excludedPaths] }
		engine.dispatch({ type: "updateSyncPreferences", preferences })
	},
} satisfies Platform["sync"]
