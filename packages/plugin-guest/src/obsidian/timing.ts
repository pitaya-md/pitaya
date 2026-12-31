export interface Debouncer<Args extends unknown[], Result> {
	(...args: Args): Debouncer<Args, Result>
	cancel(): Debouncer<Args, Result>
	run(): Result | undefined
}

export function debounce<Args extends unknown[], Result>(
	callback: (...args: Args) => Result,
	timeout = 0,
	resetTimer = false,
): Debouncer<Args, Result> {
	let timer: number | null = null
	let pending: Args | null = null

	const run = (): Result | undefined => {
		clearTimeout(timer)
		timer = null
		const args = pending
		pending = null
		return args ? callback(...args) : undefined
	}
	const debounced = (...args: Args) => {
		pending = args
		if (timer !== null && resetTimer) {
			clearTimeout(timer)
			timer = null
		}
		timer ??= setTimeout(run, timeout)
		return debouncer
	}
	const debouncer: Debouncer<Args, Result> = Object.assign(debounced, {
		cancel() {
			clearTimeout(timer)
			timer = null
			pending = null
			return debouncer
		},
		run,
	})
	return debouncer
}

export class Tasks {
	readonly promises: Promise<unknown>[] = []

	add(callback: () => Promise<unknown>): void {
		this.addPromise(callback())
	}

	addPromise(promise: Promise<unknown>): void {
		this.promises.push(promise)
	}

	isEmpty(): boolean {
		return this.promises.length === 0
	}

	promise(): Promise<unknown> {
		return Promise.all(this.promises)
	}
}
