import { DOMException } from "../../dom/exception"
import { deserialize, serialize } from "../clone"
import {
	after,
	type Bounds,
	compareBytes,
	compareKeys,
	concat,
	decodeKey,
	encodeKey,
	type Key,
	valueAt,
} from "./keys"
import type { IDBIndex, IDBObjectStore } from "./object-store"
import type { IDBRequest } from "./transaction"

export type CursorDirection = "next" | "nextunique" | "prev" | "prevunique"

const directions = new Set<string>(["next", "nextunique", "prev", "prevunique"])
const READ_AHEAD = 64

interface Position {
	/** The whole key of the entry in the plugin's store. */
	at: Uint8Array
	key: Key
	primary: Uint8Array
	value: ArrayBuffer | null
}

export class IDBCursor {
	readonly #withValues: boolean
	readonly #store: IDBObjectStore
	readonly #prefix: Uint8Array
	readonly #isIndex: boolean
	#range: Bounds
	#ahead: Position[] = []
	#aheadWrites = 0
	#current: Position | null = null
	#isWaiting = false

	constructor(
		readonly source: IDBObjectStore | IDBIndex,
		range: Bounds,
		readonly direction: CursorDirection,
		withValues: boolean,
		readonly request: IDBRequest<IDBCursor | null>,
	) {
		this.#range = range
		this.#withValues = withValues
		this.#isIndex = "objectStore" in source
		this.#store = "objectStore" in source ? source.objectStore : source
		this.#prefix = "objectStore" in source ? source.$prefix : source.$records
	}

	get key(): Key | undefined {
		return this.#current?.key
	}

	get primaryKey(): Key | undefined {
		return this.#current ? decodeKey(this.#current.primary, 0)[0] : undefined
	}

	get $value(): unknown {
		return this.#current?.value ? deserialize(this.#current.value) : undefined
	}

	continue(key?: unknown): void {
		this.#checkPosition()
		if (key !== undefined) {
			const order = compareKeys(key, this.key)
			if (this.#isBackward ? order >= 0 : order <= 0) {
				throw new DOMException("The key is not after the cursor", "DataError")
			}
			this.#skipTo(concat(this.#prefix, encodeKey(key)))
		}
		this.#move(1)
	}

	continuePrimaryKey(key: unknown, primary: unknown): void {
		this.#checkPosition()
		if (!this.#isIndex || this.direction.endsWith("unique")) {
			throw new DOMException("The cursor has no primary keys of its own", "InvalidAccessError")
		}
		this.#skipTo(concat(this.#prefix, encodeKey(key), encodeKey(primary)))
		this.#move(1)
	}

	advance(count: number): void {
		this.#checkPosition()
		if (!(count >= 1)) throw new TypeError("A cursor advances by one or more")
		this.#move(Math.trunc(count))
	}

	update(value: unknown): IDBRequest<Key> {
		const { transaction, $schema } = this.#store
		transaction.$checkWritable()
		this.#checkValue()
		const key = this.primaryKey as Key
		const data = serialize(value)
		const clone = deserialize(data)
		if ($schema.keyPath !== null) {
			const found = valueAt(clone, $schema.keyPath)
			if (found === undefined || compareKeys(found, key) !== 0) {
				throw new DOMException("The value has another key", "DataError")
			}
		}
		return transaction.$request(this, () => this.#store.$write(data, clone, key, false))
	}

	delete(): IDBRequest<undefined> {
		this.#store.transaction.$checkWritable()
		this.#checkValue()
		const key = this.primaryKey
		return this.#store.transaction.$request(this, () => this.#store.$deleteRange(key))
	}

	get #isBackward(): boolean {
		return this.direction.startsWith("prev")
	}

