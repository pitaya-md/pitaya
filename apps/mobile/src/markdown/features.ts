import { containsMarkdownMath } from "./mathSyntax"

export interface RendererFeatureFlags {
	hasCallouts: boolean
	hasWikiLinks: boolean
	hasTaskLists: boolean
	hasCodeBlocks: boolean
	hasTables: boolean
	hasGfmSyntax: boolean
	hasMath: boolean
	hasInlineTags: boolean
	hasHighlights: boolean
}

const rendererFeatureDataKey = "pitayaRendererFeatures"

const taskListPattern = /(?:^|\n)[ \t>]*(?:[-+*]|\d+[.)])\s+\[[ xX]\](?:\s|$)/
const codeBlockPattern = /(?:^|\n)(?:\s{0,3}(?:```|~~~)|(?: {4}|\t)\S)/
const calloutPattern = /(?:^|\n)>\s*\[!/
const tablePattern = /(?:^|\n)\s*\|?.+\|.+\n\s*\|?\s*:?-{3,}:?\s*(?:\|\s*:?-{3,}:?\s*)+\|?(?=\n|$)/
const autolinkLiteralPattern = /(?:^|[\s(])(?:https?:\/\/|www\.)[^\s<]+/g
const footnotePattern = /(?:^|\n)\[\^[^\]\n]+]:|(?:^|[^[])\[\^[^\]\n]+]/
const inlineTagCandidatePattern = /#[\p{L}_]/u
const highlightCandidatePattern = /==[^\s=]/
const mathCandidatePattern = /(?:^|\n)\s{0,3}(?:\$\$|\\\[)(?:\s|$)|(?:^|[^\\])(?:\$|\\\()/

function hasAutolinkLiteral(markdown: string): boolean {
	autolinkLiteralPattern.lastIndex = 0
	for (const match of markdown.matchAll(autolinkLiteralPattern)) {
		const prefix = match[0][0]
		if (prefix === "(" && match.index > 0 && markdown[match.index - 1] === "]") continue
		return true
	}
	return false
}

export function detectRendererFeatureFlags(markdown: string): RendererFeatureFlags {
	return {
		hasCallouts: calloutPattern.test(markdown),
		hasWikiLinks: markdown.includes("[["),
		hasTaskLists: taskListPattern.test(markdown),
		hasCodeBlocks: codeBlockPattern.test(markdown),
		hasTables: tablePattern.test(markdown),
		hasGfmSyntax:
			markdown.includes("~~") || hasAutolinkLiteral(markdown) || footnotePattern.test(markdown),
		hasMath: mathCandidatePattern.test(markdown) && containsMarkdownMath(markdown),
		hasInlineTags: inlineTagCandidatePattern.test(markdown),
		hasHighlights: highlightCandidatePattern.test(markdown),
	}
}

export function getRendererFeatureFlags(file: unknown): RendererFeatureFlags {
	return (file as { data: Record<string, unknown> }).data[
		rendererFeatureDataKey
	] as RendererFeatureFlags
}

export function createRendererFeatureData(features: RendererFeatureFlags): Record<string, unknown> {
	return { [rendererFeatureDataKey]: features }
}
