import type { SyncActivityKind } from "@pitaya/platform"
import type { SyncLogEntry, SyncLogLevel } from "../stores/syncLogStore"

export type SyncLogKind =
	| "upload"
	| "download"
	| "merge"
	| "delete"
	| "conflict"
	| "connection"
	| "event"

export type SyncLogTone = "ok" | "neutral" | "warn" | "error"

export interface SyncLogPresentation {
	kind: SyncLogKind
	tone: SyncLogTone
	title: string
	paths: string[]
	detail?: string
}

export interface SyncLogItem extends SyncLogPresentation {
	id: number
	level: SyncLogLevel
	timestamp: number
	entries: SyncLogEntry[]
}

export interface SyncLogGroup {
	label: string
	items: SyncLogItem[]
}

const AGGREGATE_WINDOW_MS = 15_000
const JUST_NOW_MS = 5 * 60_000

const ACTIVITY_PRESENTATIONS: Partial<
	Record<SyncActivityKind, Pick<SyncLogPresentation, "kind" | "tone" | "title">>
> = {
	uploaded: { kind: "upload", tone: "ok", title: "Uploaded" },
	downloaded: { kind: "download", tone: "neutral", title: "Downloaded" },
	merged: { kind: "merge", tone: "ok", title: "Merged" },
	deletedThere: { kind: "delete", tone: "neutral", title: "Deleted" },
	trashedHere: { kind: "delete", tone: "neutral", title: "Deleted" },
	finished: { kind: "connection", tone: "ok", title: "Everything is in sync" },
}

const CONNECTION_STATES: Record<string, { title: string; tone: SyncLogTone; kind: SyncLogKind }> = {
	live: { title: "Connected", tone: "ok", kind: "connection" },
	connecting: { title: "Connecting", tone: "neutral", kind: "connection" },
	syncing: { title: "Syncing changes", tone: "neutral", kind: "connection" },
	offline: { title: "Offline", tone: "warn", kind: "connection" },
	denied: { title: "Access denied", tone: "error", kind: "connection" },
	idle: { title: "Sync stopped", tone: "neutral", kind: "connection" },
}

const LEVEL_TONES: Record<SyncLogLevel, SyncLogTone> = {
	info: "neutral",
	warn: "warn",
	error: "error",
}

function noteName(path: string): string {
	return (path.split("/").at(-1) ?? path).replace(/\.md$/i, "")
}

export function describeSyncLogEntry(entry: SyncLogEntry): SyncLogPresentation {
	const message = entry.message.trim()
	const { error, kind, path } = entry.metadata ?? {}
	const paths = path ? [path] : []
	if (path && kind === "conflicted") {
		return {
			kind: "conflict",
			tone: "error",
			title: `Conflict in ${noteName(path)}`,
			paths,
			detail: "It changed here and on another device.",
		}
	}
	const activity = ACTIVITY_PRESENTATIONS[kind as SyncActivityKind]
	if (activity) return { ...activity, paths }

	const state = CONNECTION_STATES[/^Sync state: (\w+)$/.exec(message)?.[1] ?? ""]
	if (state) return { ...state, paths, detail: error }

	const errorSplit = /^(.+?):\s(.+)$/.exec(message)
	if (entry.level === "error" && errorSplit?.[1] && errorSplit[2]) {
		return { kind: "event", tone: "error", title: errorSplit[1], paths, detail: errorSplit[2] }
	}
	return { kind: "event", tone: LEVEL_TONES[entry.level], title: message, paths }
}

function pluralizeNotes(count: number): string {
	return `${count} ${count === 1 ? "note" : "notes"}`
}

function aggregateTitle(item: SyncLogItem): string {
	if (!isAggregatable(item.kind) || item.paths.length === 0) return item.title
	if (item.paths.length === 1) return `${item.title} ${noteName(item.paths[0] ?? "")}`
	return `${item.title} ${pluralizeNotes(item.paths.length)}`
}

export function formatSyncLogPaths(paths: readonly string[], limit = 2): string {
	if (paths.length <= limit) return paths.join(", ")
	return `${paths.slice(0, limit).join(", ")} and ${paths.length - limit} more`
}

function isAggregatable(kind: SyncLogKind): boolean {
	return kind === "upload" || kind === "download" || kind === "merge" || kind === "delete"
}

function startOfDay(timestamp: number): number {
	const date = new Date(timestamp)
	date.setHours(0, 0, 0, 0)
	return date.getTime()
}

export function syncLogGroupLabel(timestamp: number, now: number): string {
	if (now - timestamp < JUST_NOW_MS) return "Just now"
	const today = startOfDay(now)
	if (timestamp >= today) return "Earlier today"
	if (timestamp >= today - 86_400_000) return "Yesterday"
	return new Date(timestamp).toLocaleDateString(undefined, { month: "short", day: "numeric" })
}

export function buildSyncLogItems(entries: readonly SyncLogEntry[]): SyncLogItem[] {
	const items: SyncLogItem[] = []
	for (let index = entries.length - 1; index >= 0; index--) {
		const entry = entries[index]
		if (!entry) continue
		const presentation = describeSyncLogEntry(entry)
		const previous = items.at(-1)
		if (
			previous &&
			isAggregatable(presentation.kind) &&
			previous.kind === presentation.kind &&
			previous.entries[0] &&
			previous.entries[0].timestamp - entry.timestamp <= AGGREGATE_WINDOW_MS
		) {
			previous.entries.push(entry)
			for (const path of presentation.paths) {
				if (!previous.paths.includes(path)) previous.paths.push(path)
			}
			continue
		}
		items.push({
			...presentation,
			paths: [...presentation.paths],
			id: entry.id,
			level: entry.level,
			timestamp: entry.timestamp,
			entries: [entry],
		})
	}
	return items.map((item) => ({ ...item, title: aggregateTitle(item) }))
}

export function groupSyncLogItems(items: readonly SyncLogItem[], now: number): SyncLogGroup[] {
	const groups: SyncLogGroup[] = []
	for (const item of items) {
		const label = syncLogGroupLabel(item.timestamp, now)
		const last = groups.at(-1)
		if (last?.label === label) last.items.push(item)
		else groups.push({ label, items: [item] })
	}
	return groups
}
