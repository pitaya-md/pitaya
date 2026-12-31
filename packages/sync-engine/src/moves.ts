import { getVaultOverview, listFileIndex } from "@pitaya/sync-api"
import { accessFor, type KnownRule, ruleMatches } from "./access"
import type { SyncContext } from "./transfer"

export interface MoveOutOfRules {
	/** Other people could read the versions of the file at its new path. */
	leavesRule: boolean
	/** The rules that the server copies to another folder with the file, as `from\nto`. */
	carries: string[]
}

/** Where the server copies the rule of a folder when a file leaves it by a rename. */
export function newFolder(rule: string, from: string, to: string): string | null {
	const rest = from.slice(rule.length)
	if (!rule.endsWith("/") || !to.endsWith(`/${rest}`)) return null
	const folder = to.slice(0, to.length - rest.length)
	return folder.startsWith(rule) || rule.startsWith(folder) ? null : folder
}

async function hasFilesIn(ctx: SyncContext, folder: string, except: string): Promise<boolean> {
	const isOther = (path: string) => path !== except && path.startsWith(folder)
	const known = ctx.db.listFileStates()
	if (known.some((state) => state.serverVersion && isOther(state.filePath))) return true
	const { files } = await listFileIndex(ctx.api, ctx.vaultId)
	return files.some((file) => isOther(file.path))
}

/**
 * Whether a file leaves the nearest place around it that only some members can read. It does not
 * compare who can read the two places. The rule of that place goes along when it is about the file
 * itself, or when its whole folder gets another name.
 */
export async function ruleLeftBehind(
	ctx: SyncContext,
	from: string,
	to: string,
): Promise<MoveOutOfRules> {
	let { rules } = ctx.access
	if (!rules) {
		const overview = await getVaultOverview(ctx.api, ctx.vaultId)
		rules = accessFor(overview.myAccess, overview.accessRules).rules ?? []
	}
	const carries: string[] = []
	const limits = rules.filter((rule) => rule.restricted)
	const around = limits.filter((rule) => ruleMatches(rule, from))
	const nearest = around.sort((left, right) => right.path.length - left.path.length)[0]
	if (!nearest || nearest.path === from) return { leavesRule: false, carries }
	const isInside = (rule: KnownRule) =>
		rule.path.length > nearest.path.length && ruleMatches(rule, to)
	if (ruleMatches(nearest, to)) return { leavesRule: rules.some(isInside), carries }
	for (const rule of around) {
		if (ruleMatches(rule, to)) continue
		const folder = newFolder(rule.path, from, to)
		const carried = `${rule.path}\n${folder}`
		if (folder && ctx.carriedRules?.has(carried)) continue
		const isTaken = rules.some((known) => known.path === folder)
		if (folder && !isTaken && !(await hasFilesIn(ctx, folder, to))) carries.push(carried)
		else if (rule === nearest) return { leavesRule: true, carries }
	}
	return { leavesRule: false, carries }
}
