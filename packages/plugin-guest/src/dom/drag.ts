import type { Element } from "./element"
import type { EventTarget } from "./events"
import { DragEvent, type EventInit, PointerEvent } from "./events"
import { Op, record } from "./mutations"
import type { Node } from "./node"

const FORMATS: Record<string, string> = { text: "text/plain", url: "text/uri-list" }

function formatOf(name: string): string {
	const lower = `${name}`.toLowerCase()
	return FORMATS[lower] ?? lower
}

class DataTransferItem {
	readonly kind = "string"

	constructor(
		readonly type: string,
		readonly $read: () => string,
	) {}

	getAsString(callback: ((data: string) => void) | null): void {
		if (callback) queueMicrotask(() => callback(this.$read()))
	}

	getAsFile(): null {
		return null
	}
}

export class DataTransfer {
	dropEffect = "none"
	effectAllowed = "uninitialized"
	readonly files: readonly unknown[] = []
	/** What a drop holds is a secret of the source until it is dropped. */
	$isOpen = true
	/** Only the source may put data in, while the drag starts. */
	$isWritable = true
	readonly #data = new Map<string, string>()

	get types(): string[] {
		return [...this.#data.keys()]
	}

	get items(): DataTransferItem[] {
		return this.types.map((type) => new DataTransferItem(type, () => this.getData(type)))
	}

	getData(format: string): string {
		return this.$isOpen ? (this.#data.get(formatOf(format)) ?? "") : ""
	}

	setData(format: string, data: string): void {
		if (this.$isWritable) this.#data.set(formatOf(format), `${data}`)
	}

	clearData(format?: string): void {
		if (!this.$isWritable) return
		if (format === undefined) this.#data.clear()
		else this.#data.delete(formatOf(format))
	}

	/** The app shows the dragged element itself. */
	setDragImage(): void {}
}

interface Drag {
	readonly source: Node
	readonly data: DataTransfer
	target: Node | null
	accepts: boolean
}

let drag: Drag | null = null

function fire(type: string, node: Node, data: DataTransfer, init: EventInit): boolean {
	const event = new DragEvent(type, {
		bubbles: true,
		cancelable: type !== "dragleave" && type !== "dragend",
		composed: true,
		view: node.ownerDocument?.defaultView ?? null,
		...init,
		dataTransfer: data,
	})
	node.dispatchEvent(event as unknown as Parameters<EventTarget["dispatchEvent"]>[0])
	return event.defaultPrevented
}

function start(source: Node, init: EventInit): void {
	const data = new DataTransfer()
	const isPrevented = fire("dragstart", source, data, init)
	data.$isOpen = data.$isWritable = false
	if (isPrevented) return
	drag = { source, data, target: null, accepts: false }
	record(Op.SetDragged, (source as Element).$id)
	source.dispatchEvent(new PointerEvent("pointercancel", { bubbles: true }))
}

function moveOver(drag: Drag, target: Node | null, init: EventInit): void {
	const { data, source, target: left } = drag
	fire("drag", source, data, init)
	if (target !== left) {
		if (target) fire("dragenter", target, data, { ...init, relatedTarget: left })
		if (left) fire("dragleave", left, data, { ...init, relatedTarget: target })
		drag.target = target
	}
	drag.accepts = false
	if (!target) return
	const allowed = data.effectAllowed
	data.dropEffect = allowed === "move" || allowed === "link" ? allowed : "copy"
	drag.accepts = fire("dragover", target, data, init) && data.dropEffect !== "none"
}

function end({ data, source, target, accepts }: Drag, isDropped: boolean, init: EventInit): void {
	if (isDropped && target && accepts) {
		data.$isOpen = true
		fire("drop", target, data, init)
		data.$isOpen = false
	} else {
		data.dropEffect = "none"
		if (target) fire("dragleave", target, data, init)
	}
	fire("dragend", source, data, init)
}

/**
 * Follows a drag that the user makes in the host's rendering. The host tells of its start, of the
 * element under the pointer and of its end, and only here is known what the plugin answers.
 * Returns whether the event needs nothing else, because the pointer is silent during a drag.
 */
export function followDrag(type: string, node: Node | null, init: EventInit): boolean {
	switch (type) {
		case "dragstart":
			if (node) start(node, init)
			return true
		case "dragover":
			if (drag) moveOver(drag, node, init)
			return true
		case "drag":
			if (drag) moveOver(drag, null, init)
			return true
		case "drop":
		case "dragend": {
			const ended = drag
			if (!ended) return true
			drag = null
			record(Op.SetDragged, 0)
			end(ended, type === "drop", init)
			return true
		}
		default:
			return drag !== null && /^(pointer|mouse|click|dblclick)/.test(type)
	}
}
