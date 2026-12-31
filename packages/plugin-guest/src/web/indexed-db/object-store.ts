import { DOMException } from "../../dom/exception"
import { deserialize, serialize } from "../clone"
import { type CursorDirection, createCursor, type IDBCursor } from "./cursor"
import {
	after,
	bounds,
	concat,
	copyKey,
	decodeKey,
	encodeKey,
	IDBKeyRange,
	indexKeys,
	type Key,
	type KeyPath,
	readKeyPath,
	setAt,
	valueAt,
} from "./keys"
import { type IndexSchema, places, readJson, type StoreSchema, writeJson } from "./schema"
import { DOMStringList, type IDBRequest, type IDBTransaction } from "./transaction"

const MAX_GENERATED = 2 ** 53
const POPULATE_BATCH = 500

/** Checks a query now, because the request for it runs later. */
function checkQuery(query: unknown, isRequired = false): unknown {
	if (query instanceof IDBKeyRange) return query
	if (query === undefined || query === null) {
		if (isRequired) throw new DOMException("A key or a range is needed", "DataError")
		return null
	}
	return copyKey(query)
}

const limitOf = (count: number | undefined) => (count ? { limit: Math.trunc(count) } : {})

export class IDBObjectStore {
	readonly $prefix: Uint8Array
	readonly $records: Uint8Array
	readonly #indexes = new Map<string, IDBIndex>()

	constructor(
		readonly transaction: IDBTransaction,
		readonly name: string,
		readonly $schema: StoreSchema,
	) {
		this.$prefix = places.store(transaction.db.name, $schema)
		this.$records = places.records(this.$prefix)
	}

	get keyPath(): KeyPath {
		return this.$schema.keyPath
	}

	get autoIncrement(): boolean {
		return this.$schema.autoIncrement
	}

	get indexNames(): DOMStringList {
		return DOMStringList.$of(Object.keys(this.$schema.indexes))
	}

	put(value: unknown, key?: unknown): IDBRequest<Key> {
		return this.#store(value, key, false)
	}

	add(value: unknown, key?: unknown): IDBRequest<Key> {
		return this.#store(value, key, true)
	}

	delete(query: unknown): IDBRequest<undefined> {
		this.transaction.$checkWritable()
		const checked = checkQuery(query, true)
		return this.transaction.$request(this, () => this.$deleteRange(checked))
	}

	clear(): IDBRequest<undefined> {
		this.transaction.$checkWritable()
		return this.transaction.$request(this, async () => {
			this.transaction.$writes++
			await this.transaction.$store.run((batch) => {
				batch.deleteRange(bounds(null, this.$records))
				for (const index of Object.values(this.$schema.indexes)) {
					batch.deleteRange(bounds(null, places.index(this.$prefix, index)))
				}
			})
			return undefined
		})
	}

	get(query: unknown): IDBRequest {
		const range = bounds(checkQuery(query, true), this.$records)
		return this.transaction.$request(this, async () => {
			const found = await this.transaction.$store.run((batch) => batch.scan(range, { limit: 1 }))
			const [entry] = found.entries
			return entry && deserialize(entry.value)
		})
	}

