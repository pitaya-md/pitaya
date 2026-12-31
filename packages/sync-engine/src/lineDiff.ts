// The diff of diff-match-patch (Copyright 2018 The diff-match-patch Authors, Apache License 2.0),
// reduced to sequences of line numbers. crates/sync/src/merge/diff.rs is the same algorithm. A merge
// depends on which of several equally short diffs is chosen, so change both files together.

/**
 * Keeps the worst merge to a few seconds in a JavaScript engine without a JIT, as on phones.
 * Counting steps instead of time gives the same merge on every device.
 */
const MAX_STEPS = 2 ** 23

export type EditKind = "equal" | "delete" | "insert"

export interface Edit {
	kind: EditKind
	length: number
}

interface Budget {
	steps: number
}

const equal = (length: number): Edit => ({ kind: "equal", length })
const deletion = (length: number): Edit => ({ kind: "delete", length })
const insertion = (length: number): Edit => ({ kind: "insert", length })

export function diffLines(before: Uint32Array, after: Uint32Array): Edit[] {
	return diff(before, after, { steps: 0 })
}

function diff(before: Uint32Array, after: Uint32Array, budget: Budget): Edit[] {
	const prefix = commonPrefix(before, after)
	if (prefix === before.length && prefix === after.length)
		return prefix === 0 ? [] : [equal(prefix)]
	const beforeRest = before.subarray(prefix)
	const afterRest = after.subarray(prefix)
	const suffix = commonSuffix(beforeRest, afterRest)
	const edits = diffMiddle(
		beforeRest.subarray(0, beforeRest.length - suffix),
		afterRest.subarray(0, afterRest.length - suffix),
		budget,
	)
	if (prefix > 0) edits.unshift(equal(prefix))
	if (suffix > 0) edits.push(equal(suffix))
	return cleanUp(edits, before, after)
}

function diffMiddle(before: Uint32Array, after: Uint32Array, budget: Budget): Edit[] {
	if (before.length === 0) return [insertion(after.length)]
	if (after.length === 0) return [deletion(before.length)]
	if (before.length > after.length) {
		const start = find(before, after, 0)
		if (start !== -1) {
			return [deletion(start), equal(after.length), deletion(before.length - start - after.length)]
		}
	} else {
		const start = find(after, before, 0)
		if (start !== -1) {
			return [
				insertion(start),
				equal(before.length),
				insertion(after.length - start - before.length),
			]
		}
	}
	const replaced = [deletion(before.length), insertion(after.length)]
	if (Math.min(before.length, after.length) === 1) return replaced
	const half = halfMatch(before, after, budget)
	if (half) {
		return [
			...diff(before.subarray(0, half.beforeStart), after.subarray(0, half.afterStart), budget),
			equal(half.length),
			...diff(
				before.subarray(half.beforeStart + half.length),
				after.subarray(half.afterStart + half.length),
				budget,
			),
		]
	}
	const meeting = bisect(before, after, budget)
	if (!meeting) return replaced
	const [x, y] = meeting
	return [
		...diff(before.subarray(0, x), after.subarray(0, y), budget),
		...diff(before.subarray(x), after.subarray(y), budget),
	]
}

