import { getPlatform } from "@pitaya/platform"
import { type PropertyMap, parseFrontmatter } from "@pitaya/properties"
import { useEffect, useSyncExternalStore } from "react"

export interface NoteExcerpt {
	firstLine: string
	excerpt: string
	meta: PropertyMap
}

const EXCERPT_LENGTH = 140
const CACHE_LIMIT = 300

const cache = new Map<string, NoteExcerpt | null>()
const loading = new Set<string>()
const listeners = new Set<() => void>()

function cacheKey(filePath: string, modifiedAt: number | null | undefined): string {
	return `${filePath}@${modifiedAt ?? 0}`
}

function notify(): void {
	for (const listener of listeners) listener()
}

function subscribe(listener: () => void): () => void {
	listeners.add(listener)
	return () => {
		listeners.delete(listener)
	}
}

function remember(key: string, value: NoteExcerpt | null): void {
	cache.set(key, value)
	if (cache.size > CACHE_LIMIT) {
		const oldest = cache.keys().next().value
		if (oldest !== undefined) cache.delete(oldest)
	}
}

const TASK_MARKERS = /^\s*(?:[-*+]|\d+\.)\s+\[[^\]]\]\s+|\s+[📅⏳🛫✅➕]\s*\d{4}-\d{2}-\d{2}/gmu

function stripMarkdown(body: string): string {
	return body
		.replace(/```[\s\S]*?```/g, "")
		.replace(/`[^`]+`/g, "")
		.replace(/\[\[([^\]|]+)\|([^\]]+)\]\]/g, "$2")
		.replace(/\[\[([^\]]+)\]\]/g, "$1")
		.replace(/\[([^\]]*)\]\([^)]+\)/g, "$1")
		.replace(/https?:\/\/\S+/g, "")
		.replace(/#{1,6}\s+/g, "")
		.replace(/[*_~]{1,3}/g, "")
		.replace(/^>\s+/gm, "")
		.replace(/^[-*+]\s+/gm, "")
		.replace(/^\d+\.\s+/gm, "")
		.replace(/^[-*_]{3,}$/gm, "")
		.trim()
}

function toExcerpt(body: string): NoteExcerpt["excerpt"] {
	const text = stripMarkdown(body.replace(TASK_MARKERS, "")).replace(/\s+/g, " ").trim()
	return text.length > EXCERPT_LENGTH ? `${text.slice(0, EXCERPT_LENGTH - 1)}…` : text
}

function toFirstLine(body: string): string {
	const line = body
		.split("\n")
		.map((candidate) => stripMarkdown(candidate.replace(TASK_MARKERS, "")).trim())
		.find((candidate) => candidate.length > 0)
	return line ?? ""
}

async function loadExcerpt(filePath: string, key: string): Promise<void> {
	try {
		const raw = await getPlatform().fs.readFile(filePath)
		const { meta, body } = parseFrontmatter(raw)
		remember(key, { firstLine: toFirstLine(body), excerpt: toExcerpt(body), meta })
	} catch {
		remember(key, null)
	} finally {
		loading.delete(key)
		notify()
	}
}

export function requestNoteExcerpt(filePath: string, modifiedAt: number | null | undefined): void {
	const key = cacheKey(filePath, modifiedAt)
	if (cache.has(key) || loading.has(key)) return
	loading.add(key)
	void loadExcerpt(filePath, key)
}

export function useNoteExcerpt(
	filePath: string | null,
	modifiedAt: number | null | undefined,
): NoteExcerpt | null {
	const key = filePath ? cacheKey(filePath, modifiedAt) : null
	const excerpt = useSyncExternalStore(
		subscribe,
		() => (key ? (cache.get(key) ?? null) : null),
		() => null,
	)
	useEffect(() => {
		if (filePath) requestNoteExcerpt(filePath, modifiedAt)
	}, [filePath, modifiedAt])
	return excerpt
}

export function excerptBelowTitle({ excerpt, firstLine }: NoteExcerpt, title: string): string {
	return firstLine === title && excerpt.startsWith(title)
		? excerpt.slice(title.length).trimStart()
		: excerpt
}
