import { liveNodeList, type NodeList, treeChanged } from "./collections"
import type { Document } from "./document"
import type { Element } from "./element"
import { EventTarget } from "./events"
import { DOMException } from "./exception"
import { connectNode, disconnectNode, Op, record } from "./mutations"
import { hasMutationObservers, queueMutation } from "./observers"

export const ELEMENT_NODE = 1
export const TEXT_NODE = 3
export const COMMENT_NODE = 8
export const DOCUMENT_NODE = 9
export const DOCUMENT_TYPE_NODE = 10
export const DOCUMENT_FRAGMENT_NODE = 11

const DOCUMENT_POSITION_DISCONNECTED = 1
const DOCUMENT_POSITION_PRECEDING = 2
const DOCUMENT_POSITION_FOLLOWING = 4
const DOCUMENT_POSITION_CONTAINS = 8
const DOCUMENT_POSITION_CONTAINED_BY = 16

let currentDocument: Document

export function setCurrentDocument(document: Document): void {
	currentDocument = document
}

export function getCurrentDocument(): Document {
	return currentDocument
}

/** What waits for the end of an insertion, because it can change the tree. */
const whenInserted: (() => void)[] = []

export function afterInsertion(run: () => void): void {
	whenInserted.push(run)
}

export abstract class Node extends EventTarget {
	static readonly ELEMENT_NODE = ELEMENT_NODE
	static readonly TEXT_NODE = TEXT_NODE
	static readonly COMMENT_NODE = COMMENT_NODE
	static readonly DOCUMENT_NODE = DOCUMENT_NODE
	static readonly DOCUMENT_TYPE_NODE = DOCUMENT_TYPE_NODE
	static readonly DOCUMENT_FRAGMENT_NODE = DOCUMENT_FRAGMENT_NODE
	static readonly DOCUMENT_POSITION_DISCONNECTED = DOCUMENT_POSITION_DISCONNECTED
	static readonly DOCUMENT_POSITION_PRECEDING = DOCUMENT_POSITION_PRECEDING
	static readonly DOCUMENT_POSITION_FOLLOWING = DOCUMENT_POSITION_FOLLOWING
	static readonly DOCUMENT_POSITION_CONTAINS = DOCUMENT_POSITION_CONTAINS
	static readonly DOCUMENT_POSITION_CONTAINED_BY = DOCUMENT_POSITION_CONTAINED_BY

	abstract readonly $type: number
	abstract readonly $nodeName: string

	$parent: Node | null = null
	$previous: Node | null = null
	$next: Node | null = null
	$first: Node | null = null
	$last: Node | null = null
	$id = 0
	$connected = false
	$childNodes: NodeList | null = null
	$inserted: (() => void)[] | null = null

	get nodeType(): number {
		return this.$type
	}

	get nodeName(): string {
		return this.$nodeName
	}

	get parentNode(): Node | null {
		return this.$parent
	}

	get previousSibling(): Node | null {
		return this.$previous
	}

	get nextSibling(): Node | null {
		return this.$next
	}

	get firstChild(): Node | null {
		return this.$first
	}

	get lastChild(): Node | null {
		return this.$last
	}

	get childNodes(): NodeList {
		this.$childNodes ??= liveNodeList(() => this.$children())
		return this.$childNodes
	}

	get parentElement(): Element | null {
		return this.parentNode?.$type === ELEMENT_NODE ? (this.parentNode as Element) : null
	}

	get ownerDocument(): Document | null {
		return this.$type === DOCUMENT_NODE ? null : currentDocument
	}

	get isConnected(): boolean {
		return this.$connected
	}

	get baseURI(): string {
		return currentDocument.URL
	}

	get nodeValue(): string | null {
		return null
	}

	set nodeValue(_value: string | null) {}

	get textContent(): string | null {
		let text = ""
		for (let child = this.$first; child; child = child.$next) {
			if (child.$type !== COMMENT_NODE) text += child.textContent ?? ""
		}
		return text
	}

	set textContent(value: string | null) {
		const only = this.firstChild
		if (only && only === this.lastChild && only.$type === TEXT_NODE && value) {
			only.nodeValue = value
			return
		}
		this.$removeChildren()
		if (value !== null && value !== undefined && value !== "") {
			this.appendChild(currentDocument.createTextNode(value))
		}
	}

	hasChildNodes(): boolean {
		return this.firstChild !== null
	}

