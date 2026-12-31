export function createRandom(seed: number) {
	let state = seed
	const next = () => {
		state = (state + 0x6d2b79f5) | 0
		let mixed = Math.imul(state ^ (state >>> 15), 1 | state)
		mixed = (mixed + Math.imul(mixed ^ (mixed >>> 7), 61 | mixed)) ^ mixed
		return ((mixed ^ (mixed >>> 14)) >>> 0) / 4294967296
	}
	const below = (limit: number) => Math.floor(next() * limit)
	const pick = <T>(items: readonly T[]): T => items[below(items.length)] as T
	return { below, chance: (probability: number) => next() < probability, pick }
}

export type Random = ReturnType<typeof createRandom>
