import { describe, expect, it } from "vitest"

interface Replayed {
	results: unknown[]
	expected: unknown[]
}

interface Fixtures {
	names: string[]
	replay(name: string): Replayed | Promise<Replayed>
}

// The fixtures belong to the Rust crates too, so they are outside of this TypeScript project.
async function load(folder: string): Promise<Fixtures> {
	const { pathname } = new URL(`../../../../../fixtures/${folder}/replay.ts`, import.meta.url)
	return import(/* @vite-ignore */ decodeURIComponent(pathname))
}

describe("notes_index fixtures shared with the Rust crates", async () => {
	const { names, replay } = await load("notes_index")

	it.each(names)("%s match the TypeScript functions", async (name) => {
		const { results, expected } = await replay(name)
		expect(results.length).toBeGreaterThan(0)
		expect(results).toEqual(expected)
	})
})
