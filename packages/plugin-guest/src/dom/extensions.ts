import type { Document } from "./document"
import { Element, HTMLElement, type HTMLInputElement, SVG_NAMESPACE, SVGElement } from "./element"
import { Event, type EventTarget, type ListenerOptions, MouseEvent, UIEvent } from "./events"
import { getCurrentDocument, Node } from "./node"
import { DocumentFragment, ParentNode } from "./parent"
import { matches } from "./selectors"
import { splitTokens } from "./tokens"

type AttributeValue = string | number | boolean | null

interface ElementInfo {
	cls?: string | string[]
	text?: string | DocumentFragment
	attr?: Record<string, AttributeValue>
	title?: string
	parent?: Node
	value?: string
	type?: string
	prepend?: boolean
	placeholder?: string
	href?: string
}

type ElementCallback = (element: Element) => void

interface Delegate {
	selector: string
	listener: (event: Event, target: Element) => unknown
	options?: boolean | ListenerOptions
	callback: (event: Event) => void
}

type DelegatingTarget = EventTarget & { _EVENTS?: Record<string, Delegate[]> }

function setAttribute(element: Element, name: string, value: AttributeValue): void {
	if (value === null || value === undefined || value === false) element.removeAttribute(name)
	else element.setAttribute(name, value === true ? "" : value)
}

function build(
	element: Element,
	parent: Node | null,
	options: ElementInfo | string | undefined,
	callback: ElementCallback | undefined,
): Element {
	const info: ElementInfo = typeof options === "string" ? { cls: options } : (options ?? {})
	if (info.cls) element.className = Array.isArray(info.cls) ? info.cls.join(" ") : info.cls
	if (info.text !== undefined && info.text !== null) setText(element, info.text)
	if (info.attr)
		for (const [name, value] of Object.entries(info.attr)) setAttribute(element, name, value)
	if (info.title !== undefined) element.setAttribute("title", info.title)
	if (info.type !== undefined) element.setAttribute("type", info.type)
	if (info.value !== undefined) (element as HTMLInputElement).value = info.value
	if (info.placeholder !== undefined) element.setAttribute("placeholder", info.placeholder)
	if (info.href !== undefined) element.setAttribute("href", info.href)
	callback?.(element)
	const container = info.parent ?? parent
	if (container) container.insertBefore(element, info.prepend ? container.firstChild : null)
	return element
}

function setText(element: Node, text: string | DocumentFragment): void {
	if (text instanceof DocumentFragment) {
		element.$removeChildren()
		element.appendChild(text)
	} else element.textContent = `${text ?? ""}`
}

export function createHtml(
	tag: string,
	options?: ElementInfo | string,
	callback?: ElementCallback,
	parent: Node | null = null,
): Element {
	return build(getCurrentDocument().createElement(tag), parent, options, callback)
}

function createSvg(
	tag: string,
	options?: ElementInfo | string,
	callback?: ElementCallback,
	parent: Node | null = null,
): Element {
	return build(getCurrentDocument().createElementNS(SVG_NAMESPACE, tag), parent, options, callback)
}

function extend(prototype: object, members: object): void {
	for (const [name, descriptor] of Object.entries(Object.getOwnPropertyDescriptors(members))) {
		Object.defineProperty(prototype, name, { ...descriptor, enumerable: false })
	}
}

