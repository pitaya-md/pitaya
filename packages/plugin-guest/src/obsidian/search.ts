import { createHtml } from "../dom/extensions"
import type { Node } from "../dom/node"
import { getCurrentDocument } from "../dom/node"

export type SearchMatches = [number, number][]

export interface SearchResult {
	score: number
	matches: SearchMatches
}

export type Matcher = (text: string) => SearchResult | null

const separators = /[\s\-_./\\()[\]{}:,;]/

function isWordStart(text: string, index: number): boolean {
	if (index === 0 || separators.test(text.charAt(index - 1))) return true
	const current = text.charAt(index)
	const previous = text.charAt(index - 1)
	return current !== current.toLowerCase() && previous === previous.toLowerCase()
}

function pushMatch(matches: SearchMatches, from: number, to: number): void {
	const last = matches[matches.length - 1]
	if (last?.[1] === from) last[1] = to
	else matches.push([from, to])
}

/** Every query character has to appear in order. Runs and word starts raise the score. */
export function prepareFuzzySearch(query: string): Matcher {
	const wanted = query.toLowerCase().replace(/\s+/g, "")
	return (text) => {
		if (wanted === "") return { score: 0, matches: [] }
		const lower = text.toLowerCase()
		const exact = lower.indexOf(query.toLowerCase().trim())
		if (exact !== -1) {
			const end = exact + query.trim().length
			const penalty = exact / 100 + (text.length - end) / 1000
			return { score: -penalty, matches: [[exact, end]] }
		}
		const matches: SearchMatches = []
		let position = 0
		let penalty = 1
		for (let index = 0; index < wanted.length; index++) {
			const character = wanted.charAt(index)
			let found = lower.indexOf(character, position)
			if (found === -1) return null
			if (found !== position || index === 0) {
				for (let next = found; next !== -1; next = lower.indexOf(character, next + 1)) {
					if (!isWordStart(text, next)) continue
					if (hasRemaining(lower, wanted, index + 1, next + 1)) found = next
					break
				}
				penalty += isWordStart(text, found) ? 0.1 : 0.5
			}
			pushMatch(matches, found, found + 1)
			position = found + 1
		}
		return { score: -(penalty + text.length / 1000), matches }
	}
}

function hasRemaining(text: string, wanted: string, index: number, position: number): boolean {
	let from = position
	for (let current = index; current < wanted.length; current++) {
		const found = text.indexOf(wanted.charAt(current), from)
		if (found === -1) return false
		from = found + 1
	}
	return true
}

/** Every space-separated word has to appear somewhere. */
export function prepareSimpleSearch(query: string): Matcher {
	const words = query.toLowerCase().split(/\s+/).filter(Boolean)
	return (text) => {
		const lower = text.toLowerCase()
		const found: SearchMatches = []
		for (const word of words) {
			let index = lower.indexOf(word)
			if (index === -1) return null
			for (; index !== -1; index = lower.indexOf(word, index + word.length)) {
				found.push([index, index + word.length])
			}
		}
		found.sort((left, right) => left[0] - right[0])
		const matches: SearchMatches = []
		for (const [from, to] of found) {
			const last = matches[matches.length - 1]
			if (last && from <= last[1]) last[1] = Math.max(last[1], to)
			else matches.push([from, to])
		}
		return { score: -((matches[0]?.[0] ?? 0) / 100 + text.length / 1000), matches }
	}
}

export function renderMatches(
	element: Node,
	text: string,
	matches: SearchMatches | null,
	offset = 0,
): void {
	const document = getCurrentDocument()
	let position = 0
	for (const [start, end] of matches ?? []) {
		const from = Math.max(start + offset, position)
		const to = Math.min(end + offset, text.length)
		if (to <= from) continue
		if (from > position) element.appendChild(document.createTextNode(text.slice(position, from)))
		createHtml(
			"span",
			{ cls: "suggestion-highlight", text: text.slice(from, to) },
			undefined,
			element,
		)
		position = to
	}
	if (position < text.length) element.appendChild(document.createTextNode(text.slice(position)))
}

export function renderResults(
	element: Node,
	text: string,
	result: SearchResult,
	offset?: number,
): void {
	renderMatches(element, text, result.matches, offset)
}

export function sortSearchResults(results: { match: SearchResult }[]): void {
	results.sort((left, right) => right.match.score - left.match.score)
}
