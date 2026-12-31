import { domInterfaces } from "../generated/names"
import { missingMemberTrap } from "../missing"
import { DOMException } from "./exception"

const knownMembers = new Map<string, Set<string>>()

function membersOf(name: string): Set<string> {
	const known = knownMembers.get(name)
	if (known) return known
	const [bases = "", own = ""] = domInterfaces[name] ?? []
	const members = new Set(own.split(" "))
	for (const base of bases.split(" ")) {
		if (base) for (const member of membersOf(base)) members.add(member)
	}
	knownMembers.set(name, members)
	return members
}

export const domTrap = missingMemberTrap((name, api) => membersOf(api).has(name))

const NONE = 0
const CAPTURING_PHASE = 1
const AT_TARGET = 2
const BUBBLING_PHASE = 3

export interface EventInit {
	bubbles?: boolean
	cancelable?: boolean
	composed?: boolean
	[property: string]: unknown
}

export class Event {
	static readonly NONE = NONE
	static readonly CAPTURING_PHASE = CAPTURING_PHASE
	static readonly AT_TARGET = AT_TARGET
	static readonly BUBBLING_PHASE = BUBBLING_PHASE

	type: string
	bubbles: boolean
	cancelable: boolean
	composed: boolean
	target: EventTarget | null = null
	currentTarget: EventTarget | null = null
	eventPhase = NONE
	defaultPrevented = false
	isTrusted = false
	timeStamp: number
	$stopped = false
	$stoppedImmediately = false
	/** Whether a listener threw. IndexedDB aborts the transaction then. */
	$threw = false
	$passive = false
	$path: EventTarget[] = []

	constructor(type: string, init: EventInit = {}) {
		this.type = `${type}`
		this.bubbles = init.bubbles === true
		this.cancelable = init.cancelable === true
		this.composed = init.composed === true
		this.timeStamp = Date.now()
	}

	get srcElement(): EventTarget | null {
		return this.target
	}

	get returnValue(): boolean {
		return !this.defaultPrevented
	}

	set returnValue(value: boolean) {
		if (!value) this.preventDefault()
	}

	get cancelBubble(): boolean {
		return this.$stopped
	}

	set cancelBubble(value: boolean) {
		if (value) this.$stopped = true
	}

	composedPath(): EventTarget[] {
		return [...this.$path]
	}

	preventDefault(): void {
		if (this.cancelable && !this.$passive) this.defaultPrevented = true
	}

	stopPropagation(): void {
		this.$stopped = true
	}

	stopImmediatePropagation(): void {
		this.$stopped = true
		this.$stoppedImmediately = true
	}

	initEvent(type: string, bubbles = false, cancelable = false): void {
		this.type = type
		this.bubbles = bubbles
		this.cancelable = cancelable
	}
}

type EventClass = new (type: string, init?: EventInit) => Event

/** Defines an event class whose extra fields are copied from its init with these defaults. */
function eventClass<Fields extends Record<string, unknown>>(
	Base: EventClass,
	fields: Fields,
): new (
	type: string,
	init?: EventInit,
) => Event & Fields {
	const names = Object.keys(fields)
	return class extends Base {
		constructor(type: string, init: EventInit = {}) {
			super(type, init)
			for (const name of names) {
				;(this as Record<string, unknown>)[name] = init[name] ?? fields[name]
			}
		}
	} as unknown as new (
		type: string,
		init?: EventInit,
	) => Event & Fields
}

export class CustomEvent extends eventClass(Event, { detail: null as unknown }) {
	initCustomEvent(type: string, bubbles = false, cancelable = false, detail: unknown = null): void {
		this.initEvent(type, bubbles, cancelable)
		this.detail = detail
	}
}

export class UIEvent extends eventClass(Event, { view: null as unknown, detail: 0 }) {}

const modifiers = { ctrlKey: false, shiftKey: false, altKey: false, metaKey: false }

abstract class ModifierEvent extends eventClass(UIEvent, modifiers) {
	getModifierState(key: string): boolean {
		if (key === "Control") return this.ctrlKey
		if (key === "Shift") return this.shiftKey
		if (key === "Alt") return this.altKey
		return key === "Meta" && this.metaKey
	}
}

const mouseFields = {
	button: 0,
	buttons: 0,
	clientX: 0,
	clientY: 0,
	pageX: 0,
	pageY: 0,
	screenX: 0,
	screenY: 0,
	offsetX: 0,
	offsetY: 0,
	movementX: 0,
	movementY: 0,
	relatedTarget: null as EventTarget | null,
}

export class MouseEvent extends eventClass(ModifierEvent as unknown as EventClass, {
	...modifiers,
	...mouseFields,
}) {
	get x(): number {
		return this.clientX
	}

	get y(): number {
		return this.clientY
	}

	get which(): number {
		return this.button + 1
	}

	initMouseEvent(type: string, bubbles = false, cancelable = false, view: unknown = null): void {
		this.initEvent(type, bubbles, cancelable)
		Object.assign(this, { view })
	}
}

