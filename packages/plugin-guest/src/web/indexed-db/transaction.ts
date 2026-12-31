import { defineEventHandlers, Event, EventTarget } from "../../dom/events"
import { DOMException } from "../../dom/exception"
import type { IDBDatabase } from "./database"
import { IDBObjectStore } from "./object-store"
import { places, type StoreSchema, writeJson } from "./schema"
import type { StoreTransaction } from "./store"

/** Lets the callbacks and promises of an event run, which may ask for more. */
export type NextTurn = () => Promise<void>

export class DOMStringList extends Array<string> {
	static get [Symbol.species]() {
		return Array
	}

	static $of(names: Iterable<string>): DOMStringList {
		return DOMStringList.from([...names].sort()) as DOMStringList
	}

	contains(name: string): boolean {
		return this.includes(name)
	}

	item(index: number): string | null {
		return this[index] ?? null
	}
}

export class IDBRequest<Result = unknown> extends EventTarget {
	declare onsuccess: ((event: Event) => unknown) | null
	declare onerror: ((event: Event) => unknown) | null
	readyState: "pending" | "done" = "pending"
	$result: Result | undefined
	$error: Error | null = null

	constructor(
		readonly source: unknown,
		public transaction: IDBTransaction | null,
	) {
		super()
	}

	get result(): Result {
		this.#checkDone()
		return this.$result as Result
	}

	get error(): Error | null {
		this.#checkDone()
		return this.$error
	}

	#checkDone(): void {
		if (this.readyState === "pending") {
			throw new DOMException("The request has not finished", "InvalidStateError")
		}
	}

	$settle(result: Result | undefined, error: Error | null): void {
		this.readyState = "done"
		this.$result = result
		this.$error = error
	}

	override $eventPath(): EventTarget[] {
		return this.transaction ? [this, ...this.transaction.$eventPath()] : [this]
	}
}
defineEventHandlers(IDBRequest.prototype, ["success", "error"])

export class IDBOpenDBRequest extends IDBRequest {
	declare onupgradeneeded: ((event: Event) => unknown) | null
	declare onblocked: ((event: Event) => unknown) | null
}
defineEventHandlers(IDBOpenDBRequest.prototype, ["upgradeneeded", "blocked"])

interface Work {
	request: IDBRequest | null
	run(): Promise<unknown>
}

export type TransactionMode = "readonly" | "readwrite" | "versionchange"

/** Runs requests one after another, and commits once nothing asks for more. */
export class IDBTransaction extends EventTarget {
	readonly durability = "relaxed"
	error: Error | null = null
	/** Grows with each write, so that cursors know when what they read ahead is old. */
	$writes = 0
	readonly $done: Promise<void>
	readonly #names: Iterable<string>
	readonly #nextTurn: NextTurn
	readonly #stores = new Map<string, IDBObjectStore>()
	/** A set keeps the order and, unlike an array, gives up its first item at no cost. */
	readonly #queue = new Set<Work>()
	#state: "open" | "finishing" | "aborted" | "over" = "open"
	#resolveDone: () => void = () => {}

	constructor(
		readonly db: IDBDatabase,
		names: Iterable<string>,
		readonly mode: TransactionMode,
		readonly $store: StoreTransaction,
		nextTurn: NextTurn,
	) {
		super()
		this.#names = names
		this.#nextTurn = nextTurn
		this.$done = new Promise((resolve) => {
			this.#resolveDone = resolve
		})
	}

	get objectStoreNames(): DOMStringList {
		const names = this.mode === "versionchange" ? Object.keys(this.db.$schema.stores) : this.#names
		return DOMStringList.$of(names)
	}

	objectStore(name: string): IDBObjectStore {
		if (this.#state === "over") {
			throw new DOMException("The transaction is over", "InvalidStateError")
		}
		const known = this.#stores.get(`${name}`)
		if (known) return known
		const schema = this.objectStoreNames.contains(`${name}`) && this.db.$schema.stores[name]
		if (!schema) {
			throw new DOMException(`The transaction has no store "${name}"`, "NotFoundError")
		}
		return this.$open(`${name}`, schema)
	}

	$open(name: string, schema: StoreSchema): IDBObjectStore {
		const store = new IDBObjectStore(this, name, schema)
		this.#stores.set(name, store)
		return store
	}

	$forget(name: string): void {
		this.#stores.delete(name)
	}

