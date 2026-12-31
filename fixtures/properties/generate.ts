// Writes the recorded files. Run `bun fixtures/properties/generate.ts` after `bun install`.
import { inputs } from "./inputs"
import { record } from "./record"

for (const [name, items] of Object.entries(inputs)) {
	const cases = []
	for (const input of items) cases.push({ input, expected: await record(name, input) })
	await Bun.write(new URL(`${name}.json`, import.meta.url), `${JSON.stringify(cases, null, "\t")}\n`)
}
