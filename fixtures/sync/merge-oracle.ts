import { createInterface } from "node:readline"
import { mergeJson, mergeMarkdown, takeConflictSide } from "../../packages/sync-engine/src/merge"

function mergeText(ancestor: string, local: string, remote: string) {
	const { kind, content } = mergeMarkdown(ancestor, local, remote)
	return { kind, content }
}

const answers = {
	markdown: mergeText,
	json: mergeJson,
	markers: (text: string) => [takeConflictSide(text, "local"), takeConflictSide(text, "remote")],
}

for await (const line of createInterface({ input: process.stdin })) {
	const [kind, texts] = JSON.parse(line) as [keyof typeof answers, [string, string, string]]
	process.stdout.write(`${JSON.stringify(answers[kind](...texts))}\n`)
}