	getRootNode(): Node {
		let root: Node = this
		while (root.parentNode) root = root.parentNode
		return root
	}

	contains(other: Node | null): boolean {
		for (let node = other; node; node = node.$parent) {
			if (node === this) return true
		}
		return false
	}

	appendChild<Child extends Node>(child: Child): Child {
		return this.insertBefore(child, null)
	}

	insertBefore<Child extends Node>(child: Child, reference: Node | null = null): Child {
		if (!(child instanceof Node)) throw new TypeError("insertBefore needs a Node")
		if (reference && reference.parentNode !== this) {
			throw new DOMException("The reference node is not a child of this node", "NotFoundError")
		}
		if (this.$type === TEXT_NODE || this.$type === COMMENT_NODE || child.contains(this)) {
			throw new DOMException("The node cannot be inserted here", "HierarchyRequestError")
		}
		if (child.$type === DOCUMENT_FRAGMENT_NODE) {
			for (const node of child.$children()) this.$insert(node, reference)
			return child
		}
		this.$insert(child, reference === child ? child.nextSibling : reference)
		return child
	}

	replaceChild<Child extends Node>(child: Node, replaced: Child): Child {
		if (replaced.parentNode !== this) {
			throw new DOMException("The replaced node is not a child of this node", "NotFoundError")
		}
		if (child !== replaced) this.insertBefore(child, replaced)
		if (replaced.parentNode === this && child !== replaced) this.removeChild(replaced)
		return replaced
	}

	removeChild<Child extends Node>(child: Child): Child {
		if (child?.parentNode !== this) {
			throw new DOMException("The node is not a child of this node", "NotFoundError")
		}
		const { previousSibling, nextSibling } = child
		this.$unlink(child)
		if (child.$connected) {
			if (child.$type !== COMMENT_NODE) record(Op.Remove, child.$id)
			child.$disconnect()
		}
		if (hasMutationObservers()) {
			queueMutation({
				type: "childList",
				target: this,
				removedNodes: [child],
				previousSibling,
				nextSibling,
			})
		}
		return child
	}

	remove(): void {
		this.parentNode?.removeChild(this)
	}

	before(...nodes: (Node | string)[]): void {
		const parent = this.parentNode
		if (parent) for (const node of nodes) parent.insertBefore(toNode(node), this)
	}

	after(...nodes: (Node | string)[]): void {
		const parent = this.parentNode
		const reference = this.nextSibling
		if (parent) for (const node of nodes) parent.insertBefore(toNode(node), reference)
	}

	replaceWith(...nodes: (Node | string)[]): void {
		const parent = this.parentNode
		if (!parent) return
		const reference = this.nextSibling
		parent.removeChild(this)
		for (const node of nodes) parent.insertBefore(toNode(node), reference)
	}

	append(...nodes: (Node | string)[]): void {
		for (const node of nodes) this.appendChild(toNode(node))
	}

	prepend(...nodes: (Node | string)[]): void {
		const reference = this.firstChild
		for (const node of nodes) this.insertBefore(toNode(node), reference)
	}

	replaceChildren(...nodes: (Node | string)[]): void {
		this.$removeChildren()
		this.append(...nodes)
	}

	normalize(): void {
		for (const child of this.$children()) {
			if (child.$type !== TEXT_NODE) {
				child.normalize()
				continue
			}
			if (!child.nodeValue) {
				this.removeChild(child)
				continue
			}
			const previous = child.previousSibling
			if (previous?.$type === TEXT_NODE) {
				previous.nodeValue = `${previous.nodeValue}${child.nodeValue}`
				this.removeChild(child)
			}
		}
	}

	isSameNode(other: Node | null): boolean {
		return this === other
	}

	isEqualNode(other: Node | null): boolean {
		if (!other || other.$type !== this.$type || other.nodeName !== this.nodeName) return false
		if (!this.$equals(other)) return false
		let left = this.firstChild
		let right = other.firstChild
		while (left && right) {
			if (!left.isEqualNode(right)) return false
			left = left.nextSibling
			right = right.nextSibling
		}
		return left === right
	}

