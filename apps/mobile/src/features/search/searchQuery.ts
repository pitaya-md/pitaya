import {
	formatSearchFilter,
	getActiveSearchWord,
	type SearchFilterKey,
	tokenizeSearchQuery,
} from "@pitaya/search"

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

const COMPLETE_FILTER_PATTERN = /(tag|path|file):(?:"([^"]+)"|([^\s"]\S*))\s/gi
const ACTIONS_PATTERN = /^\s*>(.*)$/s
const VALUE_PREFIX_PATTERN = /^(path|tag):"?(.*)$/i

export function formatFilter(filter: SearchFilter): string {
	return formatSearchFilter(filter.key, filter.value)
}

export function buildRawQuery(state: SearchQueryState): string {
	return [...state.filters.map(formatFilter), state.text.trim()].filter(Boolean).join(" ")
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
	const textParts: string[] = []
	for (const token of tokenizeSearchQuery(raw)) {
		if (token.kind === "filter" && token.key) filters.push({ key: token.key, value: token.value })
		else textParts.push(token.value)
	}
	return { filters, text: textParts.join(" ") }
}

export function getSearchMode(state: SearchQueryState): SearchMode {
	const actionsMatch = ACTIONS_PATTERN.exec(state.text)
	if (actionsMatch) return { kind: "actions", query: actionsMatch[1].trim() }
	const activeWord = getActiveSearchWord(state.text)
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