	/** Runs the requests that the creator makes now, and ends when there are no more. */
	async $start(): Promise<void> {
		try {
			await this.$store.started
		} catch (error) {
			this.#fail(error as Error)
			return
		}
		do {
			await this.#runQueue()
			if (this.#state === "open") await this.#nextTurn()
		} while (!this.#isAborted() && this.#queue.size > 0)
		if (!this.#isAborted()) await this.#commit()
	}

	$checkActive(): void {
		if (this.#state !== "open") {
			throw new DOMException("The transaction has finished", "TransactionInactiveError")
		}
	}

	$checkWritable(): void {
		this.$checkActive()
		if (this.mode === "readonly") {
			throw new DOMException("The transaction only reads", "ReadOnlyError")
		}
	}

	$request<Result>(
		source: unknown,
		run: () => Promise<Result>,
		request = new IDBRequest<Result>(source, this),
	): IDBRequest<Result> {
		this.$checkActive()
		request.readyState = "pending"
		this.#queue.add({ request: request as IDBRequest, run })
		return request
	}

	/** Work without a request, whose failure ends the transaction. */
	$enqueue(run: () => Promise<unknown>): void {
		this.$checkActive()
		this.#queue.add({ request: null, run })
	}

	$saveSchema(): void {
		const { name, $schema } = this.db
		const bytes = writeJson($schema)
		this.$enqueue(() => this.$store.run((batch) => batch.put(places.schema(name), bytes)))
	}

	/** Takes no more requests. Without this, the transaction commits when no more come. */
	commit(): void {
		this.$checkActive()
		this.#state = "finishing"
	}

	abort(): void {
		if (this.#state !== "open") {
			throw new DOMException("The transaction has finished", "InvalidStateError")
		}
		this.#abort(null)
	}

	async #runQueue(): Promise<void> {
		for (;;) {
			const [work] = this.#queue
			if (!work) return
			this.#queue.delete(work)
			try {
				const result = await work.run()
				if (this.#isAborted()) this.#refuse(work)
				else this.#succeed(work, result)
			} catch (error) {
				if (this.#isAborted()) this.#refuse(work)
				else this.#failWork(work, error as Error)
			}
			if (this.#isAborted()) return
		}
	}

	#isAborted(): boolean {
		return this.#state === "aborted" || this.#state === "over"
	}

	#succeed({ request }: Work, result: unknown): void {
		if (!request) return
		request.$settle(result, null)
		const event = new Event("success")
		request.dispatchEvent(event)
		if (event.$threw) this.#abort(new DOMException("A listener threw", "AbortError"))
	}

	#failWork({ request }: Work, error: Error): void {
		if (!request) {
			this.#abort(error)
			return
		}
		request.$settle(undefined, error)
		const event = new Event("error", { bubbles: true, cancelable: true })
		const isHandled = !request.dispatchEvent(event)
		if (event.$threw) this.#abort(new DOMException("A listener threw", "AbortError"))
		else if (!isHandled) this.#abort(error)
	}

	#refuseAll(): void {
		for (const work of this.#queue) {
			this.#queue.delete(work)
			this.#refuse(work)
		}
	}

	#refuse({ request }: Work): void {
		if (!request) return
		request.$settle(undefined, new DOMException("The transaction was aborted", "AbortError"))
		request.dispatchEvent(new Event("error", { bubbles: true, cancelable: true }))
	}

	#abort(error: Error | null): void {
		if (this.#isAborted()) return
		this.#state = "aborted"
		this.error = error
		this.db.$restore(this)
		queueMicrotask(async () => {
			this.#refuseAll()
			try {
				await this.$store.finish(false)
			} catch (failure) {
				this.error ??= failure as Error
			}
			this.#end(new Event("abort", { bubbles: true }))
		})
	}

	/** The store could not start or finish the transaction, so there is nothing to undo there. */
	#fail(error: Error): void {
		if (this.#isAborted()) return
		this.#state = "aborted"
		this.error = error
		this.db.$restore(this)
		this.#refuseAll()
		this.#end(new Event("abort", { bubbles: true }))
	}

	async #commit(): Promise<void> {
		this.#state = "finishing"
		try {
			await this.$store.finish(true)
		} catch (error) {
			this.#fail(error as Error)
			return
		}
		this.#end(new Event("complete"))
	}

	#end(event: Event): void {
		this.#state = "over"
		this.#resolveDone()
		this.dispatchEvent(event)
	}

	override $eventPath(): EventTarget[] {
		return [this, this.db]
	}
}
defineEventHandlers(IDBTransaction.prototype, ["abort", "complete", "error"])
