import type {
	ConflictResolution,
	SyncActivity,
	SyncEngineState,
	SyncPreferences,
	SyncStatus,
} from "@pitaya/platform"
import { getPlatform } from "@pitaya/platform"
import {
	createDefaultSyncPreferences,
	normalizeSyncPathPattern,
	normalizeSyncPreferences,
	shouldIgnoreSyncPath,
} from "@pitaya/platform/sync-rules"
import { VAULT_FILES } from "@pitaya/platform/utils"
import { notifyVaultSchemaChanged } from "@pitaya/properties"
import { create } from "zustand"
import { devtools } from "zustand/middleware"
import { immer } from "zustand/middleware/immer"
import { noteCache } from "../noteCache"
import { changesFileHere } from "../sync/activity"
import { getVaultSyncState } from "../vault/vaultStateFiles"
import { useAccessStore } from "./accessStore"
import { useSubscriptionStore } from "./subscriptionStore"
import { useSyncLogStore } from "./syncLogStore"
import { getCurrentVaultPath } from "./vaultRuntime"

export { isSyncImagePath } from "@pitaya/platform/sync-rules"
export {
	createDefaultSyncPreferences,
	normalizeSyncPathPattern,
	normalizeSyncPreferences,
	shouldIgnoreSyncPath,
}

export interface SyncState {
	engineState: SyncEngineState
	/** How many files still have to go up or come down. */
	pendingFiles: number
	lastSyncedAt: number | null
	error: string | null
	/** The notes that wait for a decision, relative to the vault. */
	conflicts: string[]
	initialSyncProgress: { total: number; completed: number } | null
	initialSyncComplete: boolean
	/** Whether the vault is private and this device cannot open it yet. */
	vekRequired: boolean
	syncPreferences: SyncPreferences

	loadSyncPreferences: (vaultPath: string) => Promise<void>
	saveSyncPreferences: (vaultPath: string, preferences: SyncPreferences) => Promise<void>
	updateSyncPreference: (
		key: keyof Omit<SyncPreferences, "excludedPaths">,
		value: boolean,
	) => Promise<void>
	toggleExcludedPath: (relativePath: string, excluded: boolean) => Promise<void>
	isPathExcluded: (relativePath: string) => boolean
	startSync: (vaultId: string, vaultPath: string, serverUrl: string) => Promise<void>
	stopSync: (options?: { isUnlinked: boolean }) => Promise<void>
	/** Asks the server at once, also for the key of a vault that waits for one. */
	syncNow: () => Promise<void>
	resolveConflict: (path: string, resolution: ConflictResolution) => Promise<void>
}

const FULL_VAULT = "The vault has no space left on the server."

export function writeSyncPreferences(
	vaultPath: string,
	preferences: SyncPreferences,
): Promise<void> {
	return getVaultSyncState(vaultPath).update(
		(state) => ({ ...state, preferences: { ...preferences } }),
		{ immediate: true },
	)
}

async function storePreferences(vaultPath: string | null, next: SyncPreferences): Promise<void> {
	await getPlatform().sync.setPreferences(next)
	if (vaultPath) await writeSyncPreferences(vaultPath, next)
}

function stateOfProblem(problem: NonNullable<SyncStatus["problem"]>): SyncEngineState {
	switch (problem.kind) {
		case "keysLocked":
		case "waitingForKey":
			return "idle"
		case "noAccess":
		case "planRequired":
		case "planExpired":
		case "keyLost":
		case "vaultLost":
			return "denied"
		default:
			return "offline"
	}
}

function engineStateOf(status: SyncStatus, current: SyncEngineState): SyncEngineState {
	switch (status.phase) {
		case "starting":
			return "connecting"
		case "syncing":
			return "syncing"
		case "upToDate":
			return "live"
		case "paused":
			return current
		case "interrupted":
			return status.problem ? stateOfProblem(status.problem) : "offline"
	}
}

function errorOf({ isFull, problem }: SyncStatus): string | null {
	switch (problem?.kind) {
		case undefined:
			return isFull ? FULL_VAULT : null
		case "offline":
		case "busy":
		case "keysLocked":
		case "waitingForKey":
			return null
		default:
			return problem?.reason ?? null
	}
}

function blockPlan(problem: SyncStatus["problem"]): void {
	if (problem?.kind !== "planRequired" && problem?.kind !== "planExpired") return
	const code = problem.kind === "planRequired" ? "subscription_required" : "subscription_expired"
	useSubscriptionStore.setState({ block: { code, message: problem.reason } })
}

let knownAccess = ""

function applyAccess(access: SyncStatus["access"]): void {
	const described = JSON.stringify(access)
	if (described === knownAccess) return
	knownAccess = described
	useAccessStore.getState().setAccess(access)
}