/** Finds where the shortest edit paths from both ends meet (Myers 1986). */
function bisect(before: Uint32Array, after: Uint32Array, budget: Budget): [number, number] | null {
	const beforeLength = before.length
	const afterLength = after.length
	const offset = Math.ceil((beforeLength + afterLength) / 2)
	const diagonals = 2 * offset
	const forward = new Int32Array(diagonals).fill(-1)
	const backward = new Int32Array(diagonals).fill(-1)
	forward[offset + 1] = 0
	backward[offset + 1] = 0
	const delta = beforeLength - afterLength
	const meetsGoingForward = delta % 2 !== 0
	let forwardStart = 0
	let forwardEnd = 0
	let backwardStart = 0
	let backwardEnd = 0

	for (let depth = 0; depth < offset; depth += 1) {
		budget.steps += 2 * (depth + 1)
		if (budget.steps > MAX_STEPS) return null

		for (let diagonal = -depth + forwardStart; diagonal <= depth - forwardEnd; diagonal += 2) {
			const index = offset + diagonal
			let x = furthest(forward, index, diagonal, depth)
			let y = x - diagonal
			while (x < beforeLength && y < afterLength && before[x] === after[y]) {
				x += 1
				y += 1
			}
			forward[index] = x
			if (x > beforeLength) {
				forwardEnd += 2
			} else if (y > afterLength) {
				forwardStart += 2
			} else if (meetsGoingForward) {
				const opposite = offset + delta - diagonal
				const reached = opposite >= 0 && opposite < diagonals ? (backward[opposite] as number) : -1
				if (reached !== -1 && x >= beforeLength - reached) return [x, y]
			}
		}

		for (let diagonal = -depth + backwardStart; diagonal <= depth - backwardEnd; diagonal += 2) {
			const index = offset + diagonal
			let x = furthest(backward, index, diagonal, depth)
			let y = x - diagonal
			while (
				x < beforeLength &&
				y < afterLength &&
				before[beforeLength - x - 1] === after[afterLength - y - 1]
			) {
				x += 1
				y += 1
			}
			backward[index] = x
			if (x > beforeLength) {
				backwardEnd += 2
			} else if (y > afterLength) {
				backwardStart += 2
			} else if (!meetsGoingForward) {
				const opposite = offset + delta - diagonal
				const reached = opposite >= 0 && opposite < diagonals ? (forward[opposite] as number) : -1
				if (reached !== -1 && reached >= beforeLength - x) {
					return [
						Math.min(reached, beforeLength),
						Math.min(Math.max(offset + reached - opposite, 0), afterLength),
					]
				}
			}
		}
	}
	return null
}

function furthest(reached: Int32Array, index: number, diagonal: number, depth: number): number {
	const above = reached[index + 1] as number
	const below = reached[index - 1] as number
	return diagonal === -depth || (diagonal !== depth && below < above) ? above : below + 1
}

interface HalfMatch {
	beforeStart: number
	afterStart: number
	length: number
}

/** Looks for a common run at least half as long as the longer side. */
function halfMatch(before: Uint32Array, after: Uint32Array, budget: Budget): HalfMatch | null {
	const beforeIsLonger = before.length > after.length
	const long = beforeIsLonger ? before : after
	const short = beforeIsLonger ? after : before
	if (long.length < 4 || short.length * 2 < long.length) return null
	const second = halfMatchAt(long, short, Math.ceil(long.length / 4), budget)
	const third = halfMatchAt(long, short, Math.ceil(long.length / 2), budget)
	const best = second && third ? (second.length > third.length ? second : third) : (second ?? third)
	if (!best) return null
	const { longStart, shortStart, length } = best
	return beforeIsLonger
		? { beforeStart: longStart, afterStart: shortStart, length }
		: { beforeStart: shortStart, afterStart: longStart, length }
}

function halfMatchAt(
	long: Uint32Array,
	short: Uint32Array,
	seedStart: number,
	budget: Budget,
): { longStart: number; shortStart: number; length: number } | null {
	const seed = long.subarray(seedStart, seedStart + Math.floor(long.length / 4))
	let best = { longStart: 0, shortStart: 0, length: 0 }
	for (let found = find(short, seed, 0); found !== -1; found = find(short, seed, found + 1)) {
		const following = commonPrefix(long.subarray(seedStart), short.subarray(found))
		const preceding = commonSuffix(long.subarray(0, seedStart), short.subarray(0, found))
		budget.steps += preceding + following
		if (budget.steps > MAX_STEPS) return null
		if (best.length < preceding + following) {
			best = {
				longStart: seedStart - preceding,
				shortStart: found - preceding,
				length: preceding + following,
			}
		}
	}
	return best.length * 2 >= long.length ? best : null
}

function matchesAt(lines: Uint32Array, needle: Uint32Array, start: number): boolean {
	for (let index = 0; index < needle.length; index += 1) {
		if (lines[start + index] !== needle[index]) return false
	}
	return true
}

function find(lines: Uint32Array, needle: Uint32Array, from: number): number {
	for (let start = from; start <= lines.length - needle.length; start += 1) {
		if (matchesAt(lines, needle, start)) return start
	}
	return -1
}

function commonPrefix(left: Uint32Array, right: Uint32Array): number {
	const limit = Math.min(left.length, right.length)
	let length = 0
	while (length < limit && left[length] === right[length]) length += 1
	return length
}

