// Writes the recorded files. Run `bun fixtures/notes_index/generate.ts` after `bun install`.
import { inputs } from "./inputs"
import { record } from "./record"

for (const [name, items] of Object.entries(inputs)) {
	const cases = items.map((input) => ({ input, expected: record(name, input) }))
	await Bun.write(new URL(`${name}.json`, import.meta.url), `${JSON.stringify(cases, null, "\t")}\n`)
}