function logActivity(activity: SyncActivity): void {
	if (activity.kind === "interrupted") return
	useSyncLogStore.getState().log(activity.isProblem ? "warn" : "info", activity.text, {
		kind: activity.kind,
		...(activity.path ? { path: activity.path } : {}),
	})
	if (activity.path === VAULT_FILES.propertySchema && changesFileHere(activity)) {
		const vaultPath = getCurrentVaultPath()
		if (vaultPath) notifyVaultSchemaChanged(vaultPath)
	}
}

let unsubscribes: Array<() => void> = []

function unsubscribe(): void {
	for (const stop of unsubscribes) stop()
	unsubscribes = []
}

const STOPPED = {
	engineState: "idle",
	pendingFiles: 0,
	error: null,
	conflicts: [],
	initialSyncProgress: null,
	initialSyncComplete: false,
	vekRequired: false,
} satisfies Partial<SyncState>

export const useSyncStore = create<SyncState>()(
	devtools(
		immer((set, get) => {
			const applyStatus = (status: SyncStatus) => {
				const { engineState: before, initialSyncComplete } = get()
				const engineState = engineStateOf(status, before)
				const isComplete = initialSyncComplete || status.phase === "upToDate"
				const kind = status.problem?.kind
				set((state) => {
					state.engineState = engineState
					state.pendingFiles = status.pending
					state.error = errorOf(status)
					state.lastSyncedAt = status.lastSynced ?? state.lastSyncedAt
					state.initialSyncComplete = isComplete
					state.initialSyncProgress =
						!isComplete && status.phase === "syncing"
							? { total: status.pending + status.done, completed: status.done }
							: null
					state.vekRequired = kind === "keysLocked" || kind === "waitingForKey"
				})
				applyAccess(status.access)
				blockPlan(status.problem)
				if (engineState !== before) {
					const error = errorOf(status)
					useSyncLogStore
						.getState()
						.log(
							error ? "error" : "info",
							`Sync state: ${engineState}`,
							error ? { error } : undefined,
						)
				}
			}

			const subscribe = (vaultPath: string) => {
				const { sync } = getPlatform()
				const report = (error: unknown) => console.warn("[Sync could not be told]", error)
				unsubscribe()
				unsubscribes = [
					sync.onStatus(applyStatus),
					sync.onConflicts((paths) => {
						set((state) => {
							state.conflicts = paths
						})
					}),
					sync.onActivity(logActivity),
					sync.onPreferences((preferences) => {
						set((state) => {
							state.syncPreferences = preferences
						})
						writeSyncPreferences(vaultPath, preferences).catch(report)
					}),
					sync.onSaveRequest((path) => {
						noteCache.flush(path).catch(report)
					}),
					noteCache.onUnsavedNotes((paths) => {
						sync.setUnsavedNotes(paths).catch(report)
					}),
				]
			}

			return {
				...STOPPED,
				lastSyncedAt: null,
				syncPreferences: createDefaultSyncPreferences(),

				loadSyncPreferences: async (vaultPath) => {
					const { preferences } = await getVaultSyncState(vaultPath).read()
					set((state) => {
						state.syncPreferences = preferences
							? normalizeSyncPreferences(preferences as Partial<SyncPreferences>)
							: createDefaultSyncPreferences()
					})
				},

				saveSyncPreferences: async (vaultPath, preferences) => {
					const next = normalizeSyncPreferences(preferences)
					await storePreferences(vaultPath, next)
					set((state) => {
						state.syncPreferences = next
					})
				},

				updateSyncPreference: async (key, value) => {
					set((state) => {
						state.syncPreferences[key] = value
					})
					await storePreferences(getCurrentVaultPath(), get().syncPreferences)
				},

				toggleExcludedPath: async (relativePath, excluded) => {
					const pattern = normalizeSyncPathPattern(relativePath)
					if (!pattern) return
					set((state) => {
						const others = state.syncPreferences.excludedPaths.filter((path) => path !== pattern)
						state.syncPreferences.excludedPaths = excluded ? [...others, pattern] : others
					})
					await storePreferences(getCurrentVaultPath(), get().syncPreferences)
				},

				isPathExcluded: (relativePath) => shouldIgnoreSyncPath(relativePath, get().syncPreferences),

				startSync: async (vaultId, vaultPath, serverUrl) => {
					set(STOPPED)
					try {
						await get().loadSyncPreferences(vaultPath)
						subscribe(vaultPath)
						await getPlatform().sync.start(vaultId, vaultPath, serverUrl)
					} catch (error) {
						set({
							engineState: "offline",
							error: error instanceof Error ? error.message : String(error),
						})
					}
				},

				stopSync: async (options) => {
					unsubscribe()
					set(STOPPED)
					knownAccess = ""
					useAccessStore.getState().setAccess(null)
					await getPlatform().sync.stop(options)
				},

				syncNow: () => getPlatform().sync.syncNow(),

				resolveConflict: async (path, resolution) => {
					await getPlatform().sync.resolveConflict(path, resolution)
					set((state) => {
						state.conflicts = state.conflicts.filter((conflict) => conflict !== path)
					})
				},
			}
		}),
		{ name: "syncStore" },
	),
)