function commonSuffix(left: Uint32Array, right: Uint32Array): number {
	const limit = Math.min(left.length, right.length)
	let length = 0
	while (length < limit && left[left.length - length - 1] === right[right.length - length - 1]) {
		length += 1
	}
	return length
}

/**
 * Merges neighboring edits of a kind, moves what a deletion and an insertion share into the
 * equalities around them, and slides single edits over an equality they can absorb.
 */
function cleanUp(edits: Edit[], before: Uint32Array, after: Uint32Array): Edit[] {
	let current = edits
	for (;;) {
		const { slid, changed } = slideEdits(joinEdits(current, before, after), before, after)
		if (!changed) return slid
		current = slid
	}
}

function joinEdits(edits: readonly Edit[], before: Uint32Array, after: Uint32Array): Edit[] {
	const joined: Edit[] = []
	let position = START
	let run = 0
	let deleted = 0
	let inserted = 0
	const extendEqual = (length: number) => {
		const last = joined.at(-1)
		if (last?.kind === "equal") joined[joined.length - 1] = equal(last.length + length)
		else joined.push(equal(length))
	}
	for (const edit of [...edits, equal(0)]) {
		if (edit.kind !== "equal") {
			run += 1
			if (edit.kind === "delete") deleted += edit.length
			else inserted += edit.length
			continue
		}
		const removed = before.subarray(position.before, position.before + deleted)
		const added = after.subarray(position.after, position.after + inserted)
		position = {
			before: position.before + deleted + edit.length,
			after: position.after + inserted + edit.length,
		}
		if (run === 0) {
			extendEqual(edit.length)
			continue
		}
		let following = edit.length
		if (run > 1 && deleted > 0 && inserted > 0) {
			const prefix = commonPrefix(added, removed)
			if (prefix > 0) extendEqual(prefix)
			const suffix = commonSuffix(added.subarray(prefix), removed.subarray(prefix))
			deleted -= prefix + suffix
			inserted -= prefix + suffix
			following += suffix
		}
		if (deleted > 0) joined.push(deletion(deleted))
		if (inserted > 0) joined.push(insertion(inserted))
		joined.push(equal(following))
		run = 0
		deleted = 0
		inserted = 0
	}
	const last = joined.at(-1)
	if (last?.kind === "equal" && last.length === 0) joined.pop()
	return joined
}

function slideEdits(
	edits: readonly Edit[],
	before: Uint32Array,
	after: Uint32Array,
): { slid: Edit[]; changed: boolean } {
	const slid = edits.slice(0, 1)
	let position = slid[0] ? advance(START, slid[0]) : START
	let changed = false
	let index = 1
	while (index + 1 < edits.length) {
		const edit = edits[index] as Edit
		const next = edits[index + 1] as Edit
		const previous = slid.at(-1)
		const afterEdit = advance(position, edit)
		if (previous?.kind === "equal" && next.kind === "equal") {
			const text =
				edit.kind === "insert"
					? after.subarray(position.after, afterEdit.after)
					: before.subarray(position.before, afterEdit.before)
			const preceding = before.subarray(position.before - previous.length, position.before)
			const following = before.subarray(afterEdit.before, afterEdit.before + next.length)
			const joined = equal(previous.length + next.length)
			const endsWithPreceding =
				text.length >= preceding.length &&
				matchesAt(text, preceding, text.length - preceding.length)
			const startsWithFollowing = text.length >= following.length && matchesAt(text, following, 0)
			if (endsWithPreceding || startsWithFollowing) {
				slid.pop()
				slid.push(...(endsWithPreceding ? [edit, joined] : [joined, edit]))
				changed = true
				position = advance(afterEdit, next)
				index += 2
				continue
			}
		}
		slid.push(edit)
		position = afterEdit
		index += 1
	}
	slid.push(...edits.slice(index))
	return { slid, changed }
}

interface Position {
	before: number
	after: number
}

const START: Position = { before: 0, after: 0 }

function advance(position: Position, edit: Edit): Position {
	return {
		before: position.before + (edit.kind === "insert" ? 0 : edit.length),
		after: position.after + (edit.kind === "delete" ? 0 : edit.length),
	}
}