	compareDocumentPosition(other: Node): number {
		if (other === this) return 0
		if (this.contains(other)) {
			return DOCUMENT_POSITION_CONTAINED_BY | DOCUMENT_POSITION_FOLLOWING
		}
		if (other.contains(this)) return DOCUMENT_POSITION_CONTAINS | DOCUMENT_POSITION_PRECEDING
		if (other.getRootNode() !== this.getRootNode()) return DOCUMENT_POSITION_DISCONNECTED
		const ancestors = new Map<Node, Node>()
		for (let node: Node = this; node.$parent; node = node.$parent) {
			ancestors.set(node.$parent, node)
		}
		let branch = other
		while (branch.parentNode && !ancestors.has(branch.parentNode)) branch = branch.parentNode
		const mine = branch.parentNode && ancestors.get(branch.parentNode)
		for (let node = mine; node; node = node.$next) {
			if (node === branch) return DOCUMENT_POSITION_FOLLOWING
		}
		return DOCUMENT_POSITION_PRECEDING
	}

	cloneNode(deep = false): Node {
		const clone = this.$clone()
		if (deep) {
			for (let child = this.$first; child; child = child.$next) {
				clone.appendChild(child.cloneNode(true))
			}
		}
		return clone
	}

	abstract $clone(): Node

	$equals(_other: Node): boolean {
		return true
	}

	/** Sends this node's creation to the host. Nodes the host never draws send nothing. */
	$recordCreation(_parentId: number, _beforeId: number): void {}

	$children(): Node[] {
		const children: Node[] = []
		for (let child = this.$first; child; child = child.$next) children.push(child)
		return children
	}

	$removeChildren(): void {
		while (this.firstChild) this.removeChild(this.firstChild)
	}

	override $eventPath(): EventTarget[] {
		const path: EventTarget[] = []
		for (let node: Node | null = this; node; node = node.$parent) path.push(node)
		const root = path[path.length - 1]
		if (root === currentDocument) path.push(currentDocument.$window)
		return path
	}

	override $listenersChanged(type: string, listening: boolean): void {
		if (this.$connected) record(listening ? Op.Listen : Op.Unlisten, this.$id, type)
	}

	$insert(child: Node, reference: Node | null): void {
		const wasConnected = child.$connected
		const oldParent = child.parentNode
		if (oldParent) {
			if (this.$connected && wasConnected) oldParent.$unlink(child)
			else oldParent.removeChild(child)
		}
		this.$link(child, reference)
		if (this.$connected) {
			const beforeId = drawnIdFrom(reference)
			if (child.$connected) {
				if (child.$type !== COMMENT_NODE) record(Op.Move, child.$id, this.$id, beforeId)
			} else {
				child.$connect(this.$id, beforeId)
			}
		}
		for (const run of whenInserted.splice(0)) run()
		if (hasMutationObservers()) {
			queueMutation({
				type: "childList",
				target: this,
				addedNodes: [child],
				previousSibling: child.previousSibling,
				nextSibling: reference,
			})
		}
	}

	/** Runs when a child came or left, or when the text of one changed. */
	$contentChanged(): void {}

	$link(child: Node, reference: Node | null): void {
		const previous = reference ? reference.$previous : this.$last
		child.$parent = this
		child.$previous = previous
		child.$next = reference
		if (previous) previous.$next = child
		else this.$first = child
		if (reference) reference.$previous = child
		else this.$last = child
		treeChanged()
		this.$contentChanged()
	}

	$unlink(child: Node): void {
		const { $previous, $next } = child
		if ($previous) $previous.$next = $next
		else this.$first = $next
		if ($next) $next.$previous = $previous
		else this.$last = $previous
		child.$parent = null
		child.$previous = null
		child.$next = null
		treeChanged()
		this.$contentChanged()
	}

	$connect(parentId: number, beforeId: number): void {
		this.$id = connectNode(this)
		this.$connected = true
		this.$recordCreation(parentId, beforeId)
		if (this.$listeners) {
			for (const type of this.$listeners.keys()) record(Op.Listen, this.$id, type)
		}
		for (let child = this.$first; child; child = child.$next) child.$connect(this.$id, 0)
		if (this.$inserted) for (const callback of [...this.$inserted]) callback()
	}

	$disconnect(): void {
		disconnectNode(this.$id)
		this.$connected = false
		this.$id = 0
		for (let child = this.$first; child; child = child.$next) child.$disconnect()
	}
}

