import { readFile, writeFile } from "node:fs/promises"
import { fileURLToPath } from "node:url"

interface Attempt {
	kind: string
}

interface PluginReport {
	id: string
	version: string
	load: Attempt
	enable: Attempt
}

const reportPath = fileURLToPath(new URL("../report.json", import.meta.url))
const triedPath = fileURLToPath(
	new URL("../../../crates/obsidian/src/plugins/tried.txt", import.meta.url),
)

const reports = JSON.parse(await readFile(reportPath, "utf8")) as PluginReport[]
const lines = reports.map(({ id, version, load, enable }) => {
	const starts = load.kind === "passed" && enable.kind === "passed"
	return `${id} ${version} ${starts ? "starts" : "fails"}`
})
await writeFile(triedPath, `${lines.sort().join("\n")}\n`)