export class PointerEvent extends eventClass(MouseEvent, {
	pointerId: 1,
	pointerType: "mouse",
	isPrimary: true,
	pressure: 0,
	width: 1,
	height: 1,
	tiltX: 0,
	tiltY: 0,
}) {}

export class WheelEvent extends eventClass(MouseEvent, {
	deltaX: 0,
	deltaY: 0,
	deltaZ: 0,
	deltaMode: 0,
}) {
	static readonly DOM_DELTA_PIXEL = 0
	static readonly DOM_DELTA_LINE = 1
	static readonly DOM_DELTA_PAGE = 2
}

export class DragEvent extends eventClass(MouseEvent, { dataTransfer: null as unknown }) {}

export class KeyboardEvent extends eventClass(ModifierEvent as unknown as EventClass, {
	...modifiers,
	key: "",
	code: "",
	location: 0,
	repeat: false,
	isComposing: false,
	keyCode: 0,
	charCode: 0,
	which: 0,
}) {}

export class FocusEvent extends eventClass(UIEvent, {
	relatedTarget: null as EventTarget | null,
}) {}
export class InputEvent extends eventClass(UIEvent, {
	data: null as string | null,
	inputType: "",
	isComposing: false,
}) {}
export class CompositionEvent extends eventClass(UIEvent, { data: "" }) {}
export class TouchEvent extends eventClass(UIEvent, {
	...modifiers,
	touches: [] as unknown[],
	targetTouches: [] as unknown[],
	changedTouches: [] as unknown[],
}) {}
export class ClipboardEvent extends eventClass(Event, { clipboardData: null as unknown }) {}
export class ErrorEvent extends eventClass(Event, {
	message: "",
	filename: "",
	lineno: 0,
	colno: 0,
	error: null as unknown,
}) {}
export class MessageEvent extends eventClass(Event, {
	data: null as unknown,
	origin: "",
	lastEventId: "",
	source: null as unknown,
	ports: [] as unknown[],
}) {}
export class ProgressEvent extends eventClass(Event, {
	lengthComputable: false,
	loaded: 0,
	total: 0,
}) {}
export class PromiseRejectionEvent extends eventClass(Event, {
	promise: null as unknown,
	reason: null as unknown,
}) {}
export class HashChangeEvent extends eventClass(Event, { oldURL: "", newURL: "" }) {}
export class PopStateEvent extends eventClass(Event, { state: null as unknown }) {}
export class StorageEvent extends eventClass(Event, {
	key: null as string | null,
	oldValue: null as string | null,
	newValue: null as string | null,
	url: "",
}) {}
export class AnimationEvent extends eventClass(Event, {
	animationName: "",
	elapsedTime: 0,
	pseudoElement: "",
}) {}
export class TransitionEvent extends eventClass(Event, {
	propertyName: "",
	elapsedTime: 0,
	pseudoElement: "",
}) {}
export class SubmitEvent extends eventClass(Event, { submitter: null as unknown }) {}

export const eventClasses = {
	Event,
	CustomEvent,
	UIEvent,
	MouseEvent,
	PointerEvent,
	WheelEvent,
	DragEvent,
	KeyboardEvent,
	FocusEvent,
	InputEvent,
	CompositionEvent,
	TouchEvent,
	ClipboardEvent,
	ErrorEvent,
	MessageEvent,
	ProgressEvent,
	PromiseRejectionEvent,
	HashChangeEvent,
	PopStateEvent,
	StorageEvent,
	AnimationEvent,
	TransitionEvent,
	SubmitEvent,
}

type ListenerCallback =
	| ((this: unknown, event: Event) => unknown)
	| { handleEvent(event: Event): unknown }

interface Listener {
	callback: ListenerCallback
	capture: boolean
	once: boolean
	passive: boolean
	removed: boolean
}

export interface ListenerOptions {
	capture?: boolean
	once?: boolean
	passive?: boolean
	signal?: { aborted: boolean; addEventListener(type: string, callback: () => void): void }
}

export let reportListenerError: (error: unknown) => void = () => {}

export function setListenerErrorReporter(report: (error: unknown) => void): void {
	reportListenerError = report
}

let currentEvent: Event | undefined

/** What `window.event` reads: the event that listeners are getting now. */
export function getCurrentEvent(): Event | undefined {
	return currentEvent
}

export class EventTarget {
	$listeners: Map<string, Listener[]> | null = null
	$handlers: Map<string, unknown> | null = null

