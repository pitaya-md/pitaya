import { DOMException } from "../../dom/exception"
import { toBytes } from "../binary"
import { Blob, type File } from "../blob"

export type Key = number | string | Date | ArrayBuffer | Key[]

/** The first byte of a key. Their order is the order that IndexedDB gives the types. */
const Tag = { end: 0, number: 0x10, date: 0x20, string: 0x30, binary: 0x40, array: 0x50 } as const
const MAX_DEPTH = 256
/** Greater than any byte that a key starts with. */
const AFTER = 0xff

function invalid(message: string): DOMException {
	return new DOMException(message, "DataError")
}

/** Writes keys so that comparing the bytes compares the keys, and so that no key starts another. */
class KeyWriter {
	readonly bytes: number[] = []

	write(key: unknown, depth = 0): this {
		if (typeof key === "number") this.#number(Tag.number, key)
		else if (typeof key === "string") this.#string(key)
		else if (key instanceof Date) this.#number(Tag.date, key.getTime())
		else if (key instanceof ArrayBuffer || ArrayBuffer.isView(key)) this.#binary(toBytes(key))
		else if (Array.isArray(key) && depth < MAX_DEPTH) {
			this.bytes.push(Tag.array)
			for (let index = 0; index < key.length; index++) this.write(key[index], depth + 1)
			this.bytes.push(Tag.end)
		} else throw invalid("The value is not a valid key")
		return this
	}

	#number(tag: number, value: number): void {
		if (Number.isNaN(value)) throw invalid("NaN is not a valid key")
		const view = new DataView(new ArrayBuffer(8))
		view.setFloat64(0, value === 0 ? 0 : value)
		const isNegative = view.getUint8(0) >= 0x80
		this.bytes.push(tag)
		for (let index = 0; index < 8; index++) {
			const byte = view.getUint8(index)
			this.bytes.push(isNegative ? byte ^ 0xff : index === 0 ? byte | 0x80 : byte)
		}
	}

	/** Strings are ordered by code unit. Most take one byte for each. */
	#string(text: string): void {
		this.bytes.push(Tag.string)
		for (let index = 0; index < text.length; index++) {
			const unit = text.charCodeAt(index)
			if (unit < 0x7f) this.bytes.push(unit + 1)
			else if (unit < 0x407f) {
				const rest = unit - 0x7f
				this.bytes.push(0x80 | (rest >> 8), rest & 0xff)
			} else this.bytes.push(0xc0, unit >> 8, unit & 0xff)
		}
		this.bytes.push(Tag.end)
	}

	#binary(bytes: Uint8Array): void {
		this.bytes.push(Tag.binary)
		for (const byte of bytes) {
			if (byte < 2) this.bytes.push(1, byte + 1)
			else this.bytes.push(byte)
		}
		this.bytes.push(Tag.end)
	}
}

export function encodeKey(key: unknown): Uint8Array {
	return Uint8Array.from(new KeyWriter().write(key).bytes)
}

/** Reads the key at `start`, and tells where the next one starts. */
export function decodeKey(bytes: Uint8Array, start: number): [key: Key, end: number] {
	let at = start
	const next = () => bytes[at++] as number
	const tag = next()
	switch (tag) {
		case Tag.number:
		case Tag.date: {
			const view = new DataView(new ArrayBuffer(8))
			const isNegative = (bytes[at] as number) < 0x80
			for (let index = 0; index < 8; index++) {
				const byte = next()
				view.setUint8(index, isNegative ? byte ^ 0xff : index === 0 ? byte & 0x7f : byte)
			}
			const value = view.getFloat64(0)
			return [tag === Tag.date ? new Date(value) : value, at]
		}
		case Tag.string: {
			const units: number[] = []
			for (let byte = next(); byte !== Tag.end; byte = next()) {
				if (byte < 0x80) units.push(byte - 1)
				else if (byte < 0xc0) units.push((((byte & 0x3f) << 8) | next()) + 0x7f)
				else units.push((next() << 8) | next())
			}
			let text = ""
			for (let index = 0; index < units.length; index += 4096) {
				text += String.fromCharCode(...units.slice(index, index + 4096))
			}
			return [text, at]
		}
		case Tag.binary: {
			const content: number[] = []
			for (let byte = next(); byte !== Tag.end; byte = next()) {
				content.push(byte === 1 ? next() - 1 : byte)
			}
			return [Uint8Array.from(content).buffer, at]
		}
		default: {
			const items: Key[] = []
			while (bytes[at] !== Tag.end) {
				const [item, end] = decodeKey(bytes, at)
				items.push(item)
				at = end
			}
			return [items, at + 1]
		}
	}
}

export function concat(...parts: Uint8Array[]): Uint8Array {
	const result = new Uint8Array(parts.reduce((length, part) => length + part.length, 0))
	let offset = 0
	for (const part of parts) {
		result.set(part, offset)
		offset += part.length
	}
	return result
}

/** The first position after everything that starts with `bytes` and then has a key. */
export function after(bytes: Uint8Array): Uint8Array {
	return concat(bytes, Uint8Array.of(AFTER))
}

export function compareBytes(left: Uint8Array, right: Uint8Array): number {
	const length = Math.min(left.length, right.length)
	for (let index = 0; index < length; index++) {
		const difference = (left[index] as number) - (right[index] as number)
		if (difference !== 0) return difference
	}
	return left.length - right.length
}

