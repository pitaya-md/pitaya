import type { HostClient } from "../client"
import type { ConsoleLevel } from "../host"

const DEPTH_LIMIT = 3
const LENGTH_LIMIT = 4_000

function format(value: unknown, depth = 0): string {
	if (typeof value === "string") return depth === 0 ? value : JSON.stringify(value)
	if (typeof value === "function") return `[Function ${value.name || "anonymous"}]`
	if (typeof value !== "object" || value === null) return String(value)
	if (value instanceof Error) return value.stack ?? `${value.name}: ${value.message}`
	if (depth >= DEPTH_LIMIT) return Array.isArray(value) ? "[Array]" : "[Object]"
	if (Array.isArray(value)) return `[${value.map((item) => format(item, depth + 1)).join(", ")}]`
	const entries = Object.entries(value)
		.slice(0, 20)
		.map(([key, item]) => `${key}: ${format(item, depth + 1)}`)
	return `{ ${entries.join(", ")} }`
}

export function createConsole(client: HostClient) {
	const write =
		(level: ConsoleLevel) =>
		(...values: unknown[]): void => {
			const text = values.map((value) => format(value)).join(" ")
			client.emit({ type: "console", level, text: text.slice(0, LENGTH_LIMIT) })
		}
	const counts = new Map<string, number>()
	const started = new Map<string, number>()
	const info = write("info")
	const error = write("error")
	return {
		log: info,
		info,
		error,
		debug: write("debug"),
		trace: write("debug"),
		warn: write("warn"),
		dir: info,
		table: info,
		group: info,
		groupCollapsed: info,
		groupEnd(): void {},
		assert(condition: unknown, ...values: unknown[]): void {
			if (!condition) error("Assertion failed:", ...values)
		},
		count(label = "default"): void {
			const count = (counts.get(label) ?? 0) + 1
			counts.set(label, count)
			info(`${label}: ${count}`)
		},
		time(label = "default"): void {
			started.set(label, client.host.now())
		},
		timeEnd(label = "default"): void {
			const start = started.get(label)
			if (start !== undefined) info(`${label}: ${(client.host.now() - start).toFixed(2)}ms`)
			started.delete(label)
		},
		timeLog(label = "default", ...values: unknown[]): void {
			const start = started.get(label)
			if (start !== undefined) {
				info(`${label}: ${(client.host.now() - start).toFixed(2)}ms`, ...values)
			}
		},
	}
}