for (const [name, value] of Object.entries({
	ELEMENT_NODE,
	TEXT_NODE,
	COMMENT_NODE,
	DOCUMENT_NODE,
	DOCUMENT_TYPE_NODE,
	DOCUMENT_FRAGMENT_NODE,
	DOCUMENT_POSITION_DISCONNECTED,
	DOCUMENT_POSITION_PRECEDING,
	DOCUMENT_POSITION_FOLLOWING,
	DOCUMENT_POSITION_CONTAINS,
	DOCUMENT_POSITION_CONTAINED_BY,
})) {
	Object.defineProperty(Node.prototype, name, { value })
}

function toNode(value: Node | string): Node {
	return value instanceof Node ? value : currentDocument.createTextNode(`${value}`)
}

/** The host never learns about comments, so a position before one is a position before the next node. */
function drawnIdFrom(reference: Node | null): number {
	let node = reference
	while (node && node.$type === COMMENT_NODE) node = node.nextSibling
	return node ? node.$id : 0
}

export abstract class CharacterData extends Node {
	$data: string

	constructor(data = "") {
		super()
		this.$data = `${data}`
	}

	get data(): string {
		return this.$data
	}

	set data(value: string) {
		const oldValue = this.$data
		this.$data = value === null ? "" : `${value}`
		if (this.$connected && this.$type === TEXT_NODE) {
			record(Op.SetText, this.$id, this.$data)
		}
		this.$parent?.$contentChanged()
		if (hasMutationObservers()) queueMutation({ type: "characterData", target: this, oldValue })
	}

	get length(): number {
		return this.$data.length
	}

	override get nodeValue(): string {
		return this.$data
	}

	override set nodeValue(value: string | null) {
		this.data = value ?? ""
	}

	override get textContent(): string {
		return this.$data
	}

	override set textContent(value: string | null) {
		this.data = value ?? ""
	}

	get previousElementSibling(): Element | null {
		return siblingElement(this, "previousSibling")
	}

	get nextElementSibling(): Element | null {
		return siblingElement(this, "nextSibling")
	}

	substringData(offset: number, count: number): string {
		return this.$data.slice(offset, offset + count)
	}

	appendData(data: string): void {
		this.data += data
	}

	insertData(offset: number, data: string): void {
		this.replaceData(offset, 0, data)
	}

	deleteData(offset: number, count: number): void {
		this.replaceData(offset, count, "")
	}

	replaceData(offset: number, count: number, data: string): void {
		this.data = this.$data.slice(0, offset) + data + this.$data.slice(offset + count)
	}

	override $equals(other: Node): boolean {
		return (other as CharacterData).$data === this.$data
	}
}

export function siblingElement(
	node: Node,
	direction: "previousSibling" | "nextSibling",
): Element | null {
	let sibling = node[direction]
	while (sibling && sibling.$type !== ELEMENT_NODE) sibling = sibling[direction]
	return sibling as Element | null
}

export class Text extends CharacterData {
	readonly $type = TEXT_NODE

	get $nodeName(): string {
		return "#text"
	}

	get wholeText(): string {
		let first: Node = this
		while (first.previousSibling?.$type === TEXT_NODE) first = first.previousSibling
		let text = ""
		for (let node: Node | null = first; node?.$type === TEXT_NODE; node = node.$next) {
			text += node.nodeValue
		}
		return text
	}

	splitText(offset: number): Text {
		const rest = new Text(this.$data.slice(offset))
		this.data = this.$data.slice(0, offset)
		this.parentNode?.insertBefore(rest, this.nextSibling)
		return rest
	}

	override $clone(): Text {
		return new Text(this.$data)
	}

	override $recordCreation(parentId: number, beforeId: number): void {
		record(Op.Text, this.$id, parentId, beforeId, this.$data)
	}
}

export class Comment extends CharacterData {
	readonly $type = COMMENT_NODE

	get $nodeName(): string {
		return "#comment"
	}

	override $clone(): Comment {
		return new Comment(this.$data)
	}

	override $connect(): void {
		this.$connected = true
		if (this.$inserted) for (const callback of [...this.$inserted]) callback()
	}

	override $disconnect(): void {
		this.$connected = false
	}

	override $listenersChanged(): void {}
}

export class DocumentType extends Node {
	readonly $type = DOCUMENT_TYPE_NODE

	constructor(readonly name = "html") {
		super()
	}

	get $nodeName(): string {
		return this.name
	}

	override $clone(): DocumentType {
		return new DocumentType(this.name)
	}
}
