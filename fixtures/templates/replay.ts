import { readdirSync, readFileSync } from "node:fs"
import { resolve } from "node:path"
import { record } from "./record"

export const names = readdirSync(import.meta.dirname)
	.filter((file) => file.endsWith(".json"))
	.map((file) => file.slice(0, -".json".length))

/** Runs the recorder again on every input of a file, one at a time: they share a store. */
export async function replay(name: string): Promise<{ results: unknown[]; expected: unknown[] }> {
	const content = readFileSync(resolve(import.meta.dirname, `${name}.json`), "utf8")
	const cases: { input: unknown; expected: unknown }[] = JSON.parse(content)
	const results: unknown[] = []
	for (const { input } of cases) results.push(await record(name, input))
	return { results, expected: cases.map(({ expected }) => expected) }
}
