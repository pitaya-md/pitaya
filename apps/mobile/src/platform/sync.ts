import type {
	CollabFileSyncRole,
	EffectiveAccess,
	Platform,
	SyncActivity,
	SyncPreferences,
	SyncStatus,
} from "@pitaya/platform"
import { joinPath, toVaultRelativePath, VAULT_CONFIG_DIR } from "@pitaya/platform/utils"
import { Directory } from "expo-file-system"
import { AppState } from "react-native"

import {
	type CoreFileChange,
	PitayaCore,
	type PitayaCoreModule,
	type SyncEvent,
} from "../../modules/pitaya-core"
import { getAppDirectory } from "./appStorage"
import { CoreProblem } from "./core"
import { askVault, type CorePath, toCoreFileEntry, toCorePath } from "./coreVaults"
import { getMobileVaultPathParts } from "./mobile-vault-paths"
import { sessionTokens } from "./session"
import { getDiskLocation } from "./vaultRoots"
import { emitSyntheticWatchEvent } from "./watcher"

/** What these did to a file of `.pitaya` reaches nobody else, because it is not in the vault. */
const APPLIED: ReadonlySet<SyncActivity["kind"]> = new Set([
	"downloaded",
	"merged",
	"renamedHere",
	"replaced",
	"resolved",
	"restored",
	"trashedHere",
])

interface SyncListeners {
	status: SyncStatus
	conflicts: string[]
	activity: SyncActivity
	save: string
	preferences: SyncPreferences
}

const listeners: { [Name in keyof SyncListeners]: Set<(sent: SyncListeners[Name]) => void> } = {
	status: new Set(),
	conflicts: new Set(),
	activity: new Set(),
	save: new Set(),
	preferences: new Set(),
}

let active: { vault: CorePath; serverUrl: string } | null = null
let unsavedNotes: readonly string[] = []
let isSignedOut = false
/** Starts and stops one after the other, because finding a vault takes a while. */
let turn: Promise<void> = Promise.resolve()
const liveRoles = new Map<string, CollabFileSyncRole>()

function on<Name extends keyof SyncListeners>(
	name: Name,
	listener: (sent: SyncListeners[Name]) => void,
): () => void {
	listeners[name].add(listener)
	return () => listeners[name].delete(listener)
}

function send<Name extends keyof SyncListeners>(name: Name, sent: SyncListeners[Name]): void {
	for (const listener of listeners[name]) listener(sent)
}

function inTurn(work: () => Promise<void>): Promise<void> {
	const done = turn.then(work)
	turn = done.catch(() => {})
	return done
}

async function ask<T>(question: (core: PitayaCoreModule, vault: string) => Promise<T>): Promise<T> {
	if (!active) throw new CoreProblem("offline", "This vault is not syncing.")
	return askVault(active.vault, question)
}

async function tell(
	message: (core: PitayaCoreModule, vault: string) => Promise<void>,
): Promise<void> {
	if (active) await askVault(active.vault, message)
}

function report(error: unknown): void {
	console.warn("[Sync could not be told]", error)
}

function announceChange(vault: CorePath, change: CoreFileChange): void {
	const root = vault.root.logicalPath
	if (change.kind === "renamed") {
		emitSyntheticWatchEvent(joinPath(root, change.from), "deleted")
		emitSyntheticWatchEvent(joinPath(root, change.path), "created")
		return
	}
	const entry =
		change.kind === "modified" && change.entry ? toCoreFileEntry(vault, change.entry) : undefined
	emitSyntheticWatchEvent(joinPath(root, change.path), change.kind, entry)
}

/** The core renews the session by itself, and the app hears here that it ended. */
function followSession(status: SyncStatus, serverUrl: string): void {
	const wasSignedOut = isSignedOut
	isSignedOut = status.problem?.kind === "signedOut"
	if (isSignedOut && !wasSignedOut) sessionTokens.getAccessToken(serverUrl).catch(report)
}

function hear(event: SyncEvent, vault: CorePath, serverUrl: string): void {
	const root = vault.root.logicalPath
	switch (event.type) {
		case "status":
			followSession(event, serverUrl)
			send("status", event)
			return
		case "details":
			send("conflicts", event.conflicts)
			for (const activity of event.activities) {
				if (APPLIED.has(activity.kind) && activity.path.startsWith(`${VAULT_CONFIG_DIR}/`)) {
					emitSyntheticWatchEvent(joinPath(root, activity.path), "modified")
				}
				send("activity", activity)
			}
			return
		case "files":
			for (const change of event.changes) announceChange(vault, change)
			return
		case "save":
			send("save", joinPath(root, event.note))
			return
		case "preferences":
			send("preferences", event.preferences)
	}
}

