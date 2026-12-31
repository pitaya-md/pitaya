import { getVaultOverview, isCursorExpired, listChanges } from "@pitaya/sync-api"
import { accessFor } from "./access"
import { LAST_EVENT_ID } from "./cursor"
import type { SyncDb } from "./db"
import type { SyncContext } from "./transfer"

const WITHHELD_PATHS_META = "withheldPaths"
const CHANGES_PAGE_SIZE = 100

/** The hash of the text that this device kept, by path. */
export type WithheldPaths = Map<string, string | null>

/**
 * Notes that the person may no longer read, with text that this device never sent. The text stays
 * on this device. Their paths can be open to more people by now, so nothing there is uploaded until
 * the server has a readable note at the path again.
 */
export function withheldPaths(db: SyncDb): WithheldPaths {
	const stored = db.getMeta(WITHHELD_PATHS_META)
	return new Map(stored ? (JSON.parse(stored) as [string, string | null][]) : [])
}

function save(db: SyncDb, paths: WithheldPaths): void {
	db.setMeta(WITHHELD_PATHS_META, JSON.stringify([...paths]))
}

export function withhold(db: SyncDb, path: string, hash: string | null): void {
	const paths = withheldPaths(db)
	if (paths.has(path) && paths.get(path) === hash) return
	save(db, paths.set(path, hash))
}

export function release(db: SyncDb, path: string): void {
	const paths = withheldPaths(db)
	if (paths.delete(path)) save(db, paths)
}

function nameOf(path: string): string {
	return path.slice(path.lastIndexOf("/") + 1)
}

/** Whether the text of a note is withheld at its path, or at the path it had before a move here. */
export function isWithheld(db: SyncDb, path: string, hash: string): boolean {
	const paths = withheldPaths(db)
	if (paths.has(path)) return true
	return [...paths].some(([known, text]) => text === hash && nameOf(known) === nameOf(path))
}

/**
 * Whether a note that the server no longer has at a path went to where the person cannot read it.
 * The file list only says that it is gone.
 */
export async function hasMovedOutOfReach(ctx: SyncContext, path: string): Promise<boolean> {
	const targets: string[] = []
	let since = ctx.db.getMeta(LAST_EVENT_ID) ?? "0"
	while (true) {
		let changes: Awaited<ReturnType<typeof listChanges>>
		try {
			changes = await listChanges(ctx.api, ctx.vaultId, since, CHANGES_PAGE_SIZE)
		} catch (error) {
			if (!isCursorExpired(error)) throw error
			break
		}
		for (const change of changes) {
			if (change.type === "file_renamed" && change.oldPath === path) targets.push(change.path)
		}
		const last = changes.at(-1)?.id
		if (changes.length < CHANGES_PAGE_SIZE || !last || last === since) break
		since = last
	}
	if (targets.length === 0) return false
	if (targets.some((target) => !ctx.access.canRead(target))) return true
	const { myAccess } = await getVaultOverview(ctx.api, ctx.vaultId)
	const access = accessFor(myAccess)
	return targets.some((target) => !access.canRead(target))
}