	getKey(query: unknown): IDBRequest {
		const range = bounds(checkQuery(query, true), this.$records)
		return this.transaction.$request(this, async () => (await this.#keys(range, 1))[0])
	}

	getAll(query?: unknown, count?: number): IDBRequest<unknown[]> {
		const range = bounds(checkQuery(query), this.$records)
		return this.transaction.$request(this, async () => {
			const { entries } = await this.transaction.$store.run((batch) =>
				batch.scan(range, limitOf(count)),
			)
			return entries.map((entry) => deserialize(entry.value))
		})
	}

	getAllKeys(query?: unknown, count?: number): IDBRequest<Key[]> {
		const range = bounds(checkQuery(query), this.$records)
		return this.transaction.$request(this, () => this.#keys(range, count))
	}

	count(query?: unknown): IDBRequest<number> {
		const range = bounds(checkQuery(query), this.$records)
		return this.transaction.$request(
			this,
			async () => (await this.transaction.$store.run((batch) => batch.count(range))).count,
		)
	}

	openCursor(query?: unknown, direction?: CursorDirection): IDBRequest<IDBCursor | null> {
		return createCursor(this, bounds(checkQuery(query), this.$records), direction, true)
	}

	openKeyCursor(query?: unknown, direction?: CursorDirection): IDBRequest<IDBCursor | null> {
		return createCursor(this, bounds(checkQuery(query), this.$records), direction, false)
	}

	index(name: string): IDBIndex {
		const known = this.#indexes.get(`${name}`)
		if (known) return known
		const schema = Object.hasOwn(this.$schema.indexes, name) && this.$schema.indexes[name]
		if (!schema) throw new DOMException(`There is no index "${name}"`, "NotFoundError")
		const index = new IDBIndex(this, `${name}`, schema)
		this.#indexes.set(index.name, index)
		return index
	}

	createIndex(
		name: string,
		path: unknown,
		options: { unique?: boolean; multiEntry?: boolean } = {},
	): IDBIndex {
		this.#checkUpgrade()
		if (Object.hasOwn(this.$schema.indexes, name)) {
			throw new DOMException(`There already is an index "${name}"`, "ConstraintError")
		}
		const keyPath = readKeyPath(path ?? "undefined") as IndexSchema["keyPath"]
		const { unique = false, multiEntry = false } = options ?? {}
		if (multiEntry && Array.isArray(keyPath)) {
			throw new DOMException("Only one path can have several entries", "InvalidAccessError")
		}
		const schema = {
			id: this.transaction.db.$schema.nextId++,
			keyPath,
			unique: Boolean(unique),
			multiEntry: Boolean(multiEntry),
		}
		this.$schema.indexes[name] = schema
		this.transaction.$saveSchema()
		this.transaction.$enqueue(() => this.#populate(name, schema))
		return this.index(name)
	}

	deleteIndex(name: string): void {
		this.#checkUpgrade()
		const schema = Object.hasOwn(this.$schema.indexes, name) && this.$schema.indexes[name]
		if (!schema) throw new DOMException(`There is no index "${name}"`, "NotFoundError")
		delete this.$schema.indexes[name]
		this.#indexes.delete(name)
		this.transaction.$saveSchema()
		const range = bounds(null, places.index(this.$prefix, schema))
		this.transaction.$enqueue(() =>
			this.transaction.$store.run((batch) => batch.deleteRange(range)),
		)
	}

	#checkUpgrade(): void {
		if (this.transaction.mode !== "versionchange") {
			throw new DOMException("Indexes only change in an upgrade", "InvalidStateError")
		}
		this.transaction.$checkActive()
	}

	async #keys(range: { from: Uint8Array; to: Uint8Array }, count?: number): Promise<Key[]> {
		const { entries } = await this.transaction.$store.run((batch) =>
			batch.scan(range, { ...limitOf(count), values: false }),
		)
		return entries.map((entry) => decodeKey(entry.key, this.$records.length)[0])
	}

	#store(value: unknown, key: unknown, isNew: boolean): IDBRequest<Key> {
		this.transaction.$checkWritable()
		const { keyPath, autoIncrement, indexes } = this.$schema
		if (keyPath !== null && key !== undefined) {
			throw new DOMException("The store takes keys from its values", "DataError")
		}
		const needsClone = keyPath !== null || Object.keys(indexes).length > 0
		const data = serialize(value)
		const clone = needsClone ? deserialize(data) : undefined
		const given = keyPath === null ? key : valueAt(clone, keyPath)
		if (given === undefined && !autoIncrement) {
			throw new DOMException("The value has no key", "DataError")
		}
		if (given === undefined && typeof keyPath === "string") {
			setAt(deserialize(data), keyPath, 0)
		}
		const known = given === undefined ? undefined : copyKey(given)
		return this.transaction.$request(this, () => this.$write(data, clone, known, isNew))
	}

	async $write(
		data: ArrayBuffer,
		clone: unknown,
		given: Key | undefined,
		isNew: boolean,
	): Promise<Key> {
		const { keyPath, autoIncrement } = this.$schema
		const { $store } = this.transaction
		let key = given
		let bytes = new Uint8Array(data)
		const generated = places.generator(this.$prefix)
		if (autoIncrement && (key === undefined || typeof key === "number")) {
			const found = await $store.run((batch) => batch.get(generated))
			const next = found.value ? readJson<number>(found.value) : 1
			if (key === undefined) {
				if (next > MAX_GENERATED) {
					throw new DOMException("The store has no more keys", "ConstraintError")
				}
				key = next
				if (typeof keyPath === "string") {
					setAt(clone, keyPath, key)
					bytes = new Uint8Array(serialize(clone))
				}
			}
			const used = Math.min(Math.floor(key as number), MAX_GENERATED)
			if (used >= next) await $store.run((batch) => batch.put(generated, writeJson(used + 1)))
		}
		const recordKey = concat(this.$records, encodeKey(key))
		const indexes = Object.entries(this.$schema.indexes).map(([name, schema]) => ({
			name,
			schema,
			prefix: places.index(this.$prefix, schema),
			keys: indexKeys(clone, schema.keyPath, schema.multiEntry),
		}))
		const primary = recordKey.subarray(this.$records.length)
		const replaced =
			isNew || indexes.length > 0
				? await $store.run((batch) => ({
						old: batch.get(recordKey),
						taken: indexes
							.filter(({ schema }) => schema.unique)
							.flatMap(({ name, prefix, keys }) =>
								keys.map((indexKey) => {
									const from = concat(prefix, indexKey)
									const range = { from, to: after(from) }
									return { name, from, found: batch.scan(range, { limit: 2, values: false }) }
								}),
							),
					}))
				: null
		if (isNew && replaced?.old.value) {
			throw new DOMException("There already is a value with this key", "ConstraintError")
		}
		for (const { name, from, found } of replaced?.taken ?? []) {
			const own = concat(from, primary).join()
			if (found.entries.some((entry) => entry.key.join() !== own)) {
				throw new DOMException(`The index "${name}" already has this key`, "ConstraintError")
			}
		}
		this.transaction.$writes++
		await $store.run((batch) => {
			if (replaced?.old.value) this.#dropFromIndexes(batch, replaced.old.value, primary)
			batch.put(recordKey, bytes)
			for (const { prefix, keys } of indexes) {
				for (const indexKey of keys) batch.put(concat(prefix, indexKey, primary), new Uint8Array())
			}
		})
		return key as Key
	}

	async $deleteRange(query: unknown): Promise<undefined> {
		const range = bounds(query, this.$records)
		const { $store } = this.transaction
		this.transaction.$writes++
		const old =
			Object.keys(this.$schema.indexes).length > 0
				? (await $store.run((batch) => batch.scan(range))).entries
				: []
		await $store.run((batch) => {
			for (const { key, value } of old) {
				this.#dropFromIndexes(batch, value, key.subarray(this.$records.length))
			}
			batch.deleteRange(range)
		})
		return undefined
	}

	#dropFromIndexes(
		batch: { delete(key: Uint8Array): void },
		value: ArrayBuffer,
		primary: Uint8Array,
	): void {
		const old = deserialize(value)
		for (const schema of Object.values(this.$schema.indexes)) {
			const prefix = places.index(this.$prefix, schema)
			for (const key of indexKeys(old, schema.keyPath, schema.multiEntry)) {
				batch.delete(concat(prefix, key, primary))
			}
		}
	}

