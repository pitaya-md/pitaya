import { getVaultOverview } from "@pitaya/sync-api"
import { accessFor, type KnownRule, nearestLimit } from "./access"
import { COMMENTS, noteOf } from "./trades"
import type { SyncContext } from "./transfer"

const RECENT_MS = 10_000

interface RecentRules {
	at: number
	rules: readonly KnownRule[]
}

const recentRules = new WeakMap<SyncContext, RecentRules>()

/** A rename moves rules on the server, so the ones from the start of a session can be old. */
async function rulesNow(ctx: SyncContext): Promise<readonly KnownRule[]> {
	const known = recentRules.get(ctx)
	if (known && Date.now() - known.at < RECENT_MS) return known.rules
	const at = Date.now()
	const overview = await getVaultOverview(ctx.api, ctx.vaultId)
	const rules = accessFor(overview.myAccess, overview.accessRules).rules ?? []
	recentRules.set(ctx, { at, rules })
	return rules
}

/**
 * Whether the comments of a restricted note have no rule of their own yet, so that everyone could
 * read them on the server. The desktop app of someone who manages the vault sets that rule.
 */
export async function areCommentsOpen(ctx: SyncContext, path: string): Promise<boolean> {
	const note = noteOf(path)
	if (!note) return false
	const rules = await rulesNow(ctx)
	const limit = nearestLimit(rules, note)
	if (!limit) return false
	const twin = `${COMMENTS}${limit.path}${limit.path.endsWith("/") ? "" : ".json"}`
	return !rules.some((rule) => rule.path === twin)
}
