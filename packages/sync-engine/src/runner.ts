import type { SyncPreferences } from "@pitaya/platform"
import {
	downloadBatch,
	listFileIndex,
	type RemoteFileInfo,
	SyncError,
	throttleDelayMs,
} from "@pitaya/sync-api"
import { decrypt } from "./crypto"
import type { FileState } from "./db"
import type { HeldPaths } from "./heldPaths"
import {
	type LocalFileInfo,
	type PlannedAction,
	planFullSync,
	remoteFileMetadata,
	scanLocalFiles,
} from "./planner"
import type { EmitSyncEvent } from "./protocol"
import type { SyncOp } from "./queue"
import { syncRuntime } from "./runtime"
import { noteOf, rulesOf } from "./trades"
import {
	adoptRemoteVersion,
	applyRemoteContent,
	applyResolution,
	collabRole,
	deleteLocalFile,
	deleteRemoteFile,
	downloadFile,
	isOnServer,
	remoteContent,
	renameLocalFile,
	renameRemoteFile,
	restoreRemoteFile,
	type SyncContext,
	type SyncOutcome,
	settleFileState,
	settleOrUpload,
	uploadFile,
} from "./transfer"
import { findUnseenMoves, saveUnseenMoves, type UnseenMove } from "./unseenMoves"
import { accessDenial, errorMessage, isPathForbidden, resolveInVault, runPool } from "./util"
import { withheldPaths, withhold } from "./withheldPaths"

const DOWNLOAD_BATCH_ITEMS = 100
const DOWNLOAD_BATCH_BYTES = 32 * 1024 * 1024
const UPLOAD_CONCURRENCY = 4
const THROTTLE_RETRIES = 5
const MAX_THROTTLE_WAIT_MS = 60_000

export async function retryThrottled<T>(task: () => Promise<T>): Promise<T> {
	for (let attempt = 0; ; attempt += 1) {
		try {
			return await task()
		} catch (error) {
			const delay = throttleDelayMs(error)
			if (delay === null || attempt >= THROTTLE_RETRIES) throw error
			await new Promise((resolve) => setTimeout(resolve, Math.min(delay, MAX_THROTTLE_WAIT_MS)))
		}
	}
}

function uploadConcurrency(ctx: SyncContext): number {
	const serverLimit = ctx.limits?.maxConcurrentUploads ?? 0
	return serverLimit > 0 ? Math.min(UPLOAD_CONCURRENCY, serverLimit) : UPLOAD_CONCURRENCY
}

export type PlanMode = "initial" | "reconcile"

export function log(emit: EmitSyncEvent, level: "info" | "warn" | "error", message: string): void {
	emit("sync-log", { level, message })
}

export function logDecomposed(emit: EmitSyncEvent, path: string): void {
	log(emit, "warn", `${path} not synced: the server stores its name in decomposed Unicode`)
}

export function fileEvent(emit: EmitSyncEvent, path: string, status: string): void {
	emit("sync-file-event", { path, status })
}

const OUTCOME_LOG: Partial<Record<SyncOutcome, string>> = {
	pushed: "Pushed",
	pulled: "Pulled",
	merged: "Merged",
	deleted: "Deleted",
}

export function reportOutcome(emit: EmitSyncEvent, path: string, outcome: SyncOutcome): void {
	if (outcome === "restored") {
		log(emit, "warn", `Discarded local changes to read-only ${path}`)
		fileEvent(emit, path, "synced")
		return
	}
	if (outcome === "withheld") {
		log(emit, "warn", `Kept local changes to ${path}; you no longer have access to it`)
		fileEvent(emit, path, "no-access")
		return
	}
	if (outcome === "held") {
		if (noteOf(path)) {
			log(
				emit,
				"warn",
				`${path} not synced: more people could read these comments than their note. They sync after the note, once the desktop app ran for someone who manages the vault`,
			)
			fileEvent(emit, path, "waiting")
			return
		}
		log(
			emit,
			"warn",
			`${path} not synced: after its move, people without access to its old place could read it. Undo the move, or make it in the desktop app`,
		)
		fileEvent(emit, path, "waiting")
		return
	}
	if (outcome === "kept-live") {
		log(emit, "info", `Merge conflict on ${path}: kept live version`)
		fileEvent(emit, path, "merged")
		return
	}
	if (outcome === "conflict" || outcome === "unresolved") {
		fileEvent(emit, path, "conflict")
		log(
			emit,
			"warn",
			outcome === "conflict"
				? `Conflict detected: ${path}`
				: `Conflict in ${path} is still open: this choice would lose text. Edit the file by hand or keep the other version`,
		)
		emit("sync-conflict", { path })
		return
	}
	const message = OUTCOME_LOG[outcome]
	if (message) log(emit, "info", `${message}: ${path}`)
	fileEvent(emit, path, outcome === "merged" || outcome === "deleted" ? outcome : "synced")
}

