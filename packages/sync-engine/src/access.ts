import type {
	AccessRule,
	EffectiveAccess,
	EffectiveAccessLevel,
	EffectiveAccessRule,
} from "@pitaya/platform"
import { normalizeUnicode } from "@pitaya/platform/utils"

export interface KnownRule {
	path: string
	/** Only the managers of a vault learn that a rule does not limit who can read. */
	restricted: boolean
}

export interface SyncAccess {
	/** The rules of the vault. Missing while nobody told this device about them. */
	readonly rules?: readonly KnownRule[]
	/**
	 * The server did not confirm this access. Its file list may then leave out files for a reason
	 * this device does not know, so nothing on disk may be removed and no local edit overwritten.
	 */
	readonly provisional?: boolean
	canRead(path: string): boolean
	canWrite(path: string): boolean
}

export const FULL_ACCESS: SyncAccess = {
	rules: [],
	canRead: () => true,
	canWrite: () => true,
}

export const READ_ONLY_ACCESS: SyncAccess = {
	canRead: () => true,
	canWrite: () => false,
}

const LEVEL_RANK: Record<EffectiveAccessLevel, number> = { none: 0, view: 1, edit: 2 }

export function ruleMatches(rule: { path: string }, path: string): boolean {
	return rule.path.endsWith("/") ? path.startsWith(rule.path) : path === rule.path
}

/** The nearest place around a path that only some members can read. */
export function nearestLimit(rules: readonly KnownRule[], path: string): KnownRule | null {
	const around = rules.filter((rule) => rule.restricted && ruleMatches(rule, path))
	return around.sort((left, right) => right.path.length - left.path.length)[0] ?? null
}

export function accessLevel(access: EffectiveAccess, path: string): EffectiveAccessLevel {
	if (access.all) return "edit"
	let deepest: EffectiveAccessRule | null = null
	for (const rule of access.rules) {
		if (ruleMatches(rule, path) && (!deepest || rule.path.length > deepest.path.length)) {
			deepest = rule
		}
	}
	return deepest?.level ?? access.base
}

/** `vaultRules` are the rules that only the managers of a vault get. */
export function accessFor(access: EffectiveAccess, vaultRules?: readonly AccessRule[]): SyncAccess {
	if (access.all) {
		const rules = vaultRules?.map((rule) => ({
			path: normalizeUnicode(rule.path),
			restricted: rule.restricted,
		}))
		return { ...FULL_ACCESS, rules }
	}
	const rules = access.rules.map((rule) => ({ ...rule, path: normalizeUnicode(rule.path) }))
	const rank = (path: string) =>
		LEVEL_RANK[accessLevel({ ...access, rules }, normalizeUnicode(path))]
	return {
		rules: rules.map((rule) => ({ path: rule.path, restricted: true })),
		canRead: (path) => rank(path) >= LEVEL_RANK.view,
		canWrite: (path) => rank(path) >= LEVEL_RANK.edit,
	}
}
