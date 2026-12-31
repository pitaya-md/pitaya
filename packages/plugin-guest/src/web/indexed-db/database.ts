import type { HostClient } from "../../client"
import { defineEventHandlers, Event, EventTarget } from "../../dom/events"
import { DOMException } from "../../dom/exception"
import { bounds, compareKeys, decodeKey, readKeyPath } from "./keys"
import type { IDBObjectStore } from "./object-store"
import { type DatabaseSchema, places, readJson, type StoreSchema } from "./schema"
import { StoreTransaction } from "./store"
import {
	DOMStringList,
	IDBOpenDBRequest,
	IDBTransaction,
	type NextTurn,
	type TransactionMode,
} from "./transaction"

export class IDBVersionChangeEvent extends Event {
	readonly oldVersion: number
	readonly newVersion: number | null

	constructor(type: string, init: { oldVersion?: number; newVersion?: number | null } = {}) {
		super(type)
		this.oldVersion = init.oldVersion ?? 0
		this.newVersion = init.newVersion ?? null
	}
}

const copy = (schema: DatabaseSchema) => JSON.parse(JSON.stringify(schema)) as DatabaseSchema

/** One connection. Connections of a runtime to the same database know of each other. */
export class IDBDatabase extends EventTarget {
	$schema: DatabaseSchema
	readonly $closed: Promise<void>
	readonly #client: HostClient
	readonly #nextTurn: NextTurn
	readonly #transactions = new Set<IDBTransaction>()
	#upgrade: { transaction: IDBTransaction; before: DatabaseSchema } | null = null
	#isClosing = false
	#resolveClosed: () => void = () => {}

	constructor(
		client: HostClient,
		readonly name: string,
		schema: DatabaseSchema,
		nextTurn: NextTurn,
	) {
		super()
		this.#client = client
		this.#nextTurn = nextTurn
		this.$schema = schema
		this.$closed = new Promise((resolve) => {
			this.#resolveClosed = resolve
		})
	}

	get version(): number {
		return this.$schema.version
	}

	get objectStoreNames(): DOMStringList {
		return DOMStringList.$of(Object.keys(this.$schema.stores))
	}

	get $isClosing(): boolean {
		return this.#isClosing
	}

	createObjectStore(
		name: string,
		options: { keyPath?: unknown; autoIncrement?: boolean } = {},
	): IDBObjectStore {
		const transaction = this.#upgrading()
		const keyPath = readKeyPath(options?.keyPath)
		const autoIncrement = Boolean(options?.autoIncrement)
		if (Object.hasOwn(this.$schema.stores, name)) {
			throw new DOMException(`There already is a store "${name}"`, "ConstraintError")
		}
		if (autoIncrement && (keyPath === "" || Array.isArray(keyPath))) {
			throw new DOMException("Generated keys need one place", "InvalidAccessError")
		}
		const schema: StoreSchema = {
			id: this.$schema.nextId++,
			keyPath,
			autoIncrement,
			indexes: {},
		}
		this.$schema.stores[name] = schema
		transaction.$saveSchema()
		return transaction.$open(`${name}`, schema)
	}

	deleteObjectStore(name: string): void {
		const transaction = this.#upgrading()
		const schema = Object.hasOwn(this.$schema.stores, name) && this.$schema.stores[name]
		if (!schema) throw new DOMException(`There is no store "${name}"`, "NotFoundError")
		delete this.$schema.stores[name]
		transaction.$forget(name)
		transaction.$saveSchema()
		const range = bounds(null, places.store(this.name, schema))
		transaction.$enqueue(() => transaction.$store.run((batch) => batch.deleteRange(range)))
	}

