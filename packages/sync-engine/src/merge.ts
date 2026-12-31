import { diffLines } from "./lineDiff"

export type MergeResult =
	| { kind: "clean"; content: string }
	/** `keepingLocal` is the merge with the local side of every conflict instead of markers. */
	| { kind: "conflicts"; content: string; keepingLocal: string }

interface Hunk {
	start: number
	end: number
	lines: string[]
	side: "local" | "remote"
}

const LOCAL_MARKER = "<<<<<<< LOCAL\n"
const SEPARATOR_MARKER = "=======\n"
const REMOTE_MARKER = ">>>>>>> REMOTE\n"

function splitLines(text: string): string[] {
	const lines: string[] = []
	let start = 0
	let newline = text.indexOf("\n")
	while (newline >= 0) {
		lines.push(text.slice(start, newline + 1))
		start = newline + 1
		newline = text.indexOf("\n", start)
	}
	if (start < text.length) lines.push(text.slice(start))
	return lines
}

function createLineNumbering(): (lines: readonly string[]) => Uint32Array {
	const numbers = new Map<string, number>()
	return (lines) =>
		Uint32Array.from(lines, (line) => {
			const number = numbers.get(line) ?? numbers.size
			numbers.set(line, number)
			return number
		})
}

function diffHunks(
	ancestor: Uint32Array,
	changed: Uint32Array,
	lines: readonly string[],
	side: Hunk["side"],
): Hunk[] {
	const hunks: Hunk[] = []
	let position = 0
	let changedPosition = 0
	let current: Hunk | null = null
	for (const { kind, length } of diffLines(ancestor, changed)) {
		if (kind === "equal") {
			if (current) hunks.push(current)
			current = null
			position += length
			changedPosition += length
			continue
		}
		current ??= { start: position, end: position, lines: [], side }
		if (kind === "delete") {
			position += length
			current.end = position
		} else {
			const added = lines.slice(changedPosition, changedPosition + length)
			current.lines = current.lines.concat(added)
			changedPosition += length
		}
	}
	if (current) hunks.push(current)
	return hunks
}

function overlaps(hunk: Hunk, start: number, end: number): boolean {
	if (hunk.start < end && start < hunk.end) return true
	return hunk.start === hunk.end && start === end && hunk.start === start
}

function applyHunks(base: string[], start: number, end: number, hunks: Hunk[]): string {
	let position = start
	let text = ""
	for (const hunk of hunks) {
		text += base.slice(position, hunk.start).join("") + hunk.lines.join("")
		position = hunk.end
	}
	return text + base.slice(position, end).join("")
}

function withTrailingNewline(text: string): string {
	return text === "" || text.endsWith("\n") ? text : `${text}\n`
}

function appendLines(text: string, lines: string): string {
	return lines === "" ? text : withTrailingNewline(text) + lines
}

export function conflictMarkers(local: string, remote: string): string {
	return `${LOCAL_MARKER}${withTrailingNewline(local)}${SEPARATOR_MARKER}${withTrailingNewline(remote)}${REMOTE_MARKER}`
}

export function mergeMarkdown(ancestor: string, local: string, remote: string): MergeResult {
	if (local === remote || remote === ancestor) return { kind: "clean", content: local }
	if (local === ancestor) return { kind: "clean", content: remote }

	const base = splitLines(ancestor)
	const localLines = splitLines(local)
	const remoteLines = splitLines(remote)
	const numberLines = createLineNumbering()
	const baseNumbers = numberLines(base)
	const hunks = [
		...diffHunks(baseNumbers, numberLines(localLines), localLines, "local"),
		...diffHunks(baseNumbers, numberLines(remoteLines), remoteLines, "remote"),
	]
	hunks.sort((left, right) => left.start - right.start || left.end - right.end)

	let content = ""
	let keepingLocal = ""
	let position = 0
	let conflicted = false
	const append = (lines: string, localLines = lines) => {
		content = appendLines(content, lines)
		keepingLocal = appendLines(keepingLocal, localLines)
	}
	let index = 0
	while (index < hunks.length) {
		const first = hunks[index] as Hunk
		const group = [first]
		let end = first.end
		index += 1
		while (index < hunks.length && overlaps(hunks[index] as Hunk, first.start, end)) {
			const next = hunks[index] as Hunk
			group.push(next)
			end = Math.max(end, next.end)
			index += 1
		}

		append(base.slice(position, first.start).join(""))
		position = end
		const localHunks = group.filter((hunk) => hunk.side === "local")
		const remoteHunks = group.filter((hunk) => hunk.side === "remote")
		const localText = applyHunks(base, first.start, end, localHunks)
		const remoteText = applyHunks(base, first.start, end, remoteHunks)
		if (remoteHunks.length === 0 || localText === remoteText) {
			append(localText)
		} else if (localHunks.length === 0) {
			append(remoteText)
		} else {
			conflicted = true
			append(conflictMarkers(localText, remoteText), localText)
		}
	}
	append(base.slice(position).join(""))
	return conflicted ? { kind: "conflicts", content, keepingLocal } : { kind: "clean", content }
}

