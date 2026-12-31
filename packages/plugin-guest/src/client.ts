import { takeMutations } from "./dom/mutations"
import type {
	GuestHost,
	GuestMessage,
	HostErrorCode,
	HostFailure,
	HostResult,
	Query,
	Request,
} from "./host"
import { reportMissing } from "./missing"

export class HostError extends Error {
	readonly code: HostErrorCode

	constructor(failure: HostFailure) {
		super(failure.message)
		this.name = failure.code === "permission-denied" ? "PermissionDeniedError" : "HostError"
		this.code = failure.code
	}
}

export interface HostAnswer<Value> {
	value: Value
	body: ArrayBuffer | undefined
}

interface PendingRequest {
	api: string
	resolve(answer: HostAnswer<never>): void
	reject(error: HostError): void
}

export function isUnsupported(error: unknown): boolean {
	return error instanceof HostError && error.code === "unsupported"
}

/** The guest's side of the typed boundary. Permissions are checked on the other side. */
export class HostClient {
	readonly #pending = new Map<number, PendingRequest>()
	#nextId = 1

	constructor(readonly host: GuestHost) {}

	query<Value>(query: Query): Value {
		try {
			return this.#query(query)
		} catch (error) {
			if (isUnsupported(error)) reportMissing(`host ${query.type}`)
			throw error
		}
	}

	/** For what the guest can do itself. Undefined when the host does not do it. */
	ask<Value>(query: Query): Value | undefined {
		try {
			return this.#query(query)
		} catch (error) {
			if (isUnsupported(error)) return undefined
			throw error
		}
	}

	#query<Value>(query: Query): Value {
		const result = JSON.parse(this.host.query(JSON.stringify(query))) as HostResult
		if ("error" in result) throw new HostError(result.error)
		return result.ok as Value
	}

	request<Value>(request: Request, body?: ArrayBuffer): Promise<HostAnswer<Value>> {
		const id = this.#nextId++
		return new Promise((resolve, reject) => {
			const api = `host ${request.type}`
			this.#pending.set(id, { api, resolve: resolve as PendingRequest["resolve"], reject })
			this.host.request(id, JSON.stringify(request), body)
		})
	}

	async call<Value = void>(request: Request, body?: ArrayBuffer): Promise<Value> {
		return (await this.request<Value>(request, body)).value
	}

	settle(id: number, result: HostResult, body: ArrayBuffer | undefined): void {
		const pending = this.#pending.get(id)
		if (!pending) return
		this.#pending.delete(id)
		if ("error" in result) {
			if (result.error.code === "unsupported") reportMissing(pending.api)
			pending.reject(new HostError(result.error))
		} else pending.resolve({ value: result.ok as never, body })
	}

	/** Sends the DOM first, so that the host knows every node that the message names. */
	emit(message: GuestMessage): void {
		if (message.type === "result" || message.type === "leaf-opened" || "node" in message) {
			this.flush()
		}
		this.host.emit(JSON.stringify(message))
	}

	flush(): void {
		const ops = takeMutations()
		if (ops) this.emit({ type: "dom", ops })
	}
}
