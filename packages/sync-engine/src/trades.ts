import { hashBytes } from "@pitaya/platform/hash"
import { getVaultOverview } from "@pitaya/sync-api"
import { accessFor, type KnownRule, nearestLimit, ruleMatches } from "./access"
import type { SyncDb } from "./db"
import { syncRuntime } from "./runtime"
import type { SyncContext } from "./transfer"
import { resolveInVault } from "./util"

const HELD_TRADES_META = "heldTrades"
export const COMMENTS = ".pitaya/comments/"
const EMPTY_HASH = hashBytes(new Uint8Array(0))

interface HeldTrade {
	/** The rule that held for the path when its trade started to wait. */
	place: string | null
	/** The rule of the place where the text comes from. */
	origin: string
}

type HeldTrades = Map<string, HeldTrade>

function heldTrades(db: SyncDb): HeldTrades {
	const stored = db.getMeta(HELD_TRADES_META)
	return new Map(stored ? (JSON.parse(stored) as [string, HeldTrade][]) : [])
}

function save(db: SyncDb, trades: HeldTrades): void {
	db.setMeta(HELD_TRADES_META, JSON.stringify([...trades]))
}

export function noteOf(path: string): string | null {
	return path.startsWith(COMMENTS) && path.endsWith(".json")
		? path.slice(COMMENTS.length, -".json".length)
		: null
}

function nameOf(path: string): string {
	return path.slice(path.lastIndexOf("/") + 1)
}

/** The hash of a file with text. */
async function textAt(ctx: SyncContext, path: string): Promise<string | null> {
	const file = resolveInVault(ctx.vaultPath, path)
	try {
		const stats = await syncRuntime().fs.lstat(file)
		if (!stats.isFile() || stats.size === 0) return null
		const state = ctx.db.getFileState(path)
		if (state?.localMtime === Math.trunc(stats.mtimeMs) && state.localSize === stats.size) {
			return state.localHash
		}
		return hashBytes(await syncRuntime().fs.readFile(file))
	} catch {
		return null
	}
}

export async function rulesOf(ctx: SyncContext): Promise<readonly KnownRule[]> {
	if (ctx.access.rules) return ctx.access.rules
	const overview = await getVaultOverview(ctx.api, ctx.vaultId)
	return accessFor(overview.myAccess, overview.accessRules).rules ?? []
}

/** Paths whose last synced text is somewhere else on this device now. */
async function sourcesOf(ctx: SyncContext, path: string, text: string): Promise<string[]> {
	const sources: string[] = []
	for (const known of ctx.db.pathsWithAncestor(text)) {
		if (known !== path && (await textAt(ctx, known)) !== text) sources.push(known)
	}
	return sources
}

/** Where the last synced text of a path went, when the text that came from there was changed too. */
async function targetsOf(ctx: SyncContext, path: string, text: string): Promise<string[]> {
	const targets: string[] = []
	for (const state of ctx.db.listFileStates()) {
		const isOther = state.filePath !== path && state.ancestorHash !== text
		if (!isOther || nameOf(state.filePath) !== nameOf(path)) continue
		if ((await textAt(ctx, state.filePath)) === text) targets.push(state.filePath)
	}
	return targets
}

/** Whether somebody restricted the place after its trade started to wait, or opened the other one. */
function isReleased(trades: HeldTrades, rules: readonly KnownRule[], path: string): boolean {
	const trade = trades.get(path)
	if (!trade) return false
	const place = nearestLimit(rules, path)?.path
	const isOriginOpen = !rules.some((rule) => rule.restricted && rule.path === trade.origin)
	return isOriginOpen || (place !== undefined && place !== trade.place)
}

/** The rule around the place where the text at a path comes from, when it leaves that rule. */
async function limitLeft(
	ctx: SyncContext,
	path: string,
	text: string,
	old: string,
	trades: HeldTrades,
): Promise<string | null> {
	let origins = await sourcesOf(ctx, path, text)
	if (origins.length === 0 && old !== EMPTY_HASH) origins = await targetsOf(ctx, path, old)
	if (origins.length === 0) return null
	const rules = await rulesOf(ctx)
	if (origins.some((origin) => isReleased(trades, rules, origin))) return null
	for (const origin of origins) {
		const limit = nearestLimit(rules, origin)
		if (limit && !ruleMatches(limit, path)) return limit.path
	}
	return null
}

/**
 * Whether a file that the server has at a path got the text of a restricted one by trading names
 * with it. The rule stays at the path, so more people could read the text. Once found, this holds
 * for every later text of the file too.
 */
async function opensRestricted(ctx: SyncContext, path: string): Promise<boolean> {
	if (ctx.access.rules && !ctx.access.rules.some((rule) => rule.restricted)) return false
	// The other side can be sent during this check, and then its trade is forgotten.
	const trades = heldTrades(ctx.db)
	const old = ctx.db.getFileState(path)?.ancestorHash
	const text = await textAt(ctx, path)
	if (!old || !text || text === old) {
		forgetTrade(ctx.db, path)
		return false
	}
	if (trades.has(path)) return !isReleased(trades, await rulesOf(ctx), path)
	const origin = await limitLeft(ctx, path, text, old, trades)
	if (!origin) return false
	const place = nearestLimit(await rulesOf(ctx), path)?.path ?? null
	save(ctx.db, heldTrades(ctx.db).set(path, { place, origin }))
	return true
}

/**
 * Whether a file waits because it traded names with one that other people can read. Both sides wait,
 * and so do their comments, until the trade is undone or somebody restricts the place. A computer
 * can restrict it and trade the names on the server. Comments in a restricted place follow what
 * was decided about their note.
 */
export async function isHeldTrade(ctx: SyncContext, path: string): Promise<boolean> {
	const note = noteOf(path)
	if (note && (await isHeldTrade(ctx, note))) return true
	if (note && nearestLimit(ctx.access.rules ?? [], path)) return false
	if (await opensRestricted(ctx, path)) return true
	const old = ctx.db.getFileState(path)?.ancestorHash
	const text = await textAt(ctx, path)
	if (old && text && text !== old) {
		for (const source of await sourcesOf(ctx, path, text)) {
			if (await opensRestricted(ctx, source)) return true
		}
	}
	return false
}

export function forgetTrade(db: SyncDb, path: string): void {
	const trades = heldTrades(db)
	if (trades.delete(path)) save(db, trades)
}
