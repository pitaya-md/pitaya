import { compile, type Options } from "css-select"
import type { Element } from "./element"
import { DOMException } from "./exception"
import { ELEMENT_NODE, type Node } from "./node"

type Predicate = (element: Element) => boolean

const options: Options<Node, Element> = {
	cacheResults: false,
	adapter: {
		isTag: (node): node is Element => node.$type === ELEMENT_NODE,
		getAttributeValue: (element, name) => element.getAttribute(name) ?? undefined,
		getChildren: (node) => node.$children(),
		getName: (element) => element.localName,
		getParent: (element) => element.parentNode,
		getSiblings: (node) => node.parentNode?.$children() ?? [node],
		getText: (node) => node.textContent ?? "",
		hasAttrib: (element, name) => element.hasAttribute(name),
		removeSubsets: (nodes) =>
			nodes.filter((node) => !nodes.some((other) => other !== node && other.contains(node))),
		prevElementSibling: (node) => (node as Element).previousElementSibling,
	},
	pseudos: {
		checked: (element) => element.localName === "input" && Reflect.get(element, "checked") === true,
		focus: (element) => element.ownerDocument?.activeElement === element,
		"focus-visible": (element) => element.ownerDocument?.activeElement === element,
		"focus-within": (element) => element.contains(element.ownerDocument?.activeElement ?? null),
	},
}

const compiled = new Map<string, Predicate>()
const COMPILED_LIMIT = 512
const simpleSelector = /^(?:([a-zA-Z][\w-]*)|([.#])([\w-]+))$/

function compileSelector(selector: string, scope: Node): Predicate {
	const scoped = selector.includes(":scope")
	const known = scoped ? undefined : compiled.get(selector)
	if (known) return known
	let predicate: Predicate
	const simple = simpleSelector.exec(selector)
	if (simple) {
		const [, tag, sigil, name] = simple
		if (tag) {
			const lower = tag.toLowerCase()
			predicate = (element) => element.localName === lower || element.localName === tag
		} else if (sigil === "#") predicate = (element) => element.id === name
		else predicate = (element) => element.classList.contains(name as string)
	} else {
		try {
			predicate = compile(selector, options, scoped ? scope : undefined) as unknown as Predicate
		} catch (error) {
			throw new DOMException(
				`"${selector}" is not a supported selector: ${(error as Error).message}`,
				"SyntaxError",
			)
		}
	}
	if (!scoped) {
		if (compiled.size >= COMPILED_LIMIT) compiled.clear()
		compiled.set(selector, predicate)
	}
	return predicate
}

export function* descendants(root: Node): IterableIterator<Element> {
	let node = root.firstChild
	while (node) {
		if (node.$type === ELEMENT_NODE) yield node as Element
		if (node.firstChild) {
			node = node.firstChild
			continue
		}
		while (node && node !== root && !node.nextSibling) node = node.parentNode
		if (!node || node === root) return
		node = node.nextSibling
	}
}

export function matches(element: Element, selector: string): boolean {
	return compileSelector(`${selector}`, element)(element)
}

export function selectFirst(root: Node, selector: string): Element | null {
	const predicate = compileSelector(`${selector}`, root)
	for (const element of descendants(root)) if (predicate(element)) return element
	return null
}

export function selectAll(root: Node, selector: string): Element[] {
	const predicate = compileSelector(`${selector}`, root)
	const found: Element[] = []
	for (const element of descendants(root)) if (predicate(element)) found.push(element)
	return found
}

export function closest(element: Element, selector: string): Element | null {
	const predicate = compileSelector(`${selector}`, element)
	for (let node: Element | null = element; node; node = node.parentElement) {
		if (predicate(node)) return node
	}
	return null
}
