import type { EditorEdit } from "../host"

export type Change = EditorEdit["changes"][number]

/** Moves an offset through changes that are sorted and do not overlap. */
export function mapOffset(offset: number, changes: Change[]): number {
	let shift = 0
	for (const { from, to, insert } of changes) {
		if (to <= offset) shift += insert.length - (to - from)
		else if (from < offset) return from + shift + insert.length
		else break
	}
	return offset + shift
}

/** The smallest edit that makes one text of another. */
export function difference(before: string, after: string): Change {
	const most = Math.min(before.length, after.length)
	let from = 0
	while (from < most && before[from] === after[from]) from++
	let end = 0
	while (end < most - from && before.at(-1 - end) === after.at(-1 - end)) end++
	return { from, to: before.length - end, insert: after.slice(from, after.length - end) }
}
