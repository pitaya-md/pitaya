import { cssProperties } from "../generated/names"

interface Declaration {
	value: string
	priority: string
}

const kebabNames = new Map<string, string>()

export function toKebab(name: string): string {
	let kebab = kebabNames.get(name)
	if (kebab === undefined) {
		kebab =
			name === "cssFloat"
				? "float"
				: name.startsWith("--")
					? name
					: name
							.replace(/[A-Z]/g, (letter) => `-${letter.toLowerCase()}`)
							.replace(/^(webkit|moz|ms)-/, "-$1-")
		kebabNames.set(name, kebab)
	}
	return kebab
}

/** Splits declarations at semicolons that are not inside quotes, parentheses or comments. */
export function parseDeclarations(text: string): Map<string, Declaration> {
	const declarations = new Map<string, Declaration>()
	let start = 0
	let depth = 0
	let quote = ""
	const add = (end: number) => {
		const part = text.slice(start, end).replace(/\/\*[\s\S]*?\*\//g, "")
		const colon = part.indexOf(":")
		if (colon === -1) return
		const rawName = part.slice(0, colon).trim()
		const name = rawName.startsWith("--") ? rawName : rawName.toLowerCase()
		let value = part.slice(colon + 1).trim()
		const important = /\s*!\s*important$/i.test(value)
		if (important) value = value.replace(/\s*!\s*important$/i, "")
		if (name && value) declarations.set(name, { value, priority: important ? "important" : "" })
	}
	for (let index = 0; index < text.length; index++) {
		const character = text[index] as string
		if (quote) {
			if (character === "\\") index++
			else if (character === quote) quote = ""
		} else if (character === '"' || character === "'") quote = character
		else if (character === "(") depth++
		else if (character === ")") depth = Math.max(0, depth - 1)
		else if (character === ";" && depth === 0) {
			add(index)
			start = index + 1
		}
	}
	add(text.length)
	return declarations
}

export class CSSStyleDeclaration {
	$declarations: Map<string, Declaration>
	readonly $changed: () => void
	readonly parentRule = null;
	[property: string]: unknown

	constructor(text: string, changed: () => void) {
		this.$declarations = parseDeclarations(text)
		this.$changed = changed
	}

	get cssText(): string {
		let text = ""
		for (const [name, { value, priority }] of this.$declarations) {
			text += `${text && " "}${name}: ${value}${priority && ` !${priority}`};`
		}
		return text
	}

	set cssText(text: string) {
		this.$declarations = parseDeclarations(`${text ?? ""}`)
		this.$changed()
	}

	get length(): number {
		return this.$declarations.size
	}

	get cssFloat(): string {
		return this.getPropertyValue("float")
	}

	set cssFloat(value: string) {
		this.setProperty("float", value)
	}

	item(index: number): string {
		return [...this.$declarations.keys()][index] ?? ""
	}

	getPropertyValue(name: string): string {
		return this.$declarations.get(toKebab(name))?.value ?? ""
	}

	getPropertyPriority(name: string): string {
		return this.$declarations.get(toKebab(name))?.priority ?? ""
	}

	setProperty(name: string, value: string | number | null | undefined, priority = ""): void {
		const key = toKebab(name)
		const text = value === null || value === undefined ? "" : `${value}`.trim()
		if (text === "") {
			if (this.$declarations.delete(key)) this.$changed()
			return
		}
		const current = this.$declarations.get(key)
		if (current?.value === text && current.priority === priority) return
		this.$declarations.set(key, { value: text, priority })
		this.$changed()
	}

	removeProperty(name: string): string {
		const value = this.getPropertyValue(name)
		this.setProperty(name, null)
		return value
	}

	[Symbol.iterator](): IterableIterator<string> {
		return this.$declarations.keys()
	}
}

for (const property of cssProperties) {
	if (property in CSSStyleDeclaration.prototype) continue
	const kebab = toKebab(property)
	const accessor = {
		configurable: true,
		enumerable: true,
		get(this: CSSStyleDeclaration) {
			return this.getPropertyValue(kebab)
		},
		set(this: CSSStyleDeclaration, value: string | null) {
			this.setProperty(kebab, value)
		},
	}
	Object.defineProperty(CSSStyleDeclaration.prototype, property, accessor)
	if (kebab !== property) Object.defineProperty(CSSStyleDeclaration.prototype, kebab, accessor)
}