export type ConflictSide = "local" | "remote"

export function hasConflictMarkers(text: string): boolean {
	return splitLines(text).some((line) => withTrailingNewline(line) === LOCAL_MARKER)
}

/**
 * Keeps one side of every conflict and everything outside of them. Text whose last conflict never
 * ends comes back unchanged. Returns `null` when a side contains a line that looks like a marker,
 * such as the `=======` underline of a heading, because nobody can tell where that side ends.
 */
export function takeConflictSide(text: string, side: ConflictSide): string | null {
	let result = ""
	let section: "outside" | ConflictSide = "outside"
	for (const line of splitLines(text)) {
		const marker = withTrailingNewline(line)
		if (section === "outside" && marker === LOCAL_MARKER) section = "local"
		else if (section === "local" && marker === SEPARATOR_MARKER) section = "remote"
		else if (section === "remote" && marker === REMOTE_MARKER) section = "outside"
		else if (isMarker(marker) && (section !== "outside" || marker === REMOTE_MARKER)) return null
		else if (section === "outside" || section === side) result += line
	}
	return section === "outside" ? result : text
}

function isMarker(line: string): boolean {
	return line === LOCAL_MARKER || line === SEPARATOR_MARKER || line === REMOTE_MARKER
}

export function mergeJson(ancestor: string, local: string, remote: string): MergeResult {
	const merged = mergeJsonValues(parseJson(ancestor), parseJson(local), parseJson(remote))
	return { kind: "clean", content: `${JSON.stringify(merged, null, 2)}\n` }
}

const MAX_JSON_DEPTH = 127
const LONE_SURROGATE = /[\ud800-\udfff]/u

function parseJson(text: string): unknown {
	const value = JSON.parse(text.startsWith("\ufeff") ? text.slice(1) : text) as unknown
	if (!isPortableJson(value, MAX_JSON_DEPTH)) throw new SyntaxError("The JSON is not portable")
	return value
}

/**
 * Whether both clients can read the value and write it back unchanged. `JSON.parse` turns `1e999`
 * into `Infinity`, which `JSON.stringify` writes as `null`, and Rust has no lone surrogates and
 * limits the depth.
 */
function isPortableJson(value: unknown, depth: number): boolean {
	if (typeof value === "number") return Number.isFinite(value)
	if (typeof value === "string") return !LONE_SURROGATE.test(value)
	if (typeof value !== "object" || value === null) return true
	if (depth === 0) return false
	return Array.isArray(value)
		? value.every((item) => isPortableJson(item, depth - 1))
		: Object.entries(value).every(
				([key, item]) => !LONE_SURROGATE.test(key) && isPortableJson(item, depth - 1),
			)
}

/** `undefined` stands for a missing key, which JSON cannot hold as a value. */
function mergeJsonValues(ancestor: unknown, local: unknown, remote: unknown): unknown {
	if (jsonEqual(local, ancestor)) return remote
	if (jsonEqual(remote, ancestor)) return local

	if (isPlainObject(ancestor) && isPlainObject(local) && isPlainObject(remote)) {
		const keys = new Set([...Object.keys(ancestor), ...Object.keys(local), ...Object.keys(remote)])
		const members: [string, unknown][] = []
		for (const key of keys) {
			const value = mergeJsonValues(member(ancestor, key), member(local, key), member(remote, key))
			if (value !== undefined) members.push([key, value])
		}
		return Object.fromEntries(members)
	}

	return remote === undefined ? local : remote
}

function member(object: Record<string, unknown>, key: string): unknown {
	return Object.hasOwn(object, key) ? object[key] : undefined
}

function isPlainObject(value: unknown): value is Record<string, unknown> {
	return typeof value === "object" && value !== null && !Array.isArray(value)
}

function jsonEqual(left: unknown, right: unknown): boolean {
	if (left === right) return true
	if (Array.isArray(left) && Array.isArray(right)) {
		return (
			left.length === right.length && left.every((item, index) => jsonEqual(item, right[index]))
		)
	}
	if (!isPlainObject(left) || !isPlainObject(right)) return false
	const keys = Object.keys(left)
	return (
		keys.length === Object.keys(right).length &&
		keys.every((key) => Object.hasOwn(right, key) && jsonEqual(left[key], right[key]))
	)
}

export function isMarkdown(path: string): boolean {
	const lower = path.toLowerCase()
	return lower.endsWith(".md") || lower.endsWith(".markdown")
}

export function isJsonConfig(path: string): boolean {
	return path.startsWith(".pitaya/") && path.endsWith(".json")
}

export function isMergeableText(path: string): boolean {
	return isMarkdown(path) || isJsonConfig(path)
}