export function compareKeys(left: unknown, right: unknown): -1 | 0 | 1 {
	return Math.sign(compareBytes(encodeKey(left), encodeKey(right))) as -1 | 0 | 1
}

/** A copy that later changes to the value do not reach. */
export function copyKey(key: unknown): Key {
	return decodeKey(encodeKey(key), 0)[0]
}

export class IDBKeyRange {
	private constructor(
		readonly lower: Key | undefined,
		readonly upper: Key | undefined,
		readonly lowerOpen: boolean,
		readonly upperOpen: boolean,
	) {}

	static only(key: unknown): IDBKeyRange {
		const copy = copyKey(key)
		return new IDBKeyRange(copy, copy, false, false)
	}

	static lowerBound(key: unknown, open = false): IDBKeyRange {
		return new IDBKeyRange(copyKey(key), undefined, Boolean(open), true)
	}

	static upperBound(key: unknown, open = false): IDBKeyRange {
		return new IDBKeyRange(undefined, copyKey(key), true, Boolean(open))
	}

	static bound(lower: unknown, upper: unknown, lowerOpen = false, upperOpen = false): IDBKeyRange {
		const order = compareKeys(lower, upper)
		if (order > 0 || (order === 0 && (lowerOpen || upperOpen))) {
			throw invalid("The range is empty")
		}
		return new IDBKeyRange(copyKey(lower), copyKey(upper), Boolean(lowerOpen), Boolean(upperOpen))
	}

	includes(key: unknown): boolean {
		const { from, to } = bounds(this, new Uint8Array())
		const bytes = encodeKey(key)
		return compareBytes(bytes, from) >= 0 && compareBytes(bytes, to) < 0
	}
}

export interface Bounds {
	from: Uint8Array
	/** Not in the range itself. */
	to: Uint8Array
}

/** The entries under `prefix` that a key, a range or nothing asks for. */
export function bounds(query: unknown, prefix: Uint8Array): Bounds {
	if (query === undefined || query === null) return { from: prefix, to: after(prefix) }
	if (!(query instanceof IDBKeyRange)) {
		const from = concat(prefix, encodeKey(query))
		return { from, to: after(from) }
	}
	const { lower, upper, lowerOpen, upperOpen } = query
	const low = lower === undefined ? null : concat(prefix, encodeKey(lower))
	const high = upper === undefined ? null : concat(prefix, encodeKey(upper))
	return {
		from: low ? (lowerOpen ? after(low) : low) : prefix,
		to: high ? (upperOpen ? high : after(high)) : after(prefix),
	}
}

export type KeyPath = string | string[] | null

const identifier = /^[\p{ID_Start}$_][\p{ID_Continue}$\u200c\u200d]*$/u

export function readKeyPath(path: unknown): KeyPath {
	if (path === null || path === undefined) return null
	const paths = Array.isArray(path) ? path.map(String) : [`${path}`]
	const isValid = (it: string) => it === "" || it.split(".").every((name) => identifier.test(name))
	if (paths.length === 0 || !paths.every(isValid)) {
		throw new DOMException(`"${path}" is not a valid key path`, "SyntaxError")
	}
	return Array.isArray(path) ? paths : (paths[0] as string)
}

/** `undefined` when the value has nothing there. */
export function valueAt(value: unknown, path: string | string[]): unknown {
	if (Array.isArray(path)) {
		const values = path.map((part) => valueAt(value, part))
		return values.includes(undefined) ? undefined : values
	}
	if (path === "") return value
	let current = value
	for (const name of path.split(".")) {
		if (typeof current === "string" || Array.isArray(current)) {
			if (name !== "length") return undefined
			current = current.length
		} else if (current instanceof Blob && ["size", "type", "name", "lastModified"].includes(name)) {
			current = name in current ? (current as File)[name as keyof File] : undefined
		} else if (typeof current === "object" && current && Object.hasOwn(current, name)) {
			current = (current as Record<string, unknown>)[name]
		} else return undefined
	}
	return current
}

/** Puts a generated key into a value. The value has no other place for it when this throws. */
export function setAt(value: unknown, path: string, key: Key): void {
	const names = path.split(".")
	const last = names.pop() as string
	let current = value
	for (const name of names) {
		if (typeof current !== "object" || current === null) throw invalid("The key has no place")
		const members = current as Record<string, unknown>
		if (!Object.hasOwn(members, name)) members[name] = {}
		current = members[name]
	}
	if (typeof current !== "object" || current === null) throw invalid("The key has no place")
	;(current as Record<string, unknown>)[last] = key
}

/** The encoded keys that an index has for a value. Values without a valid key are not in it. */
export function indexKeys(value: unknown, path: KeyPath, multiEntry: boolean): Uint8Array[] {
	const found = valueAt(value, path ?? "")
	const items = multiEntry && Array.isArray(found) ? found : [found]
	const keys = new Map<string, Uint8Array>()
	for (const item of items) {
		try {
			const key = encodeKey(item)
			keys.set(key.join(), key)
		} catch (error) {
			if (!(error instanceof DOMException)) throw error
		}
	}
	return [...keys.values()]
}
