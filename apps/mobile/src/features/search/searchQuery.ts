export type SearchFilterKey = "tag" | "path" | "file"

export interface SearchFilter {
	key: SearchFilterKey
	value: string
}

export type SearchMode =
	| { kind: "start" }
	| { kind: "results" }
	| { kind: "actions"; query: string }
	| { kind: "values"; key: "path" | "tag"; prefix: string }

export interface SearchQueryState {
	filters: readonly SearchFilter[]
	text: string
}

/** A value with spaces stands in quotes, as in `path:"Work notes"`. */
const FILTER_PATTERN = /(tag|path|file):(?:"([^"]+)"|([^\s"]\S*))/gi
const ACTIVE_WORD_PATTERN = /(?:(?:tag|path|file):"[^"]*|\S*)$/i
const COMPLETE_FILTER_PATTERN = /(tag|path|file):(?:"([^"]+)"|([^\s"]\S*))\s/gi
const ACTIONS_PATTERN = /^\s*>(.*)$/s
const VALUE_PREFIX_PATTERN = /^(path|tag):"?(.*)$/i

export function formatFilter({ key, value }: SearchFilter): string {
	return /\s/.test(value) ? `${key}:"${value}"` : `${key}:${value}`
}

export function getActiveWord(text: string): string {
	return text.slice(text.search(ACTIVE_WORD_PATTERN))
}

export function buildRawQuery(state: SearchQueryState): string {
	return [...state.filters.map(formatFilter), state.text.trim()].filter(Boolean).join(" ")
}

/** The core finds folders by the start of their path: without the `/`, "Work" also has "Workshop". */
export function toCoreQuery({ filters, text }: SearchQueryState): string {
	const closed = filters.map((filter) =>
		filter.key === "path" ? { ...filter, value: `${filter.value.replace(/\/+$/, "")}/` } : filter,
	)
	return buildRawQuery({ filters: closed, text })
}

export function extractCompleteFilters(
	filters: readonly SearchFilter[],
	text: string,
): SearchQueryState {
	const nextFilters = [...filters]
	let changed = false
	const remaining = text.replace(COMPLETE_FILTER_PATTERN, (_match, key, quoted, plain) => {
		const filter = { key: key.toLowerCase() as SearchFilterKey, value: quoted ?? plain }
		if (!nextFilters.some((existing) => formatFilter(existing) === formatFilter(filter))) {
			nextFilters.push(filter)
		}
		changed = true
		return ""
	})
	if (!changed) return { filters, text }
	return { filters: nextFilters, text: remaining.replace(/\s{2,}/g, " ").trimStart() }
}

export function parseQueryState(raw: string): SearchQueryState {
	const filters: SearchFilter[] = []
	const text = raw.replace(FILTER_PATTERN, (_match, key, quoted, plain) => {
		filters.push({ key: key.toLowerCase() as SearchFilterKey, value: quoted ?? plain })
		return " "
	})
	return { filters, text: text.replace(/\s{2,}/g, " ").trim() }
}

export function getSearchMode(state: SearchQueryState): SearchMode {
	const actionsMatch = ACTIONS_PATTERN.exec(state.text)
	if (actionsMatch) return { kind: "actions", query: actionsMatch[1].trim() }
	const activeWord = getActiveWord(state.text)
	const valueMatch = VALUE_PREFIX_PATTERN.exec(activeWord)
	if (valueMatch) {
		return {
			kind: "values",
			key: valueMatch[1].toLowerCase() as "path" | "tag",
			prefix: valueMatch[2],
		}
	}
	if (!state.text.trim() && state.filters.length === 0) return { kind: "start" }
	return { kind: "results" }
}
