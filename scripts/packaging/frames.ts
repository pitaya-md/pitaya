import { spawnSync } from "node:child_process"
import { existsSync, readFileSync } from "node:fs"

const USAGE = "usage: bun scripts/packaging/frames.ts <symbols> <error log>"
const FRAME = /^\s*\d+: (0x[0-9a-f]+) - <unknown>/

function fail(message: string): never {
	console.error(message)
	process.exit(1)
}

/** By address, the function there and those that were built into it. */
function functionsAt(addresses: string[], symbols: string): Map<string, string> {
	// Each frame has the address at which it goes on, so the call is before it.
	const calls = addresses.map((address) => `0x${(BigInt(address) - 1n).toString(16)}`)
	const { error, status, stdout, stderr } = spawnSync(
		"llvm-symbolizer",
		[`--obj=${symbols}`, "--relative-address", "--demangle", "--inlines", "--pretty-print"],
		{ input: calls.join("\n"), encoding: "utf8", maxBuffer: 64 * 1024 * 1024 },
	)
	if (error) fail(`cannot run llvm-symbolizer: ${error.message}`)
	if (status !== 0) fail(stderr)
	const functions = stdout.trim().split("\n\n")
	return new Map(addresses.map((address, index) => [address, functions[index] ?? "??"]))
}

const [symbols, log] = process.argv.slice(2)
if (!symbols || !log) fail(USAGE)
if (!existsSync(symbols)) fail(`${symbols} does not exist`)

const lines = readFileSync(log, "utf8").split("\n")
const addresses = new Set(lines.flatMap((line) => FRAME.exec(line)?.[1] ?? []))
const functions = functionsAt([...addresses], symbols)
for (const line of lines) {
	const address = FRAME.exec(line)?.[1]
	console.log(address ? line.replace("<unknown>", () => functions.get(address) ?? "??") : line)
}