	async #populate(name: string, schema: IndexSchema): Promise<void> {
		const prefix = places.index(this.$prefix, schema)
		const { $store } = this.transaction
		const seen = new Set<string>()
		let range = bounds(null, this.$records)
		for (;;) {
			const { entries } = await $store.run((batch) => batch.scan(range, { limit: POPULATE_BATCH }))
			const last = entries.at(-1)
			if (!last) return
			await $store.run((batch) => {
				for (const { key: recordKey, value } of entries) {
					const primary = recordKey.subarray(this.$records.length)
					for (const key of indexKeys(deserialize(value), schema.keyPath, schema.multiEntry)) {
						if (schema.unique && seen.size === seen.add(key.join()).size) {
							throw new DOMException(`Two values have one key in "${name}"`, "ConstraintError")
						}
						batch.put(concat(prefix, key, primary), new Uint8Array())
					}
				}
			})
			range = { from: after(last.key), to: range.to }
		}
	}
}

export class IDBIndex {
	readonly $prefix: Uint8Array

	constructor(
		readonly objectStore: IDBObjectStore,
		readonly name: string,
		readonly $schema: IndexSchema,
	) {
		this.$prefix = places.index(objectStore.$prefix, $schema)
	}

	get keyPath(): IndexSchema["keyPath"] {
		return this.$schema.keyPath
	}