PitayaCore?.addListener("sync", ({ vault, event }) => {
	if (active?.vault.location !== vault) return
	hear(JSON.parse(event) as SyncEvent, active.vault, active.serverUrl)
})

AppState.addEventListener("change", (state) => {
	if (state !== "active" && state !== "background") return
	tell((core, vault) => core.pauseSync(vault, state === "background")).catch(report)
})

/** Where the app kept the state of sync before the core did. */
function getOldState(vaultPath: string): string | null {
	const rootId = getMobileVaultPathParts(vaultPath)?.rootId
	const directory = getDiskLocation(new Directory(getAppDirectory(), "sync").uri)
	return rootId && directory ? `${directory}/${rootId}.db` : null
}

function sendUnsavedNotes(): Promise<void> {
	return tell((core, vault) => {
		const root = active?.vault.root.logicalPath ?? ""
		const notes = unsavedNotes.flatMap((path) => toVaultRelativePath(path, root) ?? [])
		return core.setUnsavedNotes(vault, notes)
	})
}

async function stop(unlinked: string | null): Promise<void> {
	const last = active
	active = null
	isSignedOut = false
	const notes = [...liveRoles.keys()]
	liveRoles.clear()
	const vault = unlinked === null ? last?.vault : await toCorePath(unlinked)
	if (!vault) return
	await askVault(vault, async (core, location) => {
		await core.stopSync(location, unlinked !== null)
		for (const note of notes) await core.setLiveRole(location, note, null)
	})
}

export async function setLiveRole(note: string, role: CollabFileSyncRole | null): Promise<void> {
	if (role) liveRoles.set(note, role)
	else if (!liveRoles.delete(note)) return
	await tell((core, vault) => core.setLiveRole(vault, note, role))
}

export function connectionHeard(note: string): Promise<void> {
	return tell((core, vault) => core.connectionHeard(vault, note))
}

export const syncApi = {
	start: (vaultId, vaultPath, serverUrl) =>
		inTurn(async () => {
			const vault = await toCorePath(vaultPath)
			active = { vault, serverUrl }
			await sendUnsavedNotes()
			await askVault(vault, async (core, location) => {
				for (const [note, role] of liveRoles) await core.setLiveRole(location, note, role)
				await core.startSync(location, serverUrl, vaultId, getOldState(vaultPath))
				if (AppState.currentState === "background") await core.pauseSync(location, true)
			})
		}),
	stop: (options) => inTurn(() => stop(options?.unlinked ?? null)),
	getKnownAccess: async (vaultPath) => {
		const vault = await toCorePath(vaultPath)
		const access = await askVault(vault, (core, location) => core.knownAccess(location))
		return access === null ? null : (JSON.parse(access) as EffectiveAccess)
	},
	syncNow: () => tell((core, vault) => core.syncNow(vault)),
	setPreferences: (preferences) =>
		tell((core, vault) => core.setSyncPreferences(vault, JSON.stringify(preferences))),
	setUnsavedNotes: (paths) => {
		unsavedNotes = paths
		return sendUnsavedNotes()
	},
	getConflict: (path) => ask((core, vault) => core.conflictTexts(vault, path)),
	resolveConflict: (path, resolution) =>
		ask((core, vault) => {
			switch (resolution.type) {
				case "keep_local":
					return core.resolveConflict(vault, path, "local", null)
				case "keep_remote":
					return core.resolveConflict(vault, path, "remote", null)
				case "merged":
					return core.resolveConflict(vault, path, "text", resolution.content)
			}
		}),
	getVersionHistory: (path) => ask((core, vault) => core.syncedVersions(vault, path)),
	downloadVersion: (path, version) =>
		ask((core, vault) => core.readSyncedVersion(vault, path, version)),
	restoreVersion: (path, version) =>
		ask((core, vault) => core.restoreSyncedVersion(vault, path, version)),
	listDeletedFiles: () => ask((core, vault) => core.deletedFiles(vault)),
	restoreDeletedFile: (path) => ask((core, vault) => core.restoreSyncedVersion(vault, path, null)),
	getNoteMetadata: async (path) =>
		active ? await ask((core, vault) => core.fileOrigin(vault, path)) : null,
	onStatus: (listener) => on("status", listener),
	onConflicts: (listener) => on("conflicts", listener),
	onActivity: (listener) => on("activity", listener),
	onSaveRequest: (listener) => on("save", listener),
	onPreferences: (listener) => on("preferences", listener),
} satisfies Platform["sync"]