	#checkPosition(): void {
		this.#store.transaction.$checkActive()
		if (this.#isWaiting || !this.#current) {
			throw new DOMException("The cursor is not on a value", "InvalidStateError")
		}
	}

	#checkValue(): void {
		this.#checkPosition()
		if (!this.#withValues) {
			throw new DOMException("The cursor only has keys", "InvalidStateError")
		}
	}

	#skipTo(target: Uint8Array): void {
		this.#ahead = []
		const { from, to } = this.#range
		if (this.#isBackward) {
			const end = after(target)
			if (compareBytes(end, to) < 0) this.#range = { from, to: end }
		} else if (compareBytes(target, from) > 0) this.#range = { from: target, to }
	}

	#move(count: number): void {
		this.#isWaiting = true
		this.#store.transaction.$request(this.source, () => this.$advance(count), this.request)
	}

	async $advance(count: number): Promise<IDBCursor | null> {
		let position: Position | null = null
		for (let step = 0; step < count; step++) {
			position = await this.#next()
			if (!position) break
		}
		this.#current = position
		this.#isWaiting = false
		return position ? this : null
	}

	async #next(): Promise<Position | null> {
		const { transaction } = this.#store
		if (this.#aheadWrites !== transaction.$writes) this.#ahead = []
		if (this.#ahead.length === 0) {
			this.#ahead = await this.#read(this.#range, this.#isBackward, READ_AHEAD)
			this.#aheadWrites = transaction.$writes
		}
		let position = this.#ahead.shift() ?? null
		if (!position) return null
		if (this.direction.endsWith("unique") && this.#isIndex) {
			const group = concat(this.#prefix, encodeKey(position.key))
			if (this.direction === "prevunique") {
				const [first] = await this.#read({ from: group, to: after(group) }, false, 1)
				position = first ?? position
			}
			const { from, to } = this.#range
			this.#range = this.#isBackward ? { from, to: group } : { from: after(group), to }
			this.#ahead = []
			return position
		}
		const { from, to } = this.#range
		this.#range = this.#isBackward ? { from, to: position.at } : { from: after(position.at), to }
		return position
	}

	async #read(range: Bounds, reverse: boolean, limit: number): Promise<Position[]> {
		const { $store } = this.#store.transaction
		const values = this.#withValues && !this.#isIndex
		const { entries } = await $store.run((batch) => batch.scan(range, { reverse, limit, values }))
		const positions = entries.map(({ key: at, value }): Position => {
			const [key, end] = decodeKey(at, this.#prefix.length)
			const primary = this.#isIndex ? at.subarray(end) : at.subarray(this.#prefix.length)
			return { at, key, primary, value: values ? value : null }
		})
		if (this.#withValues && this.#isIndex) {
			const found = await $store.run((batch) =>
				positions.map(({ primary }) => batch.get(concat(this.#store.$records, primary))),
			)
			positions.forEach((position, index) => {
				position.value = found[index]?.value ?? null
			})
		}
		return positions
	}
}

export class IDBCursorWithValue extends IDBCursor {
	#read: { of: unknown; value: unknown } | null = null

	/** The same object until the cursor moves, so that a change to it can be passed to `update`. */
	get value(): unknown {
		const of = this.primaryKey
		if (!this.#read || compareKeys(this.#read.of ?? 0, of ?? 0) !== 0) {
			this.#read = { of, value: this.$value }
		}
		return this.#read.value
	}

	override async $advance(count: number): Promise<IDBCursor | null> {
		this.#read = null
		return super.$advance(count)
	}
}

export function createCursor(
	source: IDBObjectStore | IDBIndex,
	range: Bounds,
	direction: CursorDirection = "next",
	withValues: boolean,
): IDBRequest<IDBCursor | null> {
	if (!directions.has(direction)) {
		throw new TypeError(`"${direction}" is not a direction of a cursor`)
	}
	const { transaction } = "objectStore" in source ? source.objectStore : source
	let cursor: IDBCursor | null = null
	const request = transaction.$request(source, async () => (await cursor?.$advance(1)) ?? null)
	const Cursor = withValues ? IDBCursorWithValue : IDBCursor
	cursor = new Cursor(source, range, direction, withValues, request)
	return request
}
