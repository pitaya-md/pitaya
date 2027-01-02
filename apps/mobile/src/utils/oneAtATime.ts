/**
 * Runs `read` once at a time. A call during a run waits for one more run after it, so that the
 * result always comes from after the call, and the last result to arrive is the newest.
 */
export function oneAtATime(read: () => Promise<void>): () => Promise<void> {
	let running: Promise<void> | null = null
	let queued: Promise<void> | null = null
	return function run(): Promise<void> {
		if (!running) {
			running = read().finally(() => {
				running = null
			})
			return running
		}
		queued ??= running
			.catch(() => undefined)
			.then(() => {
				queued = null
				return run()
			})
		return queued
	}
}