	transaction(
		names: string | Iterable<string>,
		mode: TransactionMode = "readonly",
	): IDBTransaction {
		if (this.#isClosing || this.#upgrade) {
			throw new DOMException("The connection cannot start a transaction", "InvalidStateError")
		}
		if (mode !== "readonly" && mode !== "readwrite") {
			throw new TypeError(`"${mode}" is not a mode of a transaction`)
		}
		const scope = new Set(typeof names === "string" ? [names] : [...names].map(String))
		for (const name of scope) {
			if (!Object.hasOwn(this.$schema.stores, name)) {
				throw new DOMException(`There is no store "${name}"`, "NotFoundError")
			}
		}
		if (scope.size === 0) {
			throw new DOMException("A transaction needs a store", "InvalidAccessError")
		}
		const store = new StoreTransaction(this.#client, mode === "readwrite")
		return this.#start(new IDBTransaction(this, scope, mode, store, this.#nextTurn))
	}

	close(): void {
		this.#isClosing = true
		this.#checkClosed()
	}

	/** Runs the listeners of `upgradeneeded` in a transaction that can change the stores. */
	async $upgrade(
		version: number,
		store: StoreTransaction,
		announce: (transaction: IDBTransaction) => void,
	): Promise<Error | null> {
		const before = copy(this.$schema)
		const transaction = new IDBTransaction(this, [], "versionchange", store, this.#nextTurn)
		this.#upgrade = { transaction, before }
		this.$schema.version = version
		transaction.$saveSchema()
		announce(transaction)
		let error: Error | null = null
		transaction.addEventListener("abort", () => {
			error = transaction.error ?? new DOMException("The upgrade was aborted", "AbortError")
		})
		this.#start(transaction)
		await transaction.$done
		this.#upgrade = null
		return error
	}

	$restore(transaction: IDBTransaction): void {
		if (this.#upgrade?.transaction === transaction) {
			this.$schema = this.#upgrade.before
			this.close()
		}
	}

	#upgrading(): IDBTransaction {
		if (!this.#upgrade) {
			throw new DOMException("Stores only change in an upgrade", "InvalidStateError")
		}
		this.#upgrade.transaction.$checkActive()
		return this.#upgrade.transaction
	}

	#start(transaction: IDBTransaction): IDBTransaction {
		this.#transactions.add(transaction)
		transaction.$done.then(() => {
			this.#transactions.delete(transaction)
			this.#checkClosed()
		})
		transaction.$start()
		return transaction
	}

	#checkClosed(): void {
		if (this.#isClosing && this.#transactions.size === 0) this.#resolveClosed()
	}
}
defineEventHandlers(IDBDatabase.prototype, ["abort", "close", "error", "versionchange"])

export class IDBFactory {
	readonly #client: HostClient
	readonly #nextTurn: NextTurn
	readonly #connections = new Map<string, Set<IDBDatabase>>()
	/** Opening and deleting one database happen in the order in which they were asked for. */
	readonly #queues = new Map<string, Promise<void>>()

	constructor(client: HostClient, nextTurn: NextTurn) {
		this.#client = client
		this.#nextTurn = nextTurn
	}

	cmp(left: unknown, right: unknown): -1 | 0 | 1 {
		return compareKeys(left, right)
	}

	open(name: string, version?: number): IDBOpenDBRequest {
		if (version !== undefined && !(version >= 1 && version <= Number.MAX_SAFE_INTEGER)) {
			throw new TypeError(`${version} is not a version of a database`)
		}
		const request = new IDBOpenDBRequest(null, null)
		const wanted = version === undefined ? null : Math.trunc(version)
		return this.#enqueue(`${name}`, request, () => this.#open(`${name}`, wanted, request))
	}

	deleteDatabase(name: string): IDBOpenDBRequest {
		const request = new IDBOpenDBRequest(null, null)
		return this.#enqueue(`${name}`, request, () => this.#delete(`${name}`, request))
	}

