import type { Element } from "./element"
import type { Node } from "./node"

let treeVersion = 0

export function treeChanged(): void {
	treeVersion++
}

abstract class NodeCollection<Item extends Node> {
	readonly [index: number]: Item

	abstract $items(): Item[]

	get length(): number {
		return this.$items().length
	}

	item(index: number): Item | null {
		return this.$items()[index] ?? null
	}

	[Symbol.iterator](): IterableIterator<Item> {
		return this.$items()[Symbol.iterator]()
	}
}

export class NodeList<Item extends Node = Node> extends NodeCollection<Item> {
	constructor(readonly $read: () => Item[]) {
		super()
	}

	$items(): Item[] {
		return this.$read()
	}

	forEach(
		callback: (item: Item, index: number, list: NodeList<Item>) => void,
		context?: unknown,
	): void {
		this.$items().forEach((item, index) => {
			callback.call(context, item, index, this)
		})
	}

	entries(): IterableIterator<[number, Item]> {
		return this.$items().entries()
	}

	keys(): IterableIterator<number> {
		return this.$items().keys()
	}

	values(): IterableIterator<Item> {
		return this.$items().values()
	}
}

export class HTMLCollection extends NodeCollection<Element> {
	constructor(readonly $read: () => Element[]) {
		super()
	}

	$items(): Element[] {
		return this.$read()
	}

	namedItem(name: string): Element | null {
		return (
			this.$items().find((item) => item.id === name || item.getAttribute("name") === name) ?? null
		)
	}
}

const indexKey = /^(?:0|[1-9]\d*)$/

const liveHandler: ProxyHandler<NodeCollection<Node>> = {
	get(target, key) {
		if (typeof key === "string" && indexKey.test(key)) return target.$items()[Number(key)]
		const value = Reflect.get(target, key, target)
		return typeof value === "function" ? value.bind(target) : value
	},
	has(target, key) {
		if (typeof key === "string" && indexKey.test(key)) return Number(key) < target.length
		return Reflect.has(target, key)
	},
	ownKeys(target) {
		return [...target.$items().keys()].map(String)
	},
	getOwnPropertyDescriptor(target, key) {
		if (typeof key !== "string" || !indexKey.test(key)) return undefined
		const value = target.$items()[Number(key)]
		return value && { value, configurable: true, enumerable: true, writable: false }
	},
}

function cached<Item>(read: () => Item[]): () => Item[] {
	let version = -1
	let items: Item[] = []
	return () => {
		if (version !== treeVersion) {
			items = read()
			version = treeVersion
		}
		return items
	}
}

export function liveNodeList<Item extends Node>(read: () => Item[]): NodeList<Item> {
	return new Proxy(new NodeList(cached(read)), liveHandler as never)
}

export function liveCollection(read: () => Element[]): HTMLCollection {
	return new Proxy(new HTMLCollection(cached(read)), liveHandler as never)
}

export function staticNodeList<Item extends Node>(items: Item[]): NodeList<Item> {
	const list = new NodeList(() => items)
	for (let index = 0; index < items.length; index++) {
		Object.defineProperty(list, index, { value: items[index], enumerable: true })
	}
	return list
}
