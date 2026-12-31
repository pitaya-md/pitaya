import { describe, expect, it } from "vitest"

interface Fixtures {
	names: string[]
	replay(name: string): Promise<{ results: unknown[]; expected: unknown[] }>
}

// The fixtures belong to the Rust crates too, so they are outside of this TypeScript project.
const { pathname } = new URL("../../../fixtures/properties/replay.ts", import.meta.url)
const { names, replay }: Fixtures = await import(/* @vite-ignore */ decodeURIComponent(pathname))

describe("fixtures shared with the Rust crates", () => {
	it.each(names)("%s match the TypeScript functions", async (name: string) => {
		const { results, expected } = await replay(name)
		expect(results.length).toBeGreaterThan(0)
		expect(results).toEqual(expected)
	})
})
