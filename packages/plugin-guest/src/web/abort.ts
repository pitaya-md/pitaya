import { defineEventHandlers, Event, EventTarget } from "../dom/events"
import { DOMException } from "../dom/exception"

declare const setTimeout: (callback: () => void, delay: number) => number

export class AbortSignal extends EventTarget {
	aborted = false
	reason: unknown = undefined

	static abort(reason?: unknown): AbortSignal {
		const signal = new AbortSignal()
		signal.$abort(reason)
		return signal
	}

	static timeout(delay: number): AbortSignal {
		const signal = new AbortSignal()
		setTimeout(() => signal.$abort(new DOMException("The signal timed out", "TimeoutError")), delay)
		return signal
	}

	static any(signals: Iterable<AbortSignal>): AbortSignal {
		const combined = new AbortSignal()
		for (const signal of signals) {
			if (signal.aborted) combined.$abort(signal.reason)
			else signal.addEventListener("abort", () => combined.$abort(signal.reason), { once: true })
		}
		return combined
	}

	throwIfAborted(): void {
		if (this.aborted) throw this.reason
	}

	$abort(reason: unknown): void {
		if (this.aborted) return
		this.aborted = true
		this.reason = reason ?? new DOMException("The operation was aborted", "AbortError")
		this.dispatchEvent(new Event("abort"))
	}
}
defineEventHandlers(AbortSignal.prototype, ["abort"])

export class AbortController {
	readonly signal = new AbortSignal()

	abort(reason?: unknown): void {
		this.signal.$abort(reason)
	}
}
