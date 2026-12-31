import { reportListenerError } from "../dom/events"
import type { GuestHost } from "../host"

type FrameCallback = (time: number) => unknown

interface Timer {
	callback: (...args: unknown[]) => unknown
	args: unknown[]
	interval: number | null
}

const FRAME_INTERVAL = 1000 / 60
const IDLE_BUDGET = 50

export function createTimers(host: GuestHost) {
	const timers = new Map<number, Timer>()
	let frame = new Map<number, FrameCallback>()
	let drawing = frame
	let nextId = 1

	function schedule(
		callback: unknown,
		delay: number,
		interval: number | null,
		args: unknown[],
	): number {
		if (typeof callback !== "function") {
			throw new TypeError("Timers need a function. Code strings are not supported")
		}
		const id = nextId++
		timers.set(id, { callback: callback as Timer["callback"], args, interval })
		host.setTimer(id, delay)
		return id
	}

	function clear(id?: number | null): void {
		if (id !== null && id !== undefined && timers.delete(Number(id))) host.clearTimer(Number(id))
	}

	/** All callbacks of a frame run in one turn, in order. New ones wait for the next frame. */
	function drawFrame(): void {
		const time = host.now()
		const callbacks = frame
		frame = new Map()
		drawing = callbacks
		for (const [id, callback] of callbacks) {
			callbacks.delete(id)
			try {
				callback(time)
			} catch (error) {
				reportListenerError(error)
			}
		}
	}

	const wait = (delay: unknown) => Math.max(0, Number(delay) || 0)

	return {
		fire(id: number): void {
			const timer = timers.get(id)
			if (!timer) return
			if (timer.interval === null) timers.delete(id)
			else host.setTimer(id, timer.interval)
			timer.callback(...timer.args)
		},
		globals: {
			setTimeout: (callback: unknown, delay?: number, ...args: unknown[]) =>
				schedule(callback, wait(delay), null, args),
			clearTimeout: clear,
			setInterval: (callback: unknown, delay?: number, ...args: unknown[]) => {
				const interval = Math.max(1, wait(delay))
				return schedule(callback, interval, interval, args)
			},
			clearInterval: clear,
			setImmediate: (callback: unknown, ...args: unknown[]) => schedule(callback, 0, null, args),
			clearImmediate: clear,
			requestAnimationFrame(callback: FrameCallback): number {
				if (frame.size === 0) {
					const now = host.now()
					const next = (Math.floor(now / FRAME_INTERVAL) + 1) * FRAME_INTERVAL
					schedule(drawFrame, next - now, null, [])
				}
				const id = nextId++
				frame.set(id, callback)
				return id
			},
			cancelAnimationFrame(id: number): void {
				if (!frame.delete(id)) drawing.delete(id)
			},
			requestIdleCallback(callback: (deadline: object) => void): number {
				return schedule(
					() => {
						const end = host.now() + IDLE_BUDGET
						callback({ didTimeout: false, timeRemaining: () => Math.max(0, end - host.now()) })
					},
					1,
					null,
					[],
				)
			},
			cancelIdleCallback: clear,
		},
	}
}
