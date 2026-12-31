import type { HostClient } from "../../client"
import type { DatabaseOperation } from "../../host"
import { type Bounds, concat } from "./keys"

export interface Entry {
	key: Uint8Array
	value: ArrayBuffer
}

export interface ScanOptions {
	reverse?: boolean
	limit?: number
	values?: boolean
}

const NO_LIMIT = 0xffff_ffff

/** Operations that go to the host together. Each reads its own part of the answer. */
export class Batch {
	readonly operations: DatabaseOperation[] = []
	readonly parts: Uint8Array[] = []
	readonly #readers: ((result: unknown, take: (length: number) => ArrayBuffer) => void)[] = []

	get(key: Uint8Array): { value: ArrayBuffer | null } {
		const found: { value: ArrayBuffer | null } = { value: null }
		this.#add({ op: "get", key: key.length }, [key], (length, take) => {
			if (length !== null) found.value = take(length as number)
		})
		return found
	}

	put(key: Uint8Array, value: Uint8Array): void {
		this.#add({ op: "put", key: key.length, value: value.length }, [key, value])
	}

	delete(key: Uint8Array): void {
		this.#add({ op: "delete", key: key.length }, [key])
	}

	deleteRange({ from, to }: Bounds): void {
		this.#add({ op: "delete-range", from: from.length, to: to.length }, [from, to])
	}

	count({ from, to }: Bounds): { count: number } {
		const found = { count: 0 }
		this.#add({ op: "count", from: from.length, to: to.length }, [from, to], (count) => {
			found.count = count as number
		})
		return found
	}

	scan({ from, to }: Bounds, options: ScanOptions = {}): { entries: Entry[] } {
		const { reverse = false, limit = NO_LIMIT, values = true } = options
		const found: { entries: Entry[] } = { entries: [] }
		const operation = { from: from.length, to: to.length, reverse, limit, values }
		this.#add({ op: "scan", ...operation }, [from, to], (lengths, take) => {
			found.entries = (lengths as [number, number][]).map(([key, value]) => ({
				key: new Uint8Array(take(key)),
				value: take(value),
			}))
		})
		return found
	}

	settle(results: unknown[], body: ArrayBuffer): void {
		let offset = 0
		const take = (length: number) => {
			offset += length
			return body.slice(offset - length, offset)
		}
		this.#readers.forEach((read, index) => {
			read(results[index], take)
		})
	}

	#add(
		operation: DatabaseOperation,
		parts: Uint8Array[],
		read: (result: unknown, take: (length: number) => ArrayBuffer) => void = () => {},
	): void {
		this.operations.push(operation)
		this.parts.push(...parts)
		this.#readers.push(read)
	}
}

let nextTransaction = 1

/** One transaction of the host's store. */
export class StoreTransaction {
	readonly #client: HostClient
	readonly #id = nextTransaction++
	readonly started: Promise<void>

	constructor(client: HostClient, write: boolean) {
		this.#client = client
		this.started = client.call({ type: "database.begin", transaction: this.#id, write })
	}

	async run<Result>(describe: (batch: Batch) => Result): Promise<Result> {
		await this.started
		const batch = new Batch()
		const result = describe(batch)
		if (batch.operations.length === 0) return result
		const { value, body } = await this.#client.request<unknown[]>(
			{ type: "database.run", transaction: this.#id, operations: batch.operations },
			concat(...batch.parts).buffer as ArrayBuffer,
		)
		batch.settle(value, body ?? new ArrayBuffer(0))
		return result
	}

	async finish(commit: boolean): Promise<void> {
		await this.started
		await this.#client.call({ type: "database.finish", transaction: this.#id, commit })
	}
}