	async databases(): Promise<{ name: string; version: number }[]> {
		const store = new StoreTransaction(this.#client, false)
		const { entries } = await store.run((batch) => batch.scan(places.schemas()))
		await store.finish(true)
		return entries.map(({ key, value }) => ({
			name: decodeKey(key, 1)[0] as string,
			version: readJson<DatabaseSchema>(value).version,
		}))
	}

	#enqueue(name: string, request: IDBOpenDBRequest, run: () => Promise<void>): IDBOpenDBRequest {
		const before = this.#queues.get(name) ?? Promise.resolve()
		const mine = before.then(run).catch((error) => {
			request.transaction = null
			request.$settle(undefined, error)
			request.dispatchEvent(new Event("error", { bubbles: true, cancelable: true }))
		})
		this.#queues.set(name, mine)
		mine.then(() => {
			if (this.#queues.get(name) === mine) this.#queues.delete(name)
		})
		return request
	}

	async #open(name: string, wanted: number | null, request: IDBOpenDBRequest): Promise<void> {
		let schema = await this.#read(name)
		const version = wanted ?? schema?.version ?? 1
		if (schema && version < schema.version) {
			throw new DOMException(`"${name}" already has version ${schema.version}`, "VersionError")
		}
		if (schema?.version === version) {
			this.#succeed(request, this.#connect(name, schema))
			return
		}
		await this.#closeOthers(name, request, schema?.version ?? 0, version)
		const store = new StoreTransaction(this.#client, true)
		const found = await store.run((batch) => batch.get(places.schema(name)))
		schema = found.value ? readJson<DatabaseSchema>(found.value) : null
		if (schema && schema.version >= version) {
			await store.finish(false)
			return this.#open(name, wanted, request)
		}
		const oldVersion = schema?.version ?? 0
		const database = this.#connect(name, schema ?? { version: 0, nextId: 1, stores: {} })
		const error = await database.$upgrade(version, store, (transaction) => {
			request.transaction = transaction
			request.$settle(database, null)
			const event = new IDBVersionChangeEvent("upgradeneeded", { oldVersion, newVersion: version })
			request.dispatchEvent(event)
			if (event.$threw) transaction.abort()
		})
		request.transaction = null
		if (error) throw new DOMException(error.message, "AbortError")
		if (database.$isClosing) {
			throw new DOMException("The connection was closed in its upgrade", "AbortError")
		}
		this.#succeed(request, database)
	}

	async #delete(name: string, request: IDBOpenDBRequest): Promise<void> {
		const schema = await this.#read(name)
		await this.#closeOthers(name, request, schema?.version ?? 0, null)
		if (schema) {
			const store = new StoreTransaction(this.#client, true)
			await store.run((batch) => {
				batch.delete(places.schema(name))
				batch.deleteRange(bounds(null, places.content(name)))
			})
			await store.finish(true)
		}
		request.$settle(undefined, null)
		request.dispatchEvent(
			new IDBVersionChangeEvent("success", { oldVersion: schema?.version ?? 0, newVersion: null }),
		)
	}

	#succeed(request: IDBOpenDBRequest, database: IDBDatabase): void {
		request.$settle(database, null)
		request.dispatchEvent(new Event("success"))
	}

	async #read(name: string): Promise<DatabaseSchema | null> {
		const store = new StoreTransaction(this.#client, false)
		const { value } = await store.run((batch) => batch.get(places.schema(name)))
		await store.finish(true)
		return value && readJson<DatabaseSchema>(value)
	}

	#connect(name: string, schema: DatabaseSchema): IDBDatabase {
		const database = new IDBDatabase(this.#client, name, schema, this.#nextTurn)
		const connections = this.#connections.get(name) ?? new Set()
		this.#connections.set(name, connections.add(database))
		database.$closed.then(() => connections.delete(database))
		return database
	}

	/** Connections of the plugin's other runtimes do not hear of it. */
	async #closeOthers(
		name: string,
		request: IDBOpenDBRequest,
		oldVersion: number,
		newVersion: number | null,
	): Promise<void> {
		const open = [...(this.#connections.get(name) ?? [])]
		const change = { oldVersion, newVersion }
		for (const database of open) {
			if (!database.$isClosing) {
				database.dispatchEvent(new IDBVersionChangeEvent("versionchange", change))
			}
		}
		if (open.some((database) => !database.$isClosing)) {
			request.dispatchEvent(new IDBVersionChangeEvent("blocked", change))
		}
		await Promise.all(open.map((database) => database.$closed))
	}
}
