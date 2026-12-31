import { missingApi } from "../missing"
import { DOMException } from "./exception"
import { type DOMRect, measureNode } from "./layout"
import { parseMarkup } from "./markup"
import { CharacterData, ELEMENT_NODE, getCurrentDocument, type Node, TEXT_NODE } from "./node"
import type { DocumentFragment } from "./parent"

const PRECEDING = 2
const CONTAINS = 8

function lengthOf(node: Node): number {
	return node instanceof CharacterData ? node.length : node.$children().length
}

function indexOf(node: Node): number {
	let index = 0
	for (let sibling = node.$previous; sibling; sibling = sibling.$previous) index++
	return index
}

function parentOf(node: Node): Node {
	if (!node.parentNode) throw new DOMException("The node has no parent", "InvalidNodeTypeError")
	return node.parentNode
}

function comparePoints(aNode: Node, aOffset: number, bNode: Node, bOffset: number): number {
	if (aNode === bNode) return Math.sign(aOffset - bOffset)
	const position = aNode.compareDocumentPosition(bNode)
	if (position & CONTAINS) {
		let child = aNode
		while (child.parentNode && child.parentNode !== bNode) child = child.parentNode
		return indexOf(child) < bOffset ? -1 : 1
	}
	if (bNode.parentNode && aNode.contains(bNode)) {
		return -comparePoints(bNode, bOffset, aNode, aOffset)
	}
	return position & PRECEDING ? 1 : -1
}

export class Range {
	static readonly START_TO_START = 0
	static readonly START_TO_END = 1
	static readonly END_TO_END = 2
	static readonly END_TO_START = 3

	startContainer: Node
	startOffset = 0
	endContainer: Node
	endOffset = 0

	constructor() {
		this.startContainer = getCurrentDocument()
		this.endContainer = this.startContainer
	}

	get collapsed(): boolean {
		return this.startContainer === this.endContainer && this.startOffset === this.endOffset
	}

	get commonAncestorContainer(): Node {
		let node = this.startContainer
		while (!node.contains(this.endContainer)) node = parentOf(node)
		return node
	}

	setStart(node: Node, offset: number): void {
		this.startContainer = node
		this.startOffset = offset
		if (comparePoints(node, offset, this.endContainer, this.endOffset) > 0) this.collapse(true)
	}

	setEnd(node: Node, offset: number): void {
		this.endContainer = node
		this.endOffset = offset
		if (comparePoints(this.startContainer, this.startOffset, node, offset) > 0) this.collapse(false)
	}

	setStartBefore(node: Node): void {
		this.setStart(parentOf(node), indexOf(node))
	}

	setStartAfter(node: Node): void {
		this.setStart(parentOf(node), indexOf(node) + 1)
	}

	setEndBefore(node: Node): void {
		this.setEnd(parentOf(node), indexOf(node))
	}

	setEndAfter(node: Node): void {
		this.setEnd(parentOf(node), indexOf(node) + 1)
	}

	selectNode(node: Node): void {
		this.$set(parentOf(node), indexOf(node), parentOf(node), indexOf(node) + 1)
	}

	selectNodeContents(node: Node): void {
		this.$set(node, 0, node, lengthOf(node))
	}

	collapse(toStart = false): void {
		if (toStart)
			this.$set(this.startContainer, this.startOffset, this.startContainer, this.startOffset)
		else this.$set(this.endContainer, this.endOffset, this.endContainer, this.endOffset)
	}

	cloneRange(): Range {
		const range = new Range()
		range.$set(this.startContainer, this.startOffset, this.endContainer, this.endOffset)
		return range
	}

	compareBoundaryPoints(how: number, other: Range): number {
		const useStart = how === Range.START_TO_START || how === Range.END_TO_START
		const otherStart = how === Range.START_TO_START || how === Range.START_TO_END
		return comparePoints(
			useStart ? this.startContainer : this.endContainer,
			useStart ? this.startOffset : this.endOffset,
			otherStart ? other.startContainer : other.endContainer,
			otherStart ? other.startOffset : other.endOffset,
		)
	}

	intersectsNode(node: Node): boolean {
		const parent = node.parentNode
		if (!parent) return true
		const index = indexOf(node)
		return (
			comparePoints(parent, index, this.endContainer, this.endOffset) < 0 &&
			comparePoints(parent, index + 1, this.startContainer, this.startOffset) > 0
		)
	}

	createContextualFragment(markup: string): DocumentFragment {
		const context =
			this.startContainer.$type === ELEMENT_NODE
				? this.startContainer
				: this.startContainer.parentElement
		return parseMarkup(markup, (context ?? getCurrentDocument().body) as never)
	}