	get unique(): boolean {
		return this.$schema.unique
	}

	get multiEntry(): boolean {
		return this.$schema.multiEntry
	}

	get(query: unknown): IDBRequest {
		const checked = checkQuery(query, true)
		return this.#request(async () => (await this.#values(checked, 1))[0])
	}

	getKey(query: unknown): IDBRequest {
		const checked = checkQuery(query, true)
		return this.#request(async () => (await this.#keys(checked, 1))[0])
	}

	getAll(query?: unknown, count?: number): IDBRequest<unknown[]> {
		const checked = checkQuery(query)
		return this.#request(() => this.#values(checked, count))
	}

	getAllKeys(query?: unknown, count?: number): IDBRequest<Key[]> {
		const checked = checkQuery(query)
		return this.#request(() => this.#keys(checked, count))
	}

	count(query?: unknown): IDBRequest<number> {
		const range = bounds(checkQuery(query), this.$prefix)
		const { $store } = this.objectStore.transaction
		return this.#request(async () => (await $store.run((batch) => batch.count(range))).count)
	}

	openCursor(query?: unknown, direction?: CursorDirection): IDBRequest<IDBCursor | null> {
		return createCursor(this, bounds(checkQuery(query), this.$prefix), direction, true)
	}

	openKeyCursor(query?: unknown, direction?: CursorDirection): IDBRequest<IDBCursor | null> {
		return createCursor(this, bounds(checkQuery(query), this.$prefix), direction, false)
	}

	#request<Result>(run: () => Promise<Result>): IDBRequest<Result> {
		return this.objectStore.transaction.$request(this, run)
	}

	/** The encoded keys of the records that the index has for a query. */
	async #primaries(query: unknown, count?: number): Promise<Uint8Array[]> {
		const range = bounds(query, this.$prefix)
		const { entries } = await this.objectStore.transaction.$store.run((batch) =>
			batch.scan(range, { ...limitOf(count), values: false }),
		)
		return entries.map(({ key }) => key.subarray(decodeKey(key, this.$prefix.length)[1]))
	}

	async #keys(query: unknown, count?: number): Promise<Key[]> {
		return (await this.#primaries(query, count)).map((primary) => decodeKey(primary, 0)[0])
	}

	async #values(query: unknown, count?: number): Promise<unknown[]> {
		const primaries = await this.#primaries(query, count)
		const { $records, transaction } = this.objectStore
		const found = await transaction.$store.run((batch) =>
			primaries.map((primary) => batch.get(concat($records, primary))),
		)
		return found.map(({ value }) => (value ? deserialize(value) : undefined))
	}
}