const FOLLOWER_SKIPPED_OPS = new Set<SyncOp["type"]>([
	"upload",
	"deleteRemote",
	"delete",
	"restore",
])

export async function executeOp(ctx: SyncContext, op: SyncOp, emit: EmitSyncEvent): Promise<void> {
	if ("path" in op && collabRole(ctx, op.path) === "follower") {
		if (FOLLOWER_SKIPPED_OPS.has(op.type)) return
		if (op.type === "download") {
			reportOutcome(emit, op.path, await adoptRemoteVersion(ctx, op.path))
			return
		}
	}
	switch (op.type) {
		case "upload":
			if (!ctx.access.canWrite(op.path)) {
				reportOutcome(emit, op.path, await restoreRemoteFile(ctx, op.path))
				return
			}
			fileEvent(emit, op.path, "uploading")
			reportOutcome(emit, op.path, await uploadFile(ctx, op.path))
			return
		case "download":
			fileEvent(emit, op.path, "downloading")
			reportOutcome(emit, op.path, await downloadFile(ctx, op.path, op.version))
			return
		case "restore":
			reportOutcome(emit, op.path, await restoreRemoteFile(ctx, op.path))
			return
		case "delete":
			fileEvent(emit, op.path, "deleting")
			reportOutcome(emit, op.path, await deleteLocalFile(ctx, op.path))
			return
		case "deleteRemote":
			fileEvent(emit, op.path, "deleting-remote")
			reportOutcome(emit, op.path, await deleteRemoteFile(ctx, op.path))
			return
		case "rename":
			fileEvent(emit, op.oldPath, "renaming")
			reportOutcome(emit, op.newPath, await renameLocalFile(ctx, op.oldPath, op.newPath))
			return
		case "renameRemote":
			fileEvent(emit, op.oldPath, "renaming-remote")
			reportOutcome(emit, op.newPath, await renameRemoteFile(ctx, op.oldPath, op.newPath))
			return
		case "resolveConflict":
			fileEvent(emit, op.path, "resolving")
			reportOutcome(emit, op.path, await applyResolution(ctx, op.path, op.resolution))
			return
		case "settle":
			reportOutcome(emit, op.path, await settleOrUpload(ctx, op.path))
			return
	}
}

export interface PendingDownload {
	path: string
	version: number
	sizeBytes?: number | null
}

type DownloadSettler = (path: string, error: unknown) => Promise<void> | void

function downloadChunks(downloads: PendingDownload[]): PendingDownload[][] {
	const chunks: PendingDownload[][] = []
	let current: PendingDownload[] = []
	let bytes = 0
	for (const download of downloads) {
		const size = download.sizeBytes ?? 0
		if (
			current.length > 0 &&
			(current.length >= DOWNLOAD_BATCH_ITEMS || bytes + size > DOWNLOAD_BATCH_BYTES)
		) {
			chunks.push(current)
			current = []
			bytes = 0
		}
		current.push(download)
		bytes += size
	}
	if (current.length > 0) chunks.push(current)
	return chunks
}

