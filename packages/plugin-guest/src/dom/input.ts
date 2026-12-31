import type { DomEventInit } from "../host"
import { followDrag } from "./drag"
import {
	Element,
	HTMLInputElement,
	HTMLSelectElement,
	HTMLTextAreaElement,
	RenderedElement,
} from "./element"
import { Event, type EventInit, eventClasses, MouseEvent } from "./events"
import { findNode } from "./mutations"

const classByType: Record<string, keyof typeof eventClasses> = {
	auxclick: "MouseEvent",
	click: "MouseEvent",
	contextmenu: "MouseEvent",
	dblclick: "MouseEvent",
	mousedown: "MouseEvent",
	mouseenter: "MouseEvent",
	mouseleave: "MouseEvent",
	mousemove: "MouseEvent",
	mouseout: "MouseEvent",
	mouseover: "MouseEvent",
	mouseup: "MouseEvent",
	wheel: "WheelEvent",
	keydown: "KeyboardEvent",
	keyup: "KeyboardEvent",
	keypress: "KeyboardEvent",
	beforeinput: "InputEvent",
	input: "InputEvent",
	blur: "FocusEvent",
	focus: "FocusEvent",
	focusin: "FocusEvent",
	focusout: "FocusEvent",
	copy: "ClipboardEvent",
	cut: "ClipboardEvent",
	paste: "ClipboardEvent",
	submit: "SubmitEvent",
}

const nonBubbling = new Set([
	"blur",
	"error",
	"focus",
	"load",
	"mouseenter",
	"mouseleave",
	"pointerenter",
	"pointerleave",
	"scroll",
])

type EventConstructor = new (type: string, init?: EventInit) => Event

function eventClassFor(type: string): EventConstructor {
	const name = classByType[type]
	if (name) return eventClasses[name]
	if (type.startsWith("pointer")) return eventClasses.PointerEvent
	if (type.startsWith("touch")) return eventClasses.TouchEvent
	if (type.startsWith("composition")) return eventClasses.CompositionEvent
	return Event
}

/** What a plugin did with the last key that the host may send a form for. */
let lastEnter: { field: HTMLInputElement; event: Event } | null = null

/** The host sends the form without waiting, so what the plugin prevented is kept from it here. */
function isPrevented(type: string, target: ReturnType<typeof findNode>): boolean {
	if (type !== "submit") return false
	const enter = lastEnter
	lastEnter = null
	return enter?.event.defaultPrevented === true && target?.contains(enter.field) === true
}

/** Replays what the user did on the host's rendering of a node. */
export function dispatchHostEvent({
	type,
	node,
	value,
	revision,
	checked,
	selection,
	...init
}: DomEventInit): void {
	const target = findNode(node)
	if (followDrag(type, target, init as EventInit) || !target || isPrevented(type, target)) return
	if (value !== undefined) {
		if (target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement) {
			target.$value = target instanceof HTMLInputElement ? target.$sanitize(value) : value
			target.$revision = revision ?? target.$revision
		} else if (target instanceof HTMLSelectElement) target.value = value
	}
	if (selection && (target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement)) {
		const [start, end] = selection
		target.$selection = { start, end, direction: "none" }
	}
	if (checked !== undefined && target instanceof HTMLInputElement) target.$checked = checked
	if (target instanceof RenderedElement) {
		if (type === "focus") {
			target.$takeFocus()
			return
		}
		if (type === "blur") {
			target.$loseFocus()
			return
		}
	}
	if (type === "scroll" && target instanceof Element) {
		target.$scroll = { top: Number(init.scrollTop ?? 0), left: Number(init.scrollLeft ?? 0) }
	}
	const EventClass = eventClassFor(type)
	const event = new EventClass(type, {
		bubbles: !nonBubbling.has(type),
		cancelable: true,
		view: target.ownerDocument?.defaultView ?? null,
		...init,
	} as EventInit)
	if (type === "keydown" && init.key === "Enter") {
		lastEnter = target instanceof HTMLInputElement ? { field: target, event } : null
	}
	if (event instanceof MouseEvent && type === "click" && target instanceof RenderedElement) {
		target.$click(event)
	} else target.dispatchEvent(event)
}