	addEventListener(
		type: string,
		callback: ListenerCallback | null,
		options: boolean | ListenerOptions = false,
	): void {
		if (!callback) return
		const settings = typeof options === "boolean" ? { capture: options } : (options ?? {})
		const capture = settings.capture === true
		if (settings.signal?.aborted) return
		this.$listeners ??= new Map()
		let listeners = this.$listeners.get(type)
		if (!listeners) {
			listeners = []
			this.$listeners.set(type, listeners)
			this.$listenersChanged(type, true)
		} else if (
			listeners.some((listener) => listener.callback === callback && listener.capture === capture)
		) {
			return
		}
		listeners.push({
			callback,
			capture,
			once: settings.once === true,
			passive: settings.passive === true,
			removed: false,
		})
		settings.signal?.addEventListener("abort", () =>
			this.removeEventListener(type, callback, capture),
		)
	}

	removeEventListener(
		type: string,
		callback: ListenerCallback | null,
		options: boolean | ListenerOptions = false,
	): void {
		const listeners = this.$listeners?.get(type)
		if (!listeners) return
		const capture = typeof options === "boolean" ? options : options?.capture === true
		const index = listeners.findIndex(
			(listener) => listener.callback === callback && listener.capture === capture,
		)
		if (index === -1) return
		const [listener] = listeners.splice(index, 1)
		if (listener) listener.removed = true
		if (listeners.length === 0) {
			this.$listeners?.delete(type)
			this.$listenersChanged(type, false)
		}
	}

	dispatchEvent(event: Event): boolean {
		const outer = currentEvent
		currentEvent = event
		try {
			return this.$propagate(event)
		} finally {
			currentEvent = outer
		}
	}

	$propagate(event: Event): boolean {
		if (!(event instanceof Event)) {
			throw new TypeError("dispatchEvent needs an Event")
		}
		if (event.eventPhase !== NONE) {
			throw new DOMException("The event is already being dispatched", "InvalidStateError")
		}
		const path = this.$eventPath()
		event.target = this
		event.$path = path
		event.$stopped = false
		event.$stoppedImmediately = false
		for (let index = path.length - 1; index > 0 && !event.$stopped; index--) {
			event.eventPhase = CAPTURING_PHASE
			path[index]?.$invoke(event, true)
		}
		if (!event.$stopped) {
			event.eventPhase = AT_TARGET
			this.$invoke(event, true)
			if (!event.$stoppedImmediately) this.$invoke(event, false)
		}
		if (event.bubbles) {
			for (let index = 1; index < path.length && !event.$stopped; index++) {
				event.eventPhase = BUBBLING_PHASE
				path[index]?.$invoke(event, false)
			}
		}
		event.eventPhase = NONE
		event.currentTarget = null
		return !event.defaultPrevented
	}

	$eventPath(): EventTarget[] {
		return [this]
	}

	$listenersChanged(_type: string, _listening: boolean): void {}

	$invoke(event: Event, capture: boolean): void {
		const listeners = this.$listeners?.get(event.type)
		if (!listeners) return
		event.currentTarget = this
		for (const listener of [...listeners]) {
			if (listener.removed || listener.capture !== capture) continue
			if (listener.once) this.removeEventListener(event.type, listener.callback, capture)
			event.$passive = listener.passive
			try {
				if (typeof listener.callback === "function") listener.callback.call(this, event)
				else listener.callback.handleEvent(event)
			} catch (error) {
				event.$threw = true
				reportListenerError(error)
			}
			event.$passive = false
			if (event.$stoppedImmediately) return
		}
	}
}

Object.setPrototypeOf(EventTarget.prototype, domTrap)

/** Defines `onclick`-style properties that register one replaceable listener each. */
export function defineEventHandlers(prototype: object, types: readonly string[]): void {
	for (const type of types) {
		Object.defineProperty(prototype, `on${type}`, {
			configurable: true,
			enumerable: true,
			get(this: EventTarget) {
				return this.$handlers?.get(type) ?? null
			},
			set(this: EventTarget, handler: unknown) {
				this.$handlers ??= new Map()
				const existed = this.$handlers.has(type)
				if (typeof handler !== "function") {
					if (existed) this.$handlers.set(type, null)
					return
				}
				this.$handlers.set(type, handler)
				if (existed) return
				this.addEventListener(type, (event) => {
					const current = this.$handlers?.get(type)
					if (typeof current !== "function") return
					if (current.call(this, event) === false) event.preventDefault()
				})
			},
		})
	}
}

/** A screen without touch has no such handlers, and libraries ask for them to tell. */
export const touchEventTypes = ["touchcancel", "touchend", "touchmove", "touchstart"]

export const elementEventTypes =
	"abort animationend animationiteration animationstart auxclick beforeinput blur cancel canplay change click close contextmenu copy cut dblclick drag dragend dragenter dragleave dragover dragstart drop ended error focus focusin focusout gotpointercapture input invalid keydown keypress keyup load loadeddata loadedmetadata loadstart lostpointercapture mousedown mouseenter mouseleave mousemove mouseout mouseover mouseup paste pause play playing pointercancel pointerdown pointerenter pointerleave pointermove pointerout pointerover pointerup progress reset resize scroll select selectionchange selectstart submit timeupdate toggle transitionend volumechange wheel".split(
		" ",
	)
