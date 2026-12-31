import type { HostClient } from "../client"
import { reportMissing } from "../missing"
import type { Element } from "./element"
import { DOMException } from "./exception"
import { CSSStyleDeclaration, toKebab } from "./style"

const sides = ["top", "right", "bottom", "left"]
const box = (name: string, part = "") => sides.map((side) => `${name}-${side}${part}`)

/** Shorthands whose text is the shortest list of their longhands' values. */
const boxes: Record<string, string[]> = {
	margin: box("margin"),
	padding: box("padding"),
	inset: sides,
	"border-width": box("border", "-width"),
	"border-style": box("border", "-style"),
	"border-color": box("border", "-color"),
	"border-radius": [
		"border-top-left-radius",
		"border-top-right-radius",
		"border-bottom-right-radius",
		"border-bottom-left-radius",
	],
	overflow: ["overflow-x", "overflow-y"],
	gap: ["row-gap", "column-gap"],
}

/** Every text runs from left to right and from top to bottom. */
const fixed: Record<string, string> = { direction: "ltr", "writing-mode": "horizontal-tb" }

function shortest(values: string[]): string {
	const [top, right = top, bottom = top, left = right] = values
	if (left !== right) return `${top} ${right} ${bottom} ${left}`
	if (bottom !== top) return `${top} ${right} ${bottom}`
	return right === top ? `${top}` : `${top} ${right}`
}

function readOnly(): never {
	throw new DOMException("Computed styles are read-only", "NoModificationAllowedError")
}

/** What the host's cascade gives an element. It is read again each time, so it stays current. */
export class ComputedStyle extends CSSStyleDeclaration {
	readonly #client: HostClient
	readonly #element: Element
	#names: string[] | null = null

	constructor(client: HostClient, element: Element) {
		super("", readOnly)
		this.#client = client
		this.#element = element
	}

	override getPropertyValue(name: string): string {
		const key = toKebab(`${name}`)
		if (!this.#element.$connected) return ""
		const longhands = Object.hasOwn(boxes, key) ? boxes[key] : undefined
		if (longhands) return shortest(longhands.map((longhand) => this.#read(longhand)))
		if (Object.hasOwn(fixed, key)) return fixed[key] as string
		return this.#read(key)
	}

	override getPropertyPriority(): string {
		return ""
	}

	override setProperty(): void {
		readOnly()
	}

	override get cssText(): string {
		return [...this].map((name) => `${name}: ${this.getPropertyValue(name)};`).join(" ")
	}

	override set cssText(_text: string) {
		readOnly()
	}

	override get length(): number {
		return this.#allNames().length
	}

	override item(index: number): string {
		return this.#allNames()[index] ?? ""
	}

	override [Symbol.iterator](): IterableIterator<string> {
		return this.#allNames().values()
	}

	#allNames(): string[] {
		this.#names ??= this.#client.query<string[]>({ type: "style.names" })
		return this.#names
	}

	#read(name: string): string {
		this.#client.flush()
		const { $id: node } = this.#element
		const value = this.#client.query<string | null>({ type: "style.property", node, name })
		if (value === "auto" && (name === "width" || name === "height")) return this.#measured(name)
		if (value !== null) return value
		if (!name.startsWith("--")) reportMissing(`getComputedStyle().${name}`)
		return ""
	}

	#measured(name: "width" | "height"): string {
		const size = this.#element.getBoundingClientRect()[name]
		if (this.#read("box-sizing") === "border-box") return `${size}px`
		const edges = name === "width" ? ["left", "right"] : ["top", "bottom"]
		const outside = edges.flatMap((edge) => [`padding-${edge}`, `border-${edge}-width`])
		const taken = outside.map((edge) => Number.parseFloat(this.#read(edge)) || 0)
		return `${Math.max(0, size - taken.reduce((total, edge) => total + edge, 0))}px`
	}
}