/** Installs the DOM helpers that Obsidian declares as global interface extensions. */
export function installDomExtensions(document: Document): void {
	const currentWindow = () => document.defaultView

	extend(Node.prototype, {
		detach(this: Node) {
			this.remove()
		},
		empty(this: Node) {
			this.$removeChildren()
		},
		insertAfter(this: Node, node: Node, child: Node | null) {
			return this.insertBefore(node, child ? child.nextSibling : this.firstChild)
		},
		indexOf(this: Node, other: Node) {
			return this.$children().indexOf(other)
		},
		setChildrenInPlace(this: Node, children: Node[]) {
			const wanted = new Set(children)
			for (const child of this.$children()) if (!wanted.has(child)) this.removeChild(child)
			let reference = this.firstChild
			for (const child of children) {
				if (child === reference) reference = reference.nextSibling
				else this.insertBefore(child, reference)
			}
		},
		appendText(this: Node, text: string) {
			this.appendChild(document.createTextNode(text))
		},
		instanceOf(this: Node, type: abstract new () => unknown) {
			return this instanceof type
		},
		get doc() {
			return document
		},
		get win() {
			return currentWindow()
		},
		get constructorWin() {
			return currentWindow()
		},
		createEl(this: Node, tag: string, options?: ElementInfo | string, callback?: ElementCallback) {
			return createHtml(tag, options, callback, this)
		},
		createDiv(this: Node, options?: ElementInfo | string, callback?: ElementCallback) {
			return createHtml("div", options, callback, this)
		},
		createSpan(this: Node, options?: ElementInfo | string, callback?: ElementCallback) {
			return createHtml("span", options, callback, this)
		},
		createSvg(this: Node, tag: string, options?: ElementInfo | string, callback?: ElementCallback) {
			return createSvg(tag, options, callback, this)
		},
	})

	extend(ParentNode.prototype, {
		find(this: ParentNode, selector: string) {
			return this.querySelector(selector)
		},
		findAll(this: ParentNode, selector: string) {
			return [...this.querySelectorAll(selector)]
		},
	})

	extend(Element.prototype, {
		getText(this: Element) {
			return this.textContent ?? ""
		},
		setText(this: Element, text: string | DocumentFragment) {
			setText(this, text)
		},
		addClass(this: Element, ...classes: string[]) {
			this.classList.add(...classes.flatMap(splitTokens))
		},
		addClasses(this: Element, classes: string[]) {
			this.classList.add(...classes.flatMap(splitTokens))
		},
		removeClass(this: Element, ...classes: string[]) {
			this.classList.remove(...classes.flatMap(splitTokens))
		},
		removeClasses(this: Element, classes: string[]) {
			this.classList.remove(...classes.flatMap(splitTokens))
		},
		toggleClass(this: Element, classes: string | string[], value: boolean) {
			const names = (Array.isArray(classes) ? classes : [classes]).flatMap(splitTokens)
			if (value) this.classList.add(...names)
			else this.classList.remove(...names)
		},
		hasClass(this: Element, name: string) {
			return this.classList.contains(name)
		},
		setAttr(this: Element, name: string, value: AttributeValue) {
			setAttribute(this, name, value)
		},
		setAttrs(this: Element, attributes: Record<string, AttributeValue>) {
			for (const [name, value] of Object.entries(attributes)) setAttribute(this, name, value)
		},
		getAttr(this: Element, name: string) {
			return this.getAttribute(name)
		},
		matchParent(this: Element, selector: string, lastParent?: Element) {
			for (let element: Element | null = this; element; element = element.parentElement) {
				if (matches(element, selector)) return element
				if (element === lastParent) return null
			}
			return null
		},
		getCssPropertyValue(this: Element, property: string) {
			const window = currentWindow() as {
				getComputedStyle(element: Element): { getPropertyValue(name: string): string }
			}
			return window.getComputedStyle(this).getPropertyValue(property).trim()
		},
		isActiveElement(this: Element) {
			return document.activeElement === this
		},
		findAllSelf(this: Element, selector: string) {
			const inside = [...this.querySelectorAll(selector)]
			return this.matches(selector) ? [this, ...inside] : inside
		},
	})

	const styling = {
		setCssStyles(this: Element, styles: Record<string, string>) {
			for (const [name, value] of Object.entries(styles)) this.style.setProperty(name, value)
		},
		setCssProps(this: Element, properties: Record<string, string>) {
			for (const [name, value] of Object.entries(properties)) this.style.setProperty(name, value)
		},
	}
	extend(SVGElement.prototype, styling)
	extend(HTMLElement.prototype, {
		...styling,
		show(this: HTMLElement) {
			this.style.setProperty("display", null)
		},
		hide(this: HTMLElement) {
			this.style.setProperty("display", "none")
		},
		toggle(this: HTMLElement, show: boolean) {
			this.style.setProperty("display", show ? null : "none")
		},
		toggleVisibility(this: HTMLElement, visible: boolean) {
			this.style.setProperty("visibility", visible ? null : "hidden")
		},
		isShown(this: HTMLElement) {
			if (!this.isConnected) return false
			for (let element: Element | null = this; element; element = element.parentElement) {
				if (element.style.getPropertyValue("display") === "none") return false
			}
			return true
		},
		get innerWidth() {
			return (this as unknown as HTMLElement).clientWidth
		},
		get innerHeight() {
			return (this as unknown as HTMLElement).clientHeight
		},
		onClickEvent(
			this: HTMLElement,
			listener: (event: MouseEvent) => unknown,
			options?: boolean | ListenerOptions,
		) {
			this.addEventListener("click", listener as never, options)
			this.addEventListener("auxclick", listener as never, options)
		},
		onNodeInserted(this: HTMLElement, listener: () => unknown, once = false) {
			this.$inserted ??= []
			const callbacks = this.$inserted
			const remove = () => {
				const index = callbacks.indexOf(run)
				if (index !== -1) callbacks.splice(index, 1)
			}
			const run = () => {
				if (once) remove()
				listener()
			}
			callbacks.push(run)
			// Plugins ask from an effect, when the element is there already, and wait for the call.
			if (this.$connected) {
				queueMicrotask(() => {
					if (this.$connected && callbacks.includes(run)) run()
				})
			}
			return remove
		},
		onWindowMigrated() {
			return () => {}
		},
		trigger(this: HTMLElement, type: string) {
			this.dispatchEvent(
				type === "click"
					? new MouseEvent(type, { bubbles: true, cancelable: true })
					: new Event(type, { bubbles: true, cancelable: true }),
			)
		},
	})

	const delegation = {
		on(
			this: DelegatingTarget,
			type: string,
			selector: string,
			listener: Delegate["listener"],
			options?: boolean | ListenerOptions,
		) {
			const callback = (event: Event) => {
				const from = event.target
				if (!(from instanceof Node)) return
				const start = from instanceof Element ? from : from.parentElement
				const match = start?.closest(selector)
				if (match && this instanceof Node && this.contains(match)) listener.call(this, event, match)
			}
			this._EVENTS ??= {}
			this._EVENTS[type] ??= []
			this._EVENTS[type].push({ selector, listener, options, callback })
			this.addEventListener(type, callback, options)
		},
		off(
			this: DelegatingTarget,
			type: string,
			selector: string,
			listener: Delegate["listener"],
			options?: boolean | ListenerOptions,
		) {
			const delegates = this._EVENTS?.[type]
			if (!delegates) return
			const kept: Delegate[] = []
			for (const delegate of delegates) {
				if (
					delegate.selector === selector &&
					delegate.listener === listener &&
					delegate.options === options
				) {
					this.removeEventListener(type, delegate.callback, options)
				} else kept.push(delegate)
			}
			if (this._EVENTS) this._EVENTS[type] = kept
		},
	}
	extend(HTMLElement.prototype, delegation)
	extend(Object.getPrototypeOf(document), delegation)

	extend(Event.prototype, {
		get constructorWin() {
			return currentWindow()
		},
	})
	extend(UIEvent.prototype, {
		get targetNode() {
			const { target } = this as unknown as Event
			return target instanceof Node ? target : null
		},
		get win() {
			return currentWindow()
		},
		get doc() {
			return document
		},
		instanceOf(this: Event, type: abstract new () => unknown) {
			return this instanceof type
		},
	})

	const globals: Record<string, unknown> = {
		createEl: createHtml,
		createDiv: (options?: ElementInfo | string, callback?: ElementCallback) =>
			createHtml("div", options, callback),
		createSpan: (options?: ElementInfo | string, callback?: ElementCallback) =>
			createHtml("span", options, callback),
		createSvg,
		createFragment(callback?: (fragment: DocumentFragment) => void) {
			const fragment = document.createDocumentFragment()
			callback?.(fragment)
			return fragment
		},
		fish: (selector: string) => document.querySelector(selector),
		fishAll: (selector: string) => [...document.querySelectorAll(selector)],
		isBoolean: (value: unknown) => typeof value === "boolean",
		ready: (callback: () => unknown) => queueMicrotask(callback),
		activeDocument: document,
		activeWindow: currentWindow(),
	}
	for (const [name, value] of Object.entries(globals)) {
		Object.defineProperty(globalThis, name, { value, configurable: true, writable: true })
	}
}