export async function downloadMany(
	ctx: SyncContext,
	downloads: PendingDownload[],
	emit: EmitSyncEvent,
	settle: DownloadSettler,
	stopped: () => boolean = () => false,
): Promise<void> {
	for (const chunk of downloadChunks(downloads)) {
		if (stopped()) return
		const pending = new Map(chunk.map((download) => [download.path, download.version]))
		for (const path of pending.keys()) fileEvent(emit, path, "downloading")
		try {
			await retryThrottled(() =>
				downloadBatch(
					ctx.api,
					ctx.vaultId,
					[...pending.keys()].map((path) => ({ path })),
					async (frame) => {
						if (!pending.has(frame.path)) return
						pending.delete(frame.path)
						let failure: unknown = null
						try {
							if (frame.status === "ok") {
								const remote = remoteContent(decrypt(frame.body, ctx.vek), frame.version)
								reportOutcome(emit, frame.path, await applyRemoteContent(ctx, frame.path, remote))
							} else if (frame.status === "forbidden") {
								throw new SyncError("forbidden", `Download ${frame.path}: forbidden`)
							} else if (frame.status !== "not_found") {
								throw new Error(`Download ${frame.path}: ${frame.status}`)
							}
						} catch (error) {
							failure = error
						}
						await settle(frame.path, failure)
					},
				),
			)
		} catch (error) {
			for (const path of pending.keys()) await settle(path, error)
			continue
		}
		for (const path of pending.keys()) {
			await settle(path, new Error(`Download ${path}: missing from batch response`))
		}
	}
}

export interface FullSyncResult {
	latestEventId: string | null
	readOnlyLocal: string[]
}

export async function removeUnreadableFiles(
	ctx: SyncContext,
	states: Map<string, FileState>,
	local: Map<string, LocalFileInfo>,
	emit: EmitSyncEvent,
): Promise<void> {
	if (ctx.access.provisional) return
	for (const [path, state] of states) {
		if (ctx.access.canRead(path)) continue
		const localFile = local.get(path)
		if (localFile && (localFile.hash !== state.localHash || state.syncStatus === "conflict")) {
			withhold(ctx.db, path, localFile.hash)
			log(emit, "warn", `Kept local changes to ${path}; you no longer have access to it`)
		} else if (localFile) {
			await syncRuntime().fs.rm(resolveInVault(ctx.vaultPath, path))
			local.delete(path)
			fileEvent(emit, path, "deleted")
		} else {
			withhold(ctx.db, path, state.localHash)
		}
		ctx.db.deleteFileState(path)
		states.delete(path)
	}
}

function partition<T>(items: T[], isFirst: (item: T) => boolean): [T[], T[]] {
	return [items.filter(isFirst), items.filter((item) => !isFirst(item))]
}

function fileStates(ctx: SyncContext): Map<string, FileState> {
	return new Map(ctx.db.listFileStates().map((state) => [state.filePath, state]))
}

async function unseenMovesOf(
	ctx: SyncContext,
	states: Map<string, FileState>,
	local: Map<string, LocalFileInfo>,
	remoteFiles: RemoteFileInfo[] = [],
): Promise<UnseenMove[]> {
	const isSomethingGone = [...states.keys()].some((path) => !local.has(path))
	if (!isSomethingGone) return []
	return findUnseenMoves(
		states,
		local,
		await rulesOf(ctx),
		remoteFiles.map((file) => file.path),
	)
}

/**
 * Tells the server the new names of restricted files and folders before anything else, so that
 * their rules go along. One that fails leaves its file, and what is new in its folder, unsent.
 */
async function sendUnseenMoves(
	ctx: SyncContext,
	states: Map<string, FileState>,
	local: Map<string, LocalFileInfo>,
	remoteFiles: RemoteFileInfo[],
	emit: EmitSyncEvent,
	report: (path: string, error: unknown) => void,
): Promise<boolean> {
	const moves = await unseenMovesOf(ctx, states, local, remoteFiles)
	saveUnseenMoves(ctx.db, moves)
	const [unclear, clear] = partition(moves, (move) => move.isUnclear === true)
	for (const path of new Set(unclear.map((move) => move.from))) {
		log(
			emit,
			"warn",
			`${path} is restricted and gone, and several new files have its name, so they do not sync. Give all but the restricted one another name`,
		)
	}
	const remotePaths = new Set(remoteFiles.map((file) => file.path))
	let isSent = false
	for (const { from, to } of clear.flatMap((move) => move.files)) {
		const isAllowed = ctx.access.canWrite(from) && ctx.access.canWrite(to)
		if (!remotePaths.has(from) || !isAllowed) continue
		try {
			await retryThrottled(() =>
				executeOp(ctx, { type: "renameRemote", oldPath: from, newPath: to }, emit),
			)
			isSent = true
		} catch (error) {
			report(to, error)
		}
	}
	return isSent
}