	insertNode(node: Node): void {
		const container = this.startContainer
		if (container.$type === TEXT_NODE) {
			const rest = (container as Node & { splitText(offset: number): Node }).splitText(
				this.startOffset,
			)
			parentOf(container).insertBefore(node, rest)
		} else container.insertBefore(node, container.$children()[this.startOffset] ?? null)
	}

	extractContents(): DocumentFragment {
		const fragment = getCurrentDocument().createDocumentFragment()
		if (this.collapsed) return fragment
		const container = this.startContainer
		if (container !== this.endContainer) throw missingApi("Range.extractContents across nodes")
		if (container instanceof CharacterData) {
			const count = this.endOffset - this.startOffset
			const text = container.substringData(this.startOffset, count)
			fragment.appendChild(getCurrentDocument().createTextNode(text))
			container.deleteData(this.startOffset, count)
		} else {
			for (const child of container.$children().slice(this.startOffset, this.endOffset)) {
				fragment.appendChild(child)
			}
		}
		this.collapse(true)
		return fragment
	}

	deleteContents(): void {
		this.extractContents()
	}

	surroundContents(parent: Node): void {
		const contents = this.extractContents()
		this.insertNode(parent)
		parent.appendChild(contents)
		this.selectNode(parent)
	}

	getBoundingClientRect(): DOMRect {
		const container = this.startContainer
		const element = container.$type === ELEMENT_NODE ? container : container.parentElement
		return measureNode(element ?? container, "Range.getBoundingClientRect")
	}

	getClientRects(): DOMRect[] {
		return [this.getBoundingClientRect()]
	}

	detach(): void {}

	toString(): string {
		if (this.startContainer === this.endContainer && this.startContainer instanceof CharacterData) {
			return this.startContainer.data.slice(this.startOffset, this.endOffset)
		}
		let text = ""
		const visit = (node: Node) => {
			if (!this.intersectsNode(node)) return
			if (node.$type === TEXT_NODE) {
				const data = node.nodeValue ?? ""
				const start = node === this.startContainer ? this.startOffset : 0
				const end = node === this.endContainer ? this.endOffset : data.length
				text += data.slice(start, end)
			} else for (const child of node.$children()) visit(child)
		}
		for (const child of this.commonAncestorContainer.$children()) visit(child)
		return text
	}

	$set(start: Node, startOffset: number, end: Node, endOffset: number): void {
		this.startContainer = start
		this.startOffset = startOffset
		this.endContainer = end
		this.endOffset = endOffset
	}
}

export class Selection {
	$range: Range | null = null

	get rangeCount(): number {
		return this.$range ? 1 : 0
	}

	get isCollapsed(): boolean {
		return this.$range?.collapsed ?? true
	}

	get type(): string {
		if (!this.$range) return "None"
		return this.$range.collapsed ? "Caret" : "Range"
	}

	get anchorNode(): Node | null {
		return this.$range?.startContainer ?? null
	}

	get anchorOffset(): number {
		return this.$range?.startOffset ?? 0
	}

	get focusNode(): Node | null {
		return this.$range?.endContainer ?? null
	}

	get focusOffset(): number {
		return this.$range?.endOffset ?? 0
	}

	getRangeAt(index: number): Range {
		if (!this.$range || index !== 0) throw new DOMException("No such range", "IndexSizeError")
		return this.$range
	}

	addRange(range: Range): void {
		this.$range ??= range
	}

	removeRange(range: Range): void {
		if (this.$range === range) this.$range = null
	}

	removeAllRanges(): void {
		this.$range = null
	}

	empty(): void {
		this.$range = null
	}

	collapse(node: Node | null, offset = 0): void {
		this.$range = null
		if (!node) return
		this.setBaseAndExtent(node, offset, node, offset)
	}

	collapseToStart(): void {
		this.$range?.collapse(true)
	}

	collapseToEnd(): void {
		this.$range?.collapse(false)
	}

	selectAllChildren(node: Node): void {
		this.setBaseAndExtent(node, 0, node, lengthOf(node))
	}

	setBaseAndExtent(start: Node, startOffset: number, end: Node, endOffset: number): void {
		this.$range = new Range()
		if (comparePoints(start, startOffset, end, endOffset) <= 0) {
			this.$range.$set(start, startOffset, end, endOffset)
		} else this.$range.$set(end, endOffset, start, startOffset)
	}

	containsNode(node: Node): boolean {
		return this.$range?.intersectsNode(node) ?? false
	}

	toString(): string {
		return this.$range?.toString() ?? ""
	}
}

export const NodeFilter = {
	FILTER_ACCEPT: 1,
	FILTER_REJECT: 2,
	FILTER_SKIP: 3,
	SHOW_ALL: 0xffffffff,
	SHOW_ELEMENT: 1,
	SHOW_TEXT: 4,
	SHOW_COMMENT: 128,
}

type FilterFunction = (node: Node) => number
type Filter = FilterFunction | { acceptNode: FilterFunction } | null

