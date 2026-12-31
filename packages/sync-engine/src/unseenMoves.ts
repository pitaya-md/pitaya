import type { KnownRule } from "./access"
import { nearestLimit, ruleMatches } from "./access"
import type { FileState, SyncDb } from "./db"
import { newFolder } from "./moves"
import type { LocalFileInfo } from "./planner"
import { noteOf } from "./trades"

const UNSEEN_MOVES_META = "unseenMoves"

/**
 * A restricted file or folder that has another name since no engine watched. Its rule goes along
 * once the server hears of the new name.
 */
export interface UnseenMove {
	/** The path of the rule, which ends with a slash for a folder. */
	from: string
	to: string
	files: { from: string; to: string }[]
	/** Several files can be the restricted one, so all of them wait until one is left. */
	isUnclear?: boolean
}

function unseenMoves(db: SyncDb): UnseenMove[] {
	const stored = db.getMeta(UNSEEN_MOVES_META)
	return stored ? (JSON.parse(stored) as UnseenMove[]) : []
}

export function saveUnseenMoves(db: SyncDb, moves: UnseenMove[]): void {
	db.setMeta(UNSEEN_MOVES_META, JSON.stringify(moves))
}

function nameOf(path: string): string {
	return path.slice(path.lastIndexOf("/") + 1)
}

/**
 * Finds where files went that are restricted themselves: to the only new file with the same text or
 * else the same name. A wrong guess restricts a new file, which a person can see and undo.
 */
function findRestrictedFiles(
	gone: readonly FileState[],
	byHash: ReadonlyMap<string, string>,
	newFiles: ReadonlyMap<string, string[]>,
	isFree: (place: string) => boolean,
): UnseenMove[] {
	const moves: UnseenMove[] = []
	const taken = new Set<string>()
	const add = (from: string, to: string, isUnclear?: boolean) => {
		taken.add(to)
		moves.push({ from, to, files: [{ from, to }], ...(isUnclear && { isUnclear }) })
	}
	const changed: string[] = []
	for (const { filePath, localHash } of gone) {
		const to = localHash ? byHash.get(localHash) : undefined
		if (to && !taken.has(to) && isFree(to)) add(filePath, to)
		else changed.push(filePath)
	}
	for (const from of changed) {
		const name = nameOf(from)
		const targets = (newFiles.get(name) ?? []).filter((to) => isFree(to))
		const others = targets.filter((to) => !moves.some((move) => !move.isUnclear && move.to === to))
		const isAlone = changed.every((path) => path === from || nameOf(path) !== name)
		for (const to of others) add(from, to, others.length > 1 || !isAlone)
	}
	return moves
}

/**
 * Finds restricted files that disappeared, and the new files that took their place in a folder that
 * is otherwise unknown. A folder with files on the server is left out, because the server does not
 * give it the rule: a note that goes there leaves its restriction on purpose.
 */
export function findUnseenMoves(
	states: ReadonlyMap<string, FileState>,
	local: ReadonlyMap<string, LocalFileInfo>,
	rules: readonly KnownRule[],
	remotePaths: readonly string[] = [],
): UnseenMove[] {
	const gone: FileState[] = []
	const goneAlone: FileState[] = []
	for (const state of states.values()) {
		if (!state.serverVersion || local.has(state.filePath)) continue
		const limit = nearestLimit(rules, state.filePath)
		if (limit) (limit.path === state.filePath ? goneAlone : gone).push(state)
	}
	if (gone.length + goneAlone.length === 0) return []
	const known = [...remotePaths, ...[...states.values()].map((state) => state.filePath)]
	const isFree = (place: string) =>
		!rules.some((rule) => rule.path === place) &&
		!known.some((path) => ruleMatches({ path: place }, path))
	const newFiles = new Map<string, string[]>()
	for (const path of local.keys()) {
		if (states.has(path)) continue
		const name = nameOf(path)
		const sameName = newFiles.get(name)
		if (sameName) sameName.push(path)
		else newFiles.set(name, [path])
	}
	const byHash = new Map<string, string>()
	for (const path of [...newFiles.values()].flat()) {
		const hash = local.get(path)?.hash
		if (hash) byHash.set(hash, path)
	}
	const moves = new Map<string, UnseenMove>()
	const free = new Map<string, boolean>()
	for (const { filePath: from, localHash } of gone) {
		const limit = nearestLimit(rules, from)
		if (!limit) continue
		const sameText = localHash ? byHash.get(localHash) : undefined
		const targets = [...(newFiles.get(nameOf(from)) ?? []), ...(sameText ? [sameText] : [])]
		for (const to of new Set(targets)) {
			const place = ruleMatches(limit, to) ? null : newFolder(limit.path, from, to)
			if (place === null) continue
			if (!free.has(place)) free.set(place, isFree(place))
			if (!free.get(place)) continue
			const key = `${limit.path}\n${place}`
			const move = moves.get(key) ?? { from: limit.path, to: place, files: [] }
			move.files.push({ from, to })
			moves.set(key, move)
			break
		}
	}
	return [...findRestrictedFiles(goneAlone, byHash, newFiles, isFree), ...moves.values()]
}

/**
 * Whether a new file waits because the server did not hear yet of the new name of its restricted
 * folder. Before that, everyone could read the file. Its comments wait with it.
 */
export function awaitsItsRule(db: SyncDb, path: string): boolean {
	const paths = [path, noteOf(path) ?? path]
	return unseenMoves(db).some(({ to }) => paths.some((it) => ruleMatches({ path: to }, it)))
}

/** Whether a file that is gone here must stay on the server, which has its only sent text. */
export function isMovingUnseen(db: SyncDb, path: string): boolean {
	return unseenMoves(db).some(({ files }) => files.some(({ from }) => from === path))
}
