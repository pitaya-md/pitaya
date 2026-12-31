import { type HTMLCollection, liveCollection, type NodeList, staticNodeList } from "./collections"
import type { Element } from "./element"
import { DOCUMENT_FRAGMENT_NODE, ELEMENT_NODE, Node, siblingElement } from "./node"
import { selectAll, selectFirst } from "./selectors"

export abstract class ParentNode extends Node {
	$elementChildren: HTMLCollection | null = null

	get children(): HTMLCollection {
		this.$elementChildren ??= liveCollection(
			() => this.$children().filter((child) => child.$type === ELEMENT_NODE) as Element[],
		)
		return this.$elementChildren
	}

	get childElementCount(): number {
		return this.children.length
	}

	get firstElementChild(): Element | null {
		const first = this.firstChild
		if (!first || first.$type === ELEMENT_NODE) return first as Element | null
		return siblingElement(first, "nextSibling")
	}

	get lastElementChild(): Element | null {
		const last = this.lastChild
		if (!last || last.$type === ELEMENT_NODE) return last as Element | null
		return siblingElement(last, "previousSibling")
	}

	querySelector(selector: string): Element | null {
		return selectFirst(this, selector)
	}

	querySelectorAll(selector: string): NodeList<Element> {
		return staticNodeList(selectAll(this, selector))
	}
}

export class DocumentFragment extends ParentNode {
	readonly $type = DOCUMENT_FRAGMENT_NODE

	get $nodeName(): string {
		return "#document-fragment"
	}

	getElementById(id: string): Element | null {
		return selectAll(this, "*").find((element) => element.id === id) ?? null
	}

	override $clone(): DocumentFragment {
		return new DocumentFragment()
	}
}
