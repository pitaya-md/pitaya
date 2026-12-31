import { partialModule, reportMissing } from "../missing"

/**
 * Holds its store while `run` runs. Hermes does not tell when an async function goes on, so the store
 * is gone after the first `await`, and code that asks for it there finds none.
 */
class AsyncLocalStorage<Store> {
	#store: Store | undefined

	constructor() {
		reportMissing("async_hooks.AsyncLocalStorage (the store is lost after an await)")
	}

	getStore(): Store | undefined {
		return this.#store
	}

	run<Args extends unknown[], Result>(
		store: Store | undefined,
		callback: (...args: Args) => Result,
		...args: Args
	): Result {
		const before = this.#store
		this.#store = store
		try {
			return callback(...args)
		} finally {
			this.#store = before
		}
	}

	exit<Args extends unknown[], Result>(callback: (...args: Args) => Result, ...args: Args): Result {
		return this.run(undefined, callback, ...args)
	}

	disable(): void {
		this.#store = undefined
	}
}

class AsyncResource {
	static bind<Callback>(callback: Callback): Callback {
		return callback
	}

	runInAsyncScope<Args extends unknown[], Result>(
		callback: (...args: Args) => Result,
		thisArg?: unknown,
		...args: Args
	): Result {
		return callback.apply(thisArg, args)
	}
}

export const createAsyncHooks = (): object =>
	partialModule("async_hooks", { AsyncLocalStorage, AsyncResource })
