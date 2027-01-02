import type { EffectiveAccess } from "./Members"

export type SyncEngineState = "idle" | "connecting" | "syncing" | "live" | "offline" | "denied"

/** Why sync does not go on. `waitingForKey` and `keyLost` are about the key of a private vault. */
export type SyncProblem =
	| "offline"
	| "server"
	| "busy"
	| "signedOut"
	| "keysLocked"
	| "noAccess"
	| "planRequired"
	| "planExpired"
	| "serverTooOld"
	| "wrongKey"
	| "waitingForKey"
	| "keyLost"
	| "vaultLost"
	| "device"

export interface SyncStatus {
	phase: "starting" | "syncing" | "upToDate" | "paused" | "interrupted"
	/** Only when interrupted. Sync goes on by itself after a problem that can pass. */
	problem: { kind: SyncProblem; reason: string } | null
	pending: number
	/** Files done since everything was last in sync. With `pending` it makes the progress. */
	done: number
	/** Whether files wait because the vault has no space left on the server. */
	isFull: boolean
	/** Files that cannot sync until something changes. */
	waiting: { path: string; reason: string }[]
	lastSynced: number | null
	/** What this account may do, once the server said it. */
	access: EffectiveAccess | null
}

export type SyncActivityKind =
	| "uploaded"
	| "downloaded"
	| "merged"
	| "conflicted"
	| "resolved"
	| "keptBoth"
	| "keptVersion"
	| "trashedHere"
	| "deletedThere"
	| "erased"
	| "closed"
	| "leftOpen"
	| "closedTrade"
	| "renamedHere"
	| "renamedThere"
	| "restored"
	| "replaced"
	| "lost"
	| "waiting"
	| "interrupted"
	| "finished"

/** Something that sync did. `text` is a sentence for the person, and `path` can be empty. */
export interface SyncActivity {
	at: number
	kind: SyncActivityKind
	path: string
	isProblem: boolean
	text: string
}

export type ConflictResolution =
	| { type: "keep_local" }
	| { type: "keep_remote" }
	| { type: "merged"; content: string }

export interface ConflictTexts {
	local: string
	remote: string
}

/** A version of a file on the server. */
export interface VersionInfo {
	version: number
	authorName: string | null
	isAuthorDeleted: boolean
	deviceId: string | null
	deviceName: string | null
	createdAt: string | null
}

export interface NoteSyncMetadata {
	createdAt: string | null
	createdBy: string | null
	editedAt: string | null
	editedBy: string | null
	deviceId: string | null
}

export interface DeletedFileInfo {
	path: string
	version: number
	deletedAt: string | null
}

export interface SyncPreferences {
	syncSettings: boolean
	syncHotkeys: boolean
	syncWorkspace: boolean
	syncPluginMetadata: boolean
	syncThemeMetadata: boolean
	syncBookmarks: boolean
	ignoreImages: boolean
	excludedPaths: string[]
}

/** One vault syncs at a time. Every path is relative to it. */
export interface Sync {
	/** Reads the preferences that the vault keeps, so write them first. */
	start(vaultId: string, vaultPath: string, serverUrl: string): Promise<void>
	/** `unlinked` is the path of a vault that leaves the server, also when it was not syncing. */
	stop(options?: { unlinked: string }): Promise<void>
	/** What this account could do in a vault when the server last said it. */
	getKnownAccess(vaultPath: string): Promise<EffectiveAccess | null>
	/** Asks the server at once, also when an earlier try did not work. */
	syncNow(): Promise<void>
	setPreferences(preferences: SyncPreferences): Promise<void>
	/** Every note, as an absolute path, with text that is not on the disk. Sync leaves it alone. */
	setUnsavedNotes(paths: readonly string[]): Promise<void>
	getConflict(path: string): Promise<ConflictTexts>
	resolveConflict(path: string, resolution: ConflictResolution): Promise<void>
	getVersionHistory(path: string): Promise<VersionInfo[]>
	downloadVersion(path: string, version: number): Promise<string>
	restoreVersion(path: string, version: number): Promise<void>
	listDeletedFiles(): Promise<DeletedFileInfo[]>
	restoreDeletedFile(path: string): Promise<void>
	/** `null` for a file that the server does not have, or while nothing syncs. */
	getNoteMetadata(path: string): Promise<NoteSyncMetadata | null>
	onStatus(callback: (status: SyncStatus) => void): () => void
	/** Every path that waits for a decision. */
	onConflicts(callback: (paths: string[]) => void): () => void
	onActivity(callback: (activity: SyncActivity) => void): () => void
	/** Sync waits for this note, an absolute path, to be written. */
	onSaveRequest(callback: (path: string) => void): () => void
	/** A rename changed what is excluded. */
	onPreferences(callback: (preferences: SyncPreferences) => void): () => void
}
