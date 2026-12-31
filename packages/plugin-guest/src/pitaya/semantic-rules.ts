import type {
	MarkdownPortableNode,
	MarkdownSemanticRegistration,
	MarkdownSemanticSurface,
} from "@pitaya.md/api"
import type { TextReplacement, TextRun } from "../host"
import { reportMissing } from "../missing"
import { firstOf } from "./limits"

const mostRules = 100
const mostNodes = 1000
const deepest = 20

type Nodes = readonly MarkdownPortableNode[]
type Transform = (text: string) => Nodes | null

function checkedNodes(output: MarkdownPortableNode | Nodes): Nodes {
	const nodes = (Array.isArray(output) ? output : [output]) as Nodes
	let count = 0
	const check = (nodes: Nodes, depth: number) => {
		if (depth > deepest) throw new Error("The output of a semantic rule is too deep")
		for (const node of nodes) {
			count++
			if (count > mostNodes) throw new Error("The output of a semantic rule is too long")
			switch (node?.type) {
				case "text":
				case "code":
					if (typeof node.value !== "string") throw new Error(`A ${node.type} node has no value`)
					break
				case "image":
					break
				case "link":
					if (typeof node.href !== "string") throw new Error("A link node has no href")
					check(node.children, depth + 1)
					break
				case "span":
				case "container":
					check(node.children, depth + 1)
					break
				default:
					throw new Error("A semantic rule gave something that is not a portable node")
			}
		}
	}
	check(nodes, 0)
	return nodes
}

/** Puts what `transform` gives in place of every text. `null` when nothing changes. */
function changedTexts(nodes: Nodes, transform: Transform): Nodes | null {
	let isChanged = false
	const changed = nodes.flatMap((node): Nodes => {
		if (node.type === "text") {
			const output = transform(node.value)
			if (output) isChanged = true
			return output ?? [node]
		}
		if (!("children" in node)) return [node]
		const children = changedTexts(node.children, transform)
		if (children) isChanged = true
		return children ? [{ ...node, children }] : [node]
	})
	return isChanged ? changed : null
}

type RunLook = Omit<TextRun, "text">

function runsOf(nodes: Nodes, look: RunLook = {}): TextRun[] {
	return nodes.flatMap((node): TextRun[] => {
		switch (node.type) {
			case "text":
				return [{ ...look, text: node.value }]
			case "code":
				return [{ ...look, text: node.value, isCode: true }]
			case "image":
				reportMissing('an image in what a "semantic" rule gives')
				return [{ ...look, text: `${node.alt ?? ""}` }]
			case "link":
				return runsOf(node.children, { ...look, href: node.href })
			case "span": {
				const className = [look.className, node.className].filter(Boolean).join(" ")
				return runsOf(node.children, className ? { ...look, className } : look)
			}
			default:
				return runsOf(node.children, look)
		}
	})
}

/** What the `semantic` rules of a plugin make of the texts of notes. The notes keep what they have. */
export class SemanticRules {
	readonly #rules: readonly MarkdownSemanticRegistration[]
	readonly #report: (error: unknown) => void

	constructor(rules: readonly MarkdownSemanticRegistration[], report: (error: unknown) => void) {
		this.#report = report
		this.#rules = firstOf(rules, mostRules, "semantic rules", report)
			.filter(({ selector, transform }) => {
				const isKnown = selector?.type === "text" && typeof transform === "function"
				if (!isKnown) report(new Error("A semantic rule needs a text selector and a transform"))
				return isKnown
			})
			.sort((one, other) => (other.priority ?? 0) - (one.priority ?? 0))
	}

	/** Each rule works on the texts that the one before leaves. */
	replacements(text: string, surface: MarkdownSemanticSurface): TextReplacement[] {
		const source: Nodes = [{ type: "text", value: text }]
		let changed: Nodes | null = null
		for (const { transform } of this.#rules) {
			const next = changedTexts(changed ?? source, (value) => {
				try {
					const output = transform({ surface, node: { type: "text", value }, source: value })
					return output === null || output === undefined ? null : checkedNodes(output)
				} catch (error) {
					this.#report(error)
					return null
				}
			})
			changed = next ?? changed
		}
		if (!changed) return []
		const runs = runsOf(changed).filter((run) => run.text !== "")
		const priority = Math.max(...this.#rules.map((rule) => rule.priority ?? 0))
		return [{ from: 0, to: text.length, shown: { runs }, priority }]
	}
}