function shows(whatToShow: number, node: Node): boolean {
	return (whatToShow & (1 << (node.$type - 1))) !== 0
}

function applyFilter(node: Node, whatToShow: number, filter: Filter): number {
	if (!shows(whatToShow, node)) return NodeFilter.FILTER_SKIP
	if (!filter) return NodeFilter.FILTER_ACCEPT
	return typeof filter === "function" ? filter(node) : filter.acceptNode(node)
}

export class TreeWalker {
	currentNode: Node

	constructor(
		readonly root: Node,
		readonly whatToShow: number = NodeFilter.SHOW_ALL,
		readonly filter: Filter = null,
	) {
		this.currentNode = root
	}

	nextNode(): Node | null {
		let node: Node | null = this.currentNode
		let rejected = false
		while (node) {
			if (node.firstChild && !rejected) node = node.firstChild
			else {
				while (node && node !== this.root && !node.nextSibling) node = node.parentNode
				if (!node || node === this.root) return null
				node = node.nextSibling
			}
			if (!node) return null
			const verdict = this.$accept(node)
			rejected = verdict === NodeFilter.FILTER_REJECT
			if (verdict === NodeFilter.FILTER_ACCEPT) return this.$move(node)
		}
		return null
	}

	previousNode(): Node | null {
		let node: Node | null = this.currentNode
		while (node && node !== this.root) {
			let sibling: Node | null = node.previousSibling
			while (sibling) {
				node = sibling
				let verdict = this.$accept(node)
				while (verdict !== NodeFilter.FILTER_REJECT && node.lastChild) {
					node = node.lastChild
					verdict = this.$accept(node)
				}
				if (verdict === NodeFilter.FILTER_ACCEPT) return this.$move(node)
				sibling = node.previousSibling
			}
			const parent: Node | null = node.parentNode
			if (!parent) return null
			node = parent
			if (this.$accept(node) === NodeFilter.FILTER_ACCEPT) return this.$move(node)
		}
		return null
	}

	parentNode(): Node | null {
		let node: Node | null = this.currentNode
		while (node && node !== this.root) {
			node = node.parentNode
			if (node && this.$accept(node) === NodeFilter.FILTER_ACCEPT) return this.$move(node)
		}
		return null
	}

	firstChild(): Node | null {
		return this.$among(this.currentNode.firstChild, "nextSibling")
	}

	lastChild(): Node | null {
		return this.$among(this.currentNode.lastChild, "previousSibling")
	}

	nextSibling(): Node | null {
		return this.$among(this.currentNode.nextSibling, "nextSibling")
	}

	previousSibling(): Node | null {
		return this.$among(this.currentNode.previousSibling, "previousSibling")
	}

	$among(start: Node | null, direction: "nextSibling" | "previousSibling"): Node | null {
		for (let node = start; node; node = node[direction]) {
			if (this.$accept(node) === NodeFilter.FILTER_ACCEPT) return this.$move(node)
		}
		return null
	}

	$move(node: Node): Node {
		this.currentNode = node
		return node
	}

	$accept(node: Node): number {
		return applyFilter(node, this.whatToShow, this.filter)
	}
}

function after(node: Node, root: Node): Node | null {
	if (node.firstChild) return node.firstChild
	let current: Node | null = node
	while (current && current !== root) {
		if (current.nextSibling) return current.nextSibling
		current = current.parentNode
	}
	return null
}

function before(node: Node, root: Node): Node | null {
	if (node === root) return null
	let previous = node.previousSibling
	if (!previous) return node.parentNode
	while (previous.lastChild) previous = previous.lastChild
	return previous
}

/** Every node below `root` in document order, and `root` itself first. */
export class NodeIterator {
	referenceNode: Node
	pointerBeforeReferenceNode = true

	constructor(
		readonly root: Node,
		readonly whatToShow: number = NodeFilter.SHOW_ALL,
		readonly filter: Filter = null,
	) {
		this.referenceNode = root
	}

	nextNode(): Node | null {
		let node: Node | null = this.pointerBeforeReferenceNode
			? this.referenceNode
			: after(this.referenceNode, this.root)
		for (; node; node = after(node, this.root)) {
			if (this.$stopAt(node, false)) return node
		}
		return null
	}

	previousNode(): Node | null {
		let node: Node | null = this.pointerBeforeReferenceNode
			? before(this.referenceNode, this.root)
			: this.referenceNode
		for (; node; node = before(node, this.root)) {
			if (this.$stopAt(node, true)) return node
		}
		return null
	}

	detach(): void {}

	$stopAt(node: Node, before: boolean): boolean {
		if (applyFilter(node, this.whatToShow, this.filter) !== NodeFilter.FILTER_ACCEPT) return false
		this.referenceNode = node
		this.pointerBeforeReferenceNode = before
		return true
	}
}
