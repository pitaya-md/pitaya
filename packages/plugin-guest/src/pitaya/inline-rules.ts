import type { MarkdownInlineRegistration } from "@pitaya.md/api"
import type { TextReplacement } from "../host"
import { firstOf } from "./limits"

const mostMatches = 1000
const mostRules = 100

interface InlineRule extends MarkdownInlineRegistration {
	when?: string
}

interface CompiledRule {
	pattern: RegExp
	priority: number
	when: string | undefined
	replacement: MarkdownInlineRegistration["replacement"]
}

function shownAs(
	replacement: MarkdownInlineRegistration["replacement"],
	match: RegExpExecArray,
): TextReplacement["shown"] {
	if (replacement.type === "mark") return { className: `${replacement.className}` }
	const { content } = replacement
	return { text: `${typeof content === "function" ? content(match) : content}` }
}

/** What a plugin shows in place of texts, or how they look. The notes keep what they have. */
export class InlineRules {
	readonly #rules: readonly CompiledRule[]
	readonly #report: (error: unknown) => void

	constructor(rules: readonly InlineRule[], report: (error: unknown) => void) {
		this.#report = report
		this.#rules = firstOf(rules, mostRules, "inline rules", report).flatMap(
			({ pattern, flags = "gi", priority = 0, when, replacement }) => {
				try {
					const compiled = new RegExp(pattern, flags.includes("g") ? flags : `${flags}g`)
					return [{ pattern: compiled, priority, when, replacement }]
				} catch (error) {
					report(error)
					return []
				}
			},
		)
	}

	areOn(settings: Record<string, unknown>): boolean {
		return this.#rules.some(({ when }) => !when || settings[when] === true)
	}

	follow(setting: string): boolean {
		return this.#rules.some(({ when }) => when === setting)
	}

	/** Every match in the text. They can overlap, and the host picks. */
	replacements(text: string, settings: Record<string, unknown>): TextReplacement[] {
		const changes: TextReplacement[] = []
		for (const { pattern, priority, when, replacement } of this.#rules) {
			if (when && settings[when] !== true) continue
			let matches = 0
			pattern.lastIndex = 0
			for (let match = pattern.exec(text); match; match = pattern.exec(text)) {
				if (match[0] === "") {
					pattern.lastIndex++
					continue
				}
				matches++
				if (matches > mostMatches) break
				const from = match.index
				const to = from + match[0].length
				try {
					changes.push({ from, to, shown: shownAs(replacement, match), priority })
				} catch (error) {
					this.#report(error)
					break
				}
			}
		}
		return changes
	}
}