export async function runFullSync(
	ctx: SyncContext & { heldPaths: HeldPaths },
	preferences: SyncPreferences,
	mode: PlanMode,
	emit: EmitSyncEvent,
): Promise<FullSyncResult> {
	const progress = (total: number, completed: number, phase: string) => {
		if (mode === "initial") emit("sync-initial-progress", { total, completed, phase })
	}
	progress(0, 0, "listing")
	let firstError: unknown = null
	let denied = false
	const report = (path: string, error: unknown) => {
		if (isPathForbidden(error)) {
			log(emit, "warn", `${path} skipped: no access on the server`)
			fileEvent(emit, path, "no-access")
			return
		}
		log(emit, "error", `Sync failed: ${path} — ${errorMessage(error)}`)
		fileEvent(emit, path, `error: ${errorMessage(error)}`)
		if (accessDenial(error, "path")) {
			denied = true
			firstError = error
		} else {
			firstError ??= error
		}
	}
	let states = fileStates(ctx)
	const scan = async () => {
		const local = await scanLocalFiles(ctx.vaultPath, preferences, states)
		saveUnseenMoves(ctx.db, await unseenMovesOf(ctx, states, local))
		return local
	}
	let [{ files: remoteFiles, latestEventId }, local] = await Promise.all([
		listFileIndex(ctx.api, ctx.vaultId),
		scan(),
	])
	if (await sendUnseenMoves(ctx, states, local, remoteFiles, emit, report)) {
		states = fileStates(ctx)
		;({ files: remoteFiles, latestEventId } = await listFileIndex(ctx.api, ctx.vaultId))
		saveUnseenMoves(ctx.db, await unseenMovesOf(ctx, states, local, remoteFiles))
	}
	await removeUnreadableFiles(ctx, states, local, emit)
	const remotePaths = new Set(remoteFiles.map((file) => file.path))
	for (const path of withheldPaths(ctx.db).keys()) {
		if (!remotePaths.has(path)) local.delete(path)
	}
	const { actions, settled, readOnlyLocal, decomposedRemote, held } = planFullSync(
		remoteFiles,
		states,
		local,
		preferences,
		ctx.access,
	)
	ctx.heldPaths.replace(held)
	for (const path of decomposedRemote) logDecomposed(emit, path)
	ctx.db.transaction(() => {
		for (const remote of remoteFiles) {
			ctx.db.upsertNoteMetadata(remote.path, remoteFileMetadata(remote))
		}
		for (const file of settled) settleFileState(ctx, file.path, file.hash, file.version, file)
	})
	progress(actions.length, 0, "syncing")

	let completed = 0
	const finish = (path: string, error: unknown) => {
		if (error) report(path, error)
		completed += 1
		progress(actions.length, completed, "syncing")
	}
	const run = async (action: PlannedAction) => {
		if (denied) return
		try {
			await retryThrottled(() => executeOp(ctx, action, emit))
			finish(action.path, null)
		} catch (error) {
			finish(action.path, error)
		}
	}
	const sizes = new Map(remoteFiles.map((file) => [file.path, file.sizeBytes]))
	const byType = <T extends PlannedAction["type"]>(type: T) =>
		actions.filter((action): action is Extract<PlannedAction, { type: T }> => action.type === type)
	await downloadMany(
		ctx,
		byType("download").map((action) => ({ ...action, sizeBytes: sizes.get(action.path) })),
		emit,
		finish,
		() => denied,
	)
	const uploads = byType("upload")
	// Where a disk ignores case, another device would take the deletion for the new name too.
	const uploadedNames = new Set(uploads.map(({ path }) => path.toLowerCase()))
	const [first, last] = partition(byType("deleteRemote"), ({ path }) =>
		uploadedNames.has(path.toLowerCase()),
	)
	for (const action of [...byType("delete"), ...first]) await run(action)
	await runPool(uploads, uploadConcurrency(ctx), run)
	for (const action of last) {
		const hash = states.get(action.path)?.localHash
		const copies = uploads.filter(({ path }) => local.get(path)?.hash === hash)
		const arrived = await Promise.all(copies.map(({ path }) => isOnServer(ctx, path)))
		if (arrived.every(Boolean)) await run(action)
		else finish(action.path, null)
	}

	if (firstError) throw firstError
	if (mode === "initial") {
		progress(actions.length, actions.length, "complete")
		emit("sync-initial-complete", undefined)
	}
	return { latestEventId, readOnlyLocal }
}
