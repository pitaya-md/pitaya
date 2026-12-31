import { missingApi, partialRecord, reportMissing } from "../missing"
import { objectForUrl, URL } from "../web/url"
import { type HTMLCollection, liveCollection, type NodeList, staticNodeList } from "./collections"
import { CSSStyleSheet, type SheetUser } from "./cssom"
import { type CustomElement, type CustomElementDefinition, react } from "./custom-elements"
import type { Document } from "./document"
import {
	defineEventHandlers,
	Event,
	elementEventTypes,
	FocusEvent,
	MouseEvent,
	SubmitEvent,
} from "./events"
import { DOMException } from "./exception"
import { DOMRect, measureBox, measureNode } from "./layout"
import { parseMarkup, serialize, serializeChildren } from "./markup"
import { markStyle, Op, record } from "./mutations"
import { afterInsertion, ELEMENT_NODE, getCurrentDocument, type Node, siblingElement } from "./node"
import { hasMutationObservers, queueMutation } from "./observers"
import { type DocumentFragment, ParentNode } from "./parent"
import { closest, descendants, matches } from "./selectors"
import { CSSStyleDeclaration } from "./style"
import { DOMTokenList, splitTokens } from "./tokens"

export const HTML_NAMESPACE = "http://www.w3.org/1999/xhtml"
export const SVG_NAMESPACE = "http://www.w3.org/2000/svg"
const MATHML_NAMESPACE = "http://www.w3.org/1998/Math/MathML"
const namespaceCodes: Record<string, number> = {
	[HTML_NAMESPACE]: 0,
	[SVG_NAMESPACE]: 1,
	[MATHML_NAMESPACE]: 2,
}

export class Attr {
	readonly namespaceURI = null
	readonly specified = true

	constructor(
		readonly ownerElement: Element | null,
		readonly name: string,
		readonly $detached = "",
	) {}

	get localName(): string {
		return this.name.slice(this.name.indexOf(":") + 1)
	}

	get nodeName(): string {
		return this.name
	}

	get nodeValue(): string {
		return this.value
	}

	get value(): string {
		return this.ownerElement ? (this.ownerElement.getAttribute(this.name) ?? "") : this.$detached
	}

	set value(value: string) {
		this.ownerElement?.setAttribute(this.name, value)
	}
}

export class NamedNodeMap {
	readonly [index: number]: Attr
	readonly length: number

	constructor(readonly $element: Element) {
		const names = $element.getAttributeNames()
		this.length = names.length
		names.forEach((name, index) => {
			Object.defineProperty(this, index, { value: new Attr($element, name), enumerable: true })
		})
	}

	item(index: number): Attr | null {
		return this[index] ?? null
	}

	getNamedItem(name: string): Attr | null {
		return this.$element.getAttributeNode(name)
	}

	setNamedItem(attribute: Attr): Attr | null {
		const previous = this.$element.getAttributeNode(attribute.name)
		this.$element.setAttribute(attribute.name, attribute.value)
		return previous
	}

	removeNamedItem(name: string): Attr {
		const attribute = this.$element.getAttributeNode(name)
		if (!attribute) throw new DOMException(`No attribute named ${name}`, "NotFoundError")
		const detached = new Attr(null, name, attribute.value)
		this.$element.removeAttribute(name)
		return detached
	}

	*[Symbol.iterator](): IterableIterator<Attr> {
		for (let index = 0; index < this.length; index++) yield this[index] as Attr
	}
}

export class Element extends ParentNode {
	readonly $type = ELEMENT_NODE
	readonly namespaceURI: string
	readonly localName: string
	readonly tagName: string
	readonly prefix = null
	readonly $attributes = new Map<string, string>()
	$classList: DOMTokenList | null = null
	$style: CSSStyleDeclaration | null = null
	$styleStale = false
	$scroll = { top: 0, left: 0 }

	/** Only `super()` in the class of a custom element leaves the name out. */
	constructor(name?: string, namespace: string = HTML_NAMESPACE) {
		super()
		const localName = name ?? (new.target.prototype as Partial<CustomElement>).$definition?.name
		if (localName === undefined) throw new TypeError("Illegal constructor")
		this.namespaceURI = namespace
		this.localName = localName
		this.tagName = namespace === HTML_NAMESPACE ? localName.toUpperCase() : localName
	}

	get $nodeName(): string {
		return this.tagName
	}

	get id(): string {
		return this.getAttribute("id") ?? ""
	}

	set id(value: string) {
		this.setAttribute("id", value)
	}

	get className(): string {
		return this.getAttribute("class") ?? ""
	}

	set className(value: string) {
		this.setAttribute("class", value)
	}

	get classList(): DOMTokenList {
		this.$classList ??= new DOMTokenList(
			() => this.$attributes.get("class") ?? null,
			(value) => this.setAttribute("class", value),
		)
		return this.$classList
	}

	set classList(value: string) {
		this.setAttribute("class", value)
	}

	get style(): CSSStyleDeclaration {
		this.$style ??= new CSSStyleDeclaration(this.$attributes.get("style") ?? "", () => {
			this.$styleStale = true
			if (this.$connected) markStyle(this)
			this.$attributeObserved("style", null)
		})
		return this.$style
	}

	set style(value: string) {
		this.setAttribute("style", value)
	}

	get attributes(): NamedNodeMap {
		return new NamedNodeMap(this)
	}

	get slot(): string {
		return this.getAttribute("slot") ?? ""
	}

	get innerHTML(): string {
		return serializeChildren(this)
	}

	set innerHTML(markup: string) {
		const fragment = markup === null ? null : parseMarkup(`${markup}`, this)
		this.$removeChildren()
		if (fragment) this.appendChild(fragment)
	}

	get outerHTML(): string {
		return serialize(this)
	}

	set outerHTML(markup: string) {
		const parent = this.parentNode
		if (!parent) throw new DOMException("The element has no parent", "NoModificationAllowedError")
		this.replaceWith(parseMarkup(`${markup}`, this.parentElement))
	}

	get previousElementSibling(): Element | null {
		return siblingElement(this, "previousSibling")
	}

	get nextElementSibling(): Element | null {
		return siblingElement(this, "nextSibling")
	}

	get clientWidth(): number {
		return measureBox(this, "Element.clientWidth")?.clientWidth ?? 0
	}

	get clientHeight(): number {
		return measureBox(this, "Element.clientHeight")?.clientHeight ?? 0
	}

	get clientTop(): number {
		return 0
	}

	get clientLeft(): number {
		return 0
	}

	get scrollWidth(): number {
		return measureBox(this, "Element.scrollWidth")?.scrollWidth ?? 0
	}

	get scrollHeight(): number {
		return measureBox(this, "Element.scrollHeight")?.scrollHeight ?? 0
	}

	get scrollTop(): number {
		return this.$scroll.top
	}

	set scrollTop(top: number) {
		this.scrollTo(this.$scroll.left, top)
	}

	get scrollLeft(): number {
		return this.$scroll.left
	}

	set scrollLeft(left: number) {
		this.scrollTo(left, this.$scroll.top)
	}

	getBoundingClientRect(): DOMRect {
		return measureNode(this, "Element.getBoundingClientRect")
	}

	getClientRects(): DOMRect[] {
		return this.$connected ? [measureNode(this, "Element.getClientRects")] : []
	}

	scrollTo(x: number | { top?: number; left?: number }, y = 0): void {
		const target = typeof x === "object" ? { ...this.$scroll, ...x } : { left: x, top: y }
		this.$scroll = { top: Math.max(0, target.top ?? 0), left: Math.max(0, target.left ?? 0) }
		if (this.$connected) record(Op.ScrollTo, this.$id, this.$scroll.top, this.$scroll.left)
	}

	scroll(x: number | { top?: number; left?: number }, y = 0): void {
		this.scrollTo(x, y)
	}

	scrollBy(x: number | { top?: number; left?: number }, y = 0): void {
		const delta = typeof x === "object" ? { top: 0, left: 0, ...x } : { left: x, top: y }
		this.scrollTo(this.$scroll.left + delta.left, this.$scroll.top + delta.top)
	}

	scrollIntoView(options?: boolean | { block?: string }): void {
		const block = typeof options === "object" ? options.block : options === false ? "end" : "start"
		if (this.$connected) record(Op.ScrollIntoView, this.$id, block ?? "start")
	}

	getAttribute(name: string): string | null {
		const key = this.$attributeKey(name)
		if (key === "style" && this.$styleStale) {
			this.$styleStale = false
			const text = this.$style?.cssText ?? ""
			this.$attributes.set("style", text)
			return text
		}
		return this.$attributes.get(key) ?? null
	}

	setAttribute(name: string, value: unknown): void {
		const key = this.$attributeKey(name)
		if (key === "" || /[\s"'<>/=]/.test(key)) {
			throw new DOMException(`"${name}" is not a valid attribute name`, "InvalidCharacterError")
		}
		const text = `${value}`
		const oldValue = this.getAttribute(key)
		this.$attributes.set(key, text)
		if (text.startsWith("blob:") && (key === "src" || key === "href")) {
			reportMissing(`blob URLs in <${this.localName}>`)
		}
		if (key === "style" && this.$style) {
			this.$style.cssText = text
			this.$styleStale = false
		} else if (this.$connected && oldValue !== text) {
			record(Op.SetAttribute, this.$id, key, text)
		}
		this.$attributeObserved(key, oldValue)
		this.$attributeChanged(key, text, oldValue)
	}

	removeAttribute(name: string): void {
		const key = this.$attributeKey(name)
		const oldValue = this.getAttribute(key)
		if (oldValue === null) return
		if (key === "style") {
			this.$style = null
			this.$styleStale = false
		}
		this.$attributes.delete(key)
		if (this.$connected) record(Op.RemoveAttribute, this.$id, key)
		this.$attributeObserved(key, oldValue)
		this.$attributeChanged(key, null, oldValue)
	}

	hasAttribute(name: string): boolean {
		return this.getAttribute(name) !== null
	}

	hasAttributes(): boolean {
		return this.getAttributeNames().length > 0
	}

	toggleAttribute(name: string, force?: boolean): boolean {
		const wanted = force ?? !this.hasAttribute(name)
		if (wanted) {
			if (!this.hasAttribute(name)) this.setAttribute(name, "")
		} else this.removeAttribute(name)
		return wanted
	}

	getAttributeNames(): string[] {
		if (this.$styleStale) this.getAttribute("style")
		return [...this.$attributes.keys()]
	}

	getAttributeNS(_namespace: string | null, name: string): string | null {
		return this.getAttribute(name)
	}

	setAttributeNS(_namespace: string | null, name: string, value: unknown): void {
		this.setAttribute(name, value)
	}

	removeAttributeNS(_namespace: string | null, name: string): void {
		this.removeAttribute(name)
	}

	hasAttributeNS(_namespace: string | null, name: string): boolean {
		return this.hasAttribute(name)
	}

	getAttributeNode(name: string): Attr | null {
		return this.hasAttribute(name) ? new Attr(this, this.$attributeKey(name)) : null
	}

	setAttributeNode(attribute: Attr): Attr | null {
		return this.attributes.setNamedItem(attribute)
	}

	matches(selector: string): boolean {
		return matches(this, selector)
	}

	closest(selector: string): Element | null {
		return closest(this, selector)
	}

	getElementsByClassName(names: string): HTMLCollection {
		const wanted = splitTokens(names)
		return liveCollection(() =>
			[...descendants(this)].filter((element) =>
				wanted.every((name) => element.classList.contains(name)),
			),
		)
	}

	getElementsByTagName(name: string): HTMLCollection {
		const lower = name.toLowerCase()
		return liveCollection(() =>
			[...descendants(this)].filter((element) => name === "*" || element.localName === lower),
		)
	}

	insertAdjacentElement(position: string, element: Element): Element | null {
		this.$insertAdjacent(position, element)
		return element
	}

	insertAdjacentText(position: string, text: string): void {
		this.$insertAdjacent(position, getCurrentDocument().createTextNode(text))
	}

	insertAdjacentHTML(position: string, markup: string): void {
		const inside = /^(afterbegin|beforeend)$/i.test(position)
		this.$insertAdjacent(position, parseMarkup(`${markup}`, inside ? this : this.parentElement))
	}

	override $clone(): Element {
		const clone = getCurrentDocument().createElementNS(this.namespaceURI, this.localName)
		for (const name of this.getAttributeNames()) {
			clone.setAttribute(name, this.getAttribute(name) ?? "")
		}
		return clone
	}

	override $equals(other: Node): boolean {
		const element = other as Element
		const names = this.getAttributeNames()
		return (
			names.length === element.getAttributeNames().length &&
			names.every((name) => this.getAttribute(name) === element.getAttribute(name))
		)
	}

	override $recordCreation(parentId: number, beforeId: number): void {
		const names = this.getAttributeNames()
		record(
			Op.Element,
			this.$id,
			parentId,
			beforeId,
			this.localName,
			namespaceCodes[this.namespaceURI] ?? 0,
			names.length,
		)
		for (const name of names) record(name, this.getAttribute(name) ?? "")
	}

	$attributeKey(name: string): string {
		return this.namespaceURI === HTML_NAMESPACE ? `${name}`.toLowerCase() : `${name}`
	}

	$attributeObserved(attributeName: string, oldValue: string | null): void {
		if (hasMutationObservers()) {
			queueMutation({ type: "attributes", target: this, attributeName, oldValue })
		}
	}

	$attributeChanged(_name: string, _value: string | null, _oldValue: string | null): void {}

	$insertAdjacent(position: string, node: Node): void {
		const parent = this.parentNode
		switch (position.toLowerCase()) {
			case "beforebegin":
				parent?.insertBefore(node, this)
				return
			case "afterbegin":
				this.insertBefore(node, this.firstChild)
				return
			case "beforeend":
				this.appendChild(node)
				return
			case "afterend":
				parent?.insertBefore(node, this.nextSibling)
				return
			default:
				throw new DOMException(`"${position}" is not a position`, "SyntaxError")
		}
	}
}

type Reflected =
	| readonly [attribute: string, type: "string", fallback?: string]
	| readonly [attribute: string, type: "boolean"]
	| readonly [attribute: string, type: "number", fallback: number]

function reflect(prototype: Element, properties: Record<string, Reflected>): void {
	for (const [property, [attribute, type, fallback]] of Object.entries(properties)) {
		Object.defineProperty(prototype, property, {
			configurable: true,
			enumerable: true,
			get(this: Element) {
				const value = this.getAttribute(attribute)
				if (type === "boolean") return value !== null
				if (type === "number") {
					const number = value === null ? Number.NaN : Number.parseFloat(value)
					return Number.isNaN(number) ? fallback : number
				}
				return value ?? fallback ?? ""
			},
			set(this: Element, value: unknown) {
				if (type === "boolean") this.toggleAttribute(attribute, Boolean(value))
				else this.setAttribute(attribute, value)
			},
		})
	}
}

function datasetAttribute(property: string): string {
	return `data-${property.replace(/[A-Z]/g, (letter) => `-${letter.toLowerCase()}`)}`
}

const datasetHandler: ProxyHandler<{ element: Element }> = {
	get({ element }, key) {
		if (typeof key !== "string") return undefined
		return element.getAttribute(datasetAttribute(key)) ?? undefined
	},
	set({ element }, key, value) {
		if (typeof key === "string") element.setAttribute(datasetAttribute(key), value)
		return true
	},
	deleteProperty({ element }, key) {
		if (typeof key === "string") element.removeAttribute(datasetAttribute(key))
		return true
	},
	has({ element }, key) {
		return typeof key === "string" && element.hasAttribute(datasetAttribute(key))
	},
	ownKeys({ element }) {
		return element
			.getAttributeNames()
			.filter((name) => name.startsWith("data-"))
			.map((name) => name.slice(5).replace(/-([a-z])/g, (_, letter) => letter.toUpperCase()))
	},
	getOwnPropertyDescriptor({ element }, key) {
		const value = typeof key === "string" ? element.getAttribute(datasetAttribute(key)) : null
		if (value === null) return undefined
		return { value, configurable: true, enumerable: true, writable: true }
	},
}

interface FocusOptions {
	preventScroll?: boolean
}

export abstract class RenderedElement extends Element {
	/** Dispatches a click together with the default action the element has in HTML. */
	$click(event: MouseEvent): void {
		const target = this.closest("input,button,summary,label,a") as HTMLElement | null
		const undo = target?.$beforeClick() ?? null
		const accepted = this.dispatchEvent(event)
		if (!accepted) undo?.()
		else target?.$afterClick(event)
	}

	declare tabIndex: number
	$dataset: Record<string, string> | null = null

	get dataset(): Record<string, string> {
		this.$dataset ??= new Proxy({ element: this }, datasetHandler) as unknown as Record<
			string,
			string
		>
		return this.$dataset
	}

	focus(_options?: FocusOptions): void {
		if (getCurrentDocument().activeElement === this || !this.$connected) return
		record(Op.Focus, this.$id)
		this.$takeFocus()
	}

	blur(): void {
		if (getCurrentDocument().$activeElement !== this) return
		record(Op.Focus, 0)
		this.$loseFocus()
	}

	$takeFocus(): void {
		const document = getCurrentDocument()
		const previous = document.activeElement
		if (previous === this || !this.$connected) return
		if (previous instanceof RenderedElement && previous !== document.body) previous.$loseFocus()
		document.$activeElement = this
		this.dispatchEvent(new FocusEvent("focus"))
		this.dispatchEvent(new FocusEvent("focusin", { bubbles: true }))
	}

	$loseFocus(): void {
		const document = getCurrentDocument()
		if (document.$activeElement !== this) return
		document.$activeElement = null
		this.dispatchEvent(new FocusEvent("blur"))
		this.dispatchEvent(new FocusEvent("focusout", { bubbles: true }))
	}
}

defineEventHandlers(Element.prototype, elementEventTypes)

export class HTMLElement extends RenderedElement {
	declare readonly $definition?: CustomElementDefinition
	declare title: string
	declare lang: string
	declare dir: string
	declare hidden: boolean
	declare draggable: boolean
	declare accessKey: string
	declare inputMode: string
	declare spellcheck: boolean
	declare contentEditable: string

	override $connect(parentId: number, beforeId: number): void {
		super.$connect(parentId, beforeId)
		if (this.$definition) react(() => (this as CustomElement).connectedCallback?.())
	}

	override $disconnect(): void {
		super.$disconnect()
		if (this.$definition) react(() => (this as CustomElement).disconnectedCallback?.())
	}

	override $attributeChanged(name: string, value: string | null, oldValue: string | null): void {
		if (!this.$definition?.observed.has(name)) return
		react(() => (this as CustomElement).attributeChangedCallback?.(name, oldValue, value))
	}

	get innerText(): string {
		return this.textContent ?? ""
	}

	set innerText(value: string) {
		this.textContent = value
	}

	get outerText(): string {
		return this.innerText
	}

	get isContentEditable(): boolean {
		const host = this.closest("[contenteditable]")
		return host !== null && host.getAttribute("contenteditable") !== "false"
	}

	get offsetWidth(): number {
		return measureNode(this, "HTMLElement.offsetWidth").width
	}

	get offsetHeight(): number {
		return measureNode(this, "HTMLElement.offsetHeight").height
	}

	get offsetTop(): number {
		return this.$offsetRect("HTMLElement.offsetTop").y
	}

	get offsetLeft(): number {
		return this.$offsetRect("HTMLElement.offsetLeft").x
	}

	get offsetParent(): Element | null {
		if (!this.$connected) return null
		const { body, defaultView } = this.ownerDocument as Document
		const view = defaultView as { getComputedStyle(element: Element): { position: string } }
		if (this === body || view.getComputedStyle(this).position === "fixed") return null
		for (let parent = this.parentElement; parent; parent = parent.parentElement) {
			if (parent === body || view.getComputedStyle(parent).position !== "static") return parent
		}
		return null
	}

	click(): void {
		if (Reflect.get(this, "disabled") === true) return
		this.$click(new MouseEvent("click", { bubbles: true, cancelable: true, detail: 1 }))
	}

	$beforeClick(): (() => void) | null {
		return null
	}

	$afterClick(_event: MouseEvent): void {}

	$offsetRect(api: string): DOMRect {
		const rect = measureNode(this, api)
		const parent = this.offsetParent
		if (!parent) return rect
		const origin = measureNode(parent, api)
		return new DOMRect(rect.x - origin.x, rect.y - origin.y, rect.width, rect.height)
	}
}

reflect(HTMLElement.prototype, {
	title: ["title", "string"],
	lang: ["lang", "string"],
	dir: ["dir", "string"],
	hidden: ["hidden", "boolean"],
	accessKey: ["accesskey", "string"],
	inputMode: ["inputmode", "string"],
	enterKeyHint: ["enterkeyhint", "string"],
	autocapitalize: ["autocapitalize", "string"],
	contentEditable: ["contenteditable", "string", "inherit"],
	tabIndex: ["tabindex", "number", -1],
	nonce: ["nonce", "string"],
	popover: ["popover", "string"],
})

for (const [property, fallback] of [
	["draggable", false],
	["spellcheck", true],
] as const) {
	Object.defineProperty(HTMLElement.prototype, property, {
		configurable: true,
		enumerable: true,
		get(this: Element) {
			const value = this.getAttribute(property)
			return value === null ? fallback : value !== "false"
		},
		set(this: Element, value: unknown) {
			this.setAttribute(property, value)
		},
	})
}

const ariaProperties: Record<string, Reflected> = { role: ["role", "string"] }
for (const name of "Atomic AutoComplete Busy Checked ColCount ColIndex ColSpan Current Description Disabled Expanded HasPopup Hidden Invalid KeyShortcuts Label Level Live Modal MultiLine MultiSelectable Orientation Placeholder PosInSet Pressed ReadOnly Relevant Required RoleDescription RowCount RowIndex RowSpan Selected SetSize Sort ValueMax ValueMin ValueNow ValueText".split(
	" ",
)) {
	ariaProperties[`aria${name}`] = [`aria-${name.toLowerCase()}`, "string"]
}
reflect(Element.prototype, ariaProperties)

export class SVGElement extends RenderedElement {
	constructor(localName: string) {
		super(localName, SVG_NAMESPACE)
	}

	get ownerSVGElement(): Element | null {
		return this.parentElement?.closest("svg") ?? null
	}
}

const svgTextGroups = new Set(["svg", "g", "text", "tspan"])
const averageLetterWidth = 0.55
const lineHeight = 1.2

export class SVGGraphicsElement extends SVGElement {
	/** The host does not lay out the inside of a picture, so the size of a text is an estimate. */
	getBBox(): DOMRect {
		const inside: Element[] = [this, ...this.querySelectorAll("*")]
		if (inside.some((element) => !svgTextGroups.has(element.localName))) {
			throw missingApi("SVGGraphicsElement.getBBox of shapes")
		}
		reportMissing("SVGGraphicsElement.getBBox (the size of a text is estimated)")
		const texts = inside.filter((element) => element.localName === "text")
		const boxes = texts.map((text) => {
			const size = Number.parseFloat(text.getAttribute("font-size") ?? "") || 16
			const length = [...(text.textContent ?? "")].length
			const x = Number.parseFloat(text.getAttribute("x") ?? "") || 0
			const y = Number.parseFloat(text.getAttribute("y") ?? "") || 0
			return new DOMRect(x, y - size, length * size * averageLetterWidth, size * lineHeight)
		})
		if (boxes.length === 0) return new DOMRect()
		const left = Math.min(...boxes.map((box) => box.left))
		const top = Math.min(...boxes.map((box) => box.top))
		const right = Math.max(...boxes.map((box) => box.right))
		const bottom = Math.max(...boxes.map((box) => box.bottom))
		return new DOMRect(left, top, right - left, bottom - top)
	}
}
export class SVGSVGElement extends SVGGraphicsElement {}

type SvgClass = new (localName: string) => SVGElement

function defineSvgClasses(Base: typeof SVGElement, tags: string): [string, SvgClass][] {
	return tags.split(" ").map((tag) => {
		const name = `SVG${tag.replace(/^(fe|mp|ts|.)/, (start) => start.toUpperCase())}Element`
		return [tag, { [name]: class extends Base {} }[name] as SvgClass]
	})
}

/** The class of each SVG element, by its tag. Those of filters are plain elements, as in browsers. */
export const svgElementClasses = new Map<string, SvgClass>([
	["svg", SVGSVGElement],
	...defineSvgClasses(
		SVGGraphicsElement,
		"a circle defs ellipse foreignObject g image line path polygon polyline rect switch text textPath tspan use",
	),
	...defineSvgClasses(
		SVGElement,
		"animate animateMotion animateTransform clipPath desc feBlend feColorMatrix feComponentTransfer feComposite feConvolveMatrix feDiffuseLighting feDisplacementMap feDistantLight feDropShadow feFlood feFuncA feFuncB feFuncG feFuncR feGaussianBlur feImage feMerge feMergeNode feMorphology feOffset fePointLight feSpecularLighting feSpotLight feTile feTurbulence filter linearGradient marker mask metadata mpath pattern radialGradient script set stop style symbol title view",
	),
])

abstract class FormControl extends HTMLElement {
	declare name: string
	declare disabled: boolean

	get form(): HTMLFormElement | null {
		return this.closest("form") as HTMLFormElement | null
	}

	get labels(): NodeList<Element> {
		const labels = this.id
			? [...getCurrentDocument().querySelectorAll("label")].filter(
					(label) => label.getAttribute("for") === this.id,
				)
			: []
		const wrapping = this.closest("label")
		return staticNodeList(wrapping ? [...labels, wrapping] : labels)
	}

	get willValidate(): boolean {
		return !this.disabled
	}
}
reflect(FormControl.prototype, {
	name: ["name", "string"],
	disabled: ["disabled", "boolean"],
	required: ["required", "boolean"],
	autofocus: ["autofocus", "boolean"],
})

abstract class TextControl extends FormControl {
	$value: string | null = null
	/** The last edit of the user that this element knows of. */
	$revision = 0
	$selection = { start: 0, end: 0, direction: "none" }

	abstract get defaultValue(): string

	get value(): string {
		return this.$value ?? this.defaultValue
	}

	set value(value: string) {
		this.$setValue(value === null || value === undefined ? "" : `${value}`)
	}

	get selectionStart(): number | null {
		return Math.min(this.$selection.start, this.value.length)
	}

	set selectionStart(start: number | null) {
		this.setSelectionRange(start ?? 0, Math.max(start ?? 0, this.$selection.end))
	}

	get selectionEnd(): number | null {
		return Math.min(this.$selection.end, this.value.length)
	}

	set selectionEnd(end: number | null) {
		this.setSelectionRange(Math.min(end ?? 0, this.$selection.start), end ?? 0)
	}

	get selectionDirection(): string {
		return this.$selection.direction
	}

	get textLength(): number {
		return this.value.length
	}

	select(): void {
		this.setSelectionRange(0, this.value.length)
	}

	setSelectionRange(start: number, end: number, direction = "none"): void {
		const last = this.value.length
		const to = Math.min(end, last)
		this.$selection = { start: Math.min(start, to), end: to, direction }
		if (this.$connected) this.$sendSelection()
	}

	$sendSelection(): void {
		record(Op.SetSelection, this.$id, this.$selection.start, this.$selection.end, this.$revision)
	}

	setRangeText(text: string, start = this.selectionStart ?? 0, end = this.selectionEnd ?? 0): void {
		this.value = this.value.slice(0, start) + text + this.value.slice(end)
	}

	$setValue(value: string): void {
		if (value === this.value && this.$value !== null) return
		this.$value = value
		this.$selection = { start: value.length, end: value.length, direction: "none" }
		if (this.$connected) record(Op.SetValue, this.$id, value, this.$revision)
	}

	override $recordCreation(parentId: number, beforeId: number): void {
		super.$recordCreation(parentId, beforeId)
		this.$revision = 0
		if (this.$value !== null) record(Op.SetValue, this.$id, this.$value, this.$revision)
		if (this.$selection.end > 0) this.$sendSelection()
	}

	override $clone(): Element {
		const clone = super.$clone() as TextControl
		clone.$value = this.$value
		return clone
	}
}
reflect(TextControl.prototype, {
	placeholder: ["placeholder", "string"],
	readOnly: ["readonly", "boolean"],
	maxLength: ["maxlength", "number", -1],
	minLength: ["minlength", "number", -1],
	autocomplete: ["autocomplete", "string"],
})

const validValues: Record<string, RegExp> = {
	date: /^\d{4,}-(0[1-9]|1[0-2])-(0[1-9]|[12]\d|3[01])$/,
	month: /^\d{4,}-(0[1-9]|1[0-2])$/,
	week: /^\d{4,}-W(0[1-9]|[1-4]\d|5[0-3])$/,
	time: /^([01]\d|2[0-3]):[0-5]\d(:[0-5]\d(\.\d{1,3})?)?$/,
	"datetime-local":
		/^\d{4,}-(0[1-9]|1[0-2])-(0[1-9]|[12]\d|3[01])[T ]([01]\d|2[0-3]):[0-5]\d(:[0-5]\d(\.\d{1,3})?)?$/,
	number: /^-?(\d+(\.\d+)?|\.\d+)([eE][-+]?\d+)?$/,
}

export class HTMLInputElement extends TextControl {
	$checked: boolean | null = null
	indeterminate = false
	files: unknown = null

	get type(): string {
		return this.getAttribute("type")?.toLowerCase() || "text"
	}

	set type(value: string) {
		this.setAttribute("type", value)
	}

	get defaultValue(): string {
		const value = this.getAttribute("value")
		if (value !== null) return value
		if (this.type === "checkbox" || this.type === "radio") return "on"
		if (this.type === "color") return "#000000"
		return this.type === "range" ? this.$defaultRange() : ""
	}

	set defaultValue(value: string) {
		this.setAttribute("value", value)
	}

	get defaultChecked(): boolean {
		return this.hasAttribute("checked")
	}

	set defaultChecked(value: boolean) {
		this.toggleAttribute("checked", value)
	}

	get checked(): boolean {
		return this.$checked ?? this.defaultChecked
	}

	set checked(value: boolean) {
		const checked = Boolean(value)
		if (checked && this.type === "radio") this.$uncheckGroup()
		this.$checked = checked
		if (this.$connected) record(Op.SetChecked, this.$id, checked ? 1 : 0)
	}

	get valueAsNumber(): number {
		return this.value === "" ? Number.NaN : Number(this.value)
	}

	set valueAsNumber(value: number) {
		this.value = Number.isNaN(value) ? "" : `${value}`
	}

	stepUp(count = 1): void {
		this.valueAsNumber = (this.valueAsNumber || 0) + count * this.$stepSize()
	}

	stepDown(count = 1): void {
		this.stepUp(-count)
	}

	override $setValue(value: string): void {
		super.$setValue(this.$sanitize(value))
	}

	/** What a control of this type can hold of a value, which is nothing if it is not valid. */
	$sanitize(value: string): string {
		const { type } = this
		if (type === "range") return this.$clampRange(value)
		return validValues[type]?.test(value) === false ? "" : value
	}

	override $recordCreation(parentId: number, beforeId: number): void {
		super.$recordCreation(parentId, beforeId)
		if (this.$checked !== null) record(Op.SetChecked, this.$id, this.$checked ? 1 : 0)
	}

	override $clone(): Element {
		const clone = super.$clone() as HTMLInputElement
		clone.$checked = this.$checked
		return clone
	}

	override $beforeClick(): (() => void) | null {
		if (this.disabled || (this.type !== "checkbox" && this.type !== "radio")) return null
		const previous = this.checked
		this.checked = this.type === "radio" ? true : !previous
		return () => {
			this.checked = previous
		}
	}

	override $afterClick(event: MouseEvent): void {
		if (this.disabled) return
		if (this.type === "checkbox" || this.type === "radio") {
			this.dispatchEvent(new Event("input", { bubbles: true }))
			this.dispatchEvent(new Event("change", { bubbles: true }))
		} else if (this.type === "submit") submitFrom(this, event)
	}

	$uncheckGroup(): void {
		if (!this.name) return
		const root = (this.form ?? this.getRootNode()) as ParentNode
		for (const element of descendants(root)) {
			if (!(element instanceof HTMLInputElement) || element === this) continue
			if (element.type === "radio" && element.name === this.name && element.checked) {
				element.checked = false
			}
		}
	}

	$limit(name: string, fallback: number): number {
		const value = Number.parseFloat(this.getAttribute(name) ?? "")
		return Number.isNaN(value) ? fallback : value
	}

	$stepSize(): number {
		return this.$limit("step", 1)
	}

	$defaultRange(): string {
		const min = this.$limit("min", 0)
		return `${min + (this.$limit("max", 100) - min) / 2}`
	}

	$clampRange(value: string): string {
		const number = Number.parseFloat(value)
		if (Number.isNaN(number)) return this.$defaultRange()
		const min = this.$limit("min", 0)
		return `${Math.min(Math.max(number, min), Math.max(min, this.$limit("max", 100)))}`
	}
}
reflect(HTMLInputElement.prototype, {
	min: ["min", "string"],
	max: ["max", "string"],
	step: ["step", "string"],
	pattern: ["pattern", "string"],
	accept: ["accept", "string"],
	multiple: ["multiple", "boolean"],
	size: ["size", "number", 20],
	src: ["src", "string"],
	alt: ["alt", "string"],
})

export class HTMLTextAreaElement extends TextControl {
	readonly type = "textarea"

	get defaultValue(): string {
		return this.textContent ?? ""
	}

	set defaultValue(value: string) {
		this.textContent = value
	}
}
reflect(HTMLTextAreaElement.prototype, {
	rows: ["rows", "number", 2],
	cols: ["cols", "number", 20],
	wrap: ["wrap", "string"],
})

export class HTMLButtonElement extends FormControl {
	get type(): string {
		return this.getAttribute("type")?.toLowerCase() || "submit"
	}

	set type(value: string) {
		this.setAttribute("type", value)
	}

	override $afterClick(event: MouseEvent): void {
		if (!this.disabled && this.type === "submit") submitFrom(this, event)
	}
}
reflect(HTMLButtonElement.prototype, { value: ["value", "string"] })

function submitFrom(submitter: FormControl, _event: MouseEvent): void {
	submitter.form?.requestSubmit(submitter)
}

export class HTMLOptionElement extends HTMLElement {
	$selected: boolean | null = null
	declare disabled: boolean

	get value(): string {
		return this.getAttribute("value") ?? this.text
	}

	set value(value: string) {
		this.setAttribute("value", value)
	}

	get text(): string {
		return (this.textContent ?? "").trim().replace(/\s+/g, " ")
	}

	set text(value: string) {
		this.textContent = value
	}

	get index(): number {
		return this.$select?.options.$items().indexOf(this) ?? 0
	}

	get selected(): boolean {
		return this.$select ? this.$select.$selectedOptions().includes(this) : this.$wantsSelection
	}

	override $connect(parentId: number, beforeId: number): void {
		super.$connect(parentId, beforeId)
		if (this.$selected) this.$select?.$recordValue()
	}

	set selected(value: boolean) {
		const select = this.$select
		if (value && select && !select.multiple) {
			for (const option of select.$options()) option.$selected = false
		}
		this.$selected = Boolean(value)
		select?.$recordValue()
	}

	get $wantsSelection(): boolean {
		return this.$selected ?? this.hasAttribute("selected")
	}

	get $select(): HTMLSelectElement | null {
		return this.closest("select") as HTMLSelectElement | null
	}
}
reflect(HTMLOptionElement.prototype, {
	disabled: ["disabled", "boolean"],
	label: ["label", "string"],
})

export class HTMLSelectElement extends FormControl {
	declare multiple: boolean
	$optionList: HTMLCollection | null = null

	get type(): string {
		return this.multiple ? "select-multiple" : "select-one"
	}

	get options(): HTMLCollection {
		this.$optionList ??= liveCollection(() => this.$options())
		return this.$optionList
	}

	get length(): number {
		return this.options.length
	}

	get selectedOptions(): HTMLCollection {
		return liveCollection(() => this.$selectedOptions())
	}

	get selectedIndex(): number {
		const [first] = this.$selectedOptions()
		return first ? this.$options().indexOf(first) : -1
	}

	set selectedIndex(index: number) {
		this.$options().forEach((option, position) => {
			option.$selected = position === index
		})
		this.$recordValue()
	}

	get value(): string {
		return this.$selectedOptions()[0]?.value ?? ""
	}

	set value(value: string) {
		let found = false
		for (const option of this.$options()) {
			option.$selected = !found && option.value === `${value}`
			found ||= option.$selected
		}
		this.$noneSelected = !found
		this.$recordValue()
	}

	$noneSelected = false

	add(option: HTMLOptionElement, before: HTMLOptionElement | number | null = null): void {
		const reference = typeof before === "number" ? (this.$options()[before] ?? null) : before
		this.insertBefore(option, reference)
	}

	$options(): HTMLOptionElement[] {
		return [...descendants(this)].filter(
			(element): element is HTMLOptionElement => element instanceof HTMLOptionElement,
		)
	}

	$selectedOptions(): HTMLOptionElement[] {
		const options = this.$options()
		const wanted = options.filter((option) => option.$wantsSelection)
		if (this.multiple) return wanted
		const last = wanted[wanted.length - 1]
		if (last) return [last]
		const first = this.$noneSelected ? undefined : options.find((option) => !option.disabled)
		return first ? [first] : []
	}

	$recordValue(): void {
		if (this.$connected) record(Op.SetValue, this.$id, this.value, 0)
	}
}
reflect(HTMLSelectElement.prototype, {
	multiple: ["multiple", "boolean"],
	size: ["size", "number", 0],
})

export class HTMLFormElement extends HTMLElement {
	get elements(): HTMLCollection {
		return liveCollection(() =>
			[...descendants(this)].filter((element) => element instanceof FormControl),
		)
	}

	submit(): void {
		reportMissing("HTMLFormElement.submit")
	}

	requestSubmit(submitter: Element | null = null): void {
		this.dispatchEvent(new SubmitEvent("submit", { bubbles: true, cancelable: true, submitter }))
	}

	reset(): void {
		this.dispatchEvent(new Event("reset", { bubbles: true, cancelable: true }))
		for (const element of this.elements) if (element instanceof TextControl) element.$value = null
	}
}

export class HTMLLabelElement extends HTMLElement {
	declare htmlFor: string

	get control(): HTMLElement | null {
		const target = this.htmlFor
			? getCurrentDocument().getElementById(this.htmlFor)
			: this.querySelector("input,select,textarea,button")
		return target instanceof HTMLElement ? target : null
	}

	override $afterClick(event: MouseEvent): void {
		const control = this.control
		if (control && !control.contains(event.target as Node)) control.click()
	}
}
reflect(HTMLLabelElement.prototype, { htmlFor: ["for", "string"] })

let openLink: (url: string) => void = () => {}

export function setLinkOpener(open: (url: string) => void): void {
	openLink = open
}

export class HTMLAnchorElement extends HTMLElement {
	get href(): string {
		const value = this.getAttribute("href")
		if (value === null) return ""
		try {
			return new URL(value, getCurrentDocument().URL).href
		} catch {
			return value
		}
	}

	set href(value: string) {
		this.setAttribute("href", value)
	}

	get text(): string {
		return this.textContent ?? ""
	}

	set text(value: string) {
		this.textContent = `${value}`
	}

	override toString(): string {
		return this.href
	}

	override $afterClick(): void {
		if (/^[a-z][\w+.-]*:/i.test(this.getAttribute("href") ?? "")) openLink(this.href)
	}
}
reflect(HTMLAnchorElement.prototype, {
	target: ["target", "string"],
	rel: ["rel", "string"],
	download: ["download", "string"],
	type: ["type", "string"],
	hreflang: ["hreflang", "string"],
})
for (const part of [
	"protocol",
	"host",
	"hostname",
	"port",
	"pathname",
	"search",
	"hash",
	"origin",
]) {
	Object.defineProperty(HTMLAnchorElement.prototype, part, {
		configurable: true,
		get(this: HTMLAnchorElement) {
			try {
				return Reflect.get(new URL(this.href), part)
			} catch {
				return ""
			}
		},
	})
}

export class HTMLTemplateElement extends HTMLElement {
	$content: DocumentFragment | null = null

	get content(): DocumentFragment {
		this.$content ??= getCurrentDocument().createDocumentFragment()
		return this.$content
	}

	override get innerHTML(): string {
		return serializeChildren(this)
	}

	override set innerHTML(markup: string) {
		this.$content = parseMarkup(`${markup}`, this)
	}

	override cloneNode(deep = false): Node {
		const clone = this.$clone() as HTMLTemplateElement
		if (deep) clone.$content = this.content.cloneNode(true) as DocumentFragment
		return clone
	}
}

export class HTMLCanvasElement extends HTMLElement {
	getContext(kind: string): null {
		reportMissing(`HTMLCanvasElement.getContext("${kind}")`)
		return null
	}
}
reflect(HTMLCanvasElement.prototype, {
	width: ["width", "number", 300],
	height: ["height", "number", 150],
})

export class HTMLImageElement extends HTMLElement {
	declare src: string

	get complete(): boolean {
		return this.src === ""
	}

	get naturalWidth(): number {
		reportMissing("HTMLImageElement.naturalWidth")
		return 0
	}

	get naturalHeight(): number {
		reportMissing("HTMLImageElement.naturalHeight")
		return 0
	}
}
reflect(HTMLImageElement.prototype, {
	src: ["src", "string"],
	srcset: ["srcset", "string"],
	sizes: ["sizes", "string"],
	alt: ["alt", "string"],
	width: ["width", "number", 0],
	height: ["height", "number", 0],
	loading: ["loading", "string", "eager"],
	decoding: ["decoding", "string", "auto"],
	crossOrigin: ["crossorigin", "string"],
})

export class HTMLIFrameElement extends HTMLElement {
	/** Without a page it is only a place to run a function of the user. */
	get contentWindow(): object | null {
		if (this.$connected && !this.hasAttribute("src") && !this.hasAttribute("srcdoc")) {
			return partialRecord("HTMLIFrameElement.contentWindow", { Function })
		}
		reportMissing("HTMLIFrameElement.contentWindow")
		return null
	}

	get contentDocument(): null {
		reportMissing("HTMLIFrameElement.contentDocument")
		return null
	}
}
reflect(HTMLIFrameElement.prototype, {
	src: ["src", "string"],
	srcdoc: ["srcdoc", "string"],
	name: ["name", "string"],
	allow: ["allow", "string"],
	sandbox: ["sandbox", "string"],
	width: ["width", "string"],
	height: ["height", "string"],
})

let runScript: (source: string, url: string) => void = () => {}

/** `run` reports an error of the script and does not throw. */
export function setScriptRunner(run: (source: string, url: string) => void): void {
	runScript = run
}

const scriptTypes = new Set(["", "text/javascript", "application/javascript"])

/** Runs once, when it gets into the document. Markup never brings a script that runs. */
export class HTMLScriptElement extends HTMLElement {
	declare src: string
	declare type: string
	$hasStarted = false

	override $connect(parentId: number, beforeId: number): void {
		super.$connect(parentId, beforeId)
		if (!this.$hasStarted) afterInsertion(() => this.#start())
	}

	#start(): void {
		const source = this.src
		if (this.$hasStarted || (source === "" && !this.textContent)) return
		this.$hasStarted = true
		if (!scriptTypes.has(this.type.trim().toLowerCase())) {
			if (this.type === "module") reportMissing("HTMLScriptElement (a script with type=module)")
			return
		}
		if (source === "") {
			runScript(this.textContent ?? "", getCurrentDocument().URL)
			return
		}
		const object = objectForUrl(source)
		if (!object) reportMissing("HTMLScriptElement (only blob URLs that the plugin made)")
		queueMicrotask(() => {
			if (object) runScript(new TextDecoder().decode(object.$bytes), source)
			this.dispatchEvent(new Event(object ? "load" : "error"))
		})
	}
}
reflect(HTMLScriptElement.prototype, {
	src: ["src", "string"],
	type: ["type", "string"],
	async: ["async", "boolean"],
	defer: ["defer", "boolean"],
})

export class HTMLStyleElement extends HTMLElement implements SheetUser {
	#sheet: CSSStyleSheet | null = null

	/** Read from the element's text again whenever that changes, which drops what scripts changed. */
	get sheet(): CSSStyleSheet | null {
		if (!this.$connected) return null
		this.#sheet ??= new CSSStyleSheet({}, this.textContent ?? "", this)
		return this.#sheet
	}

	get disabled(): boolean {
		return this.sheet?.disabled ?? false
	}

	set disabled(disabled: boolean) {
		if (this.sheet) this.sheet.disabled = disabled
	}

	$sheetText(): string | null {
		return this.#sheet?.$override() ?? null
	}

	override $contentChanged(): void {
		this.#sheet = null
	}

	override $disconnect(): void {
		super.$disconnect()
		this.#sheet = null
	}
}
reflect(HTMLStyleElement.prototype, { media: ["media", "string"], type: ["type", "string"] })

export class HTMLLinkElement extends HTMLElement {}
reflect(HTMLLinkElement.prototype, {
	href: ["href", "string"],
	rel: ["rel", "string"],
	type: ["type", "string"],
	media: ["media", "string"],
})

export class HTMLDetailsElement extends HTMLElement {
	declare open: boolean

	override $attributeChanged(name: string): void {
		if (name === "open") queueMicrotask(() => this.dispatchEvent(new Event("toggle")))
	}
}
reflect(HTMLDetailsElement.prototype, { open: ["open", "boolean"] })

export class HTMLSummaryElement extends HTMLElement {
	override $afterClick(): void {
		const details = this.parentElement
		if (details instanceof HTMLDetailsElement) details.open = !details.open
	}
}

export class HTMLDialogElement extends HTMLElement {
	declare open: boolean
	returnValue = ""

	show(): void {
		this.open = true
	}

	showModal(): void {
		this.open = true
	}

	close(returnValue?: string): void {
		if (!this.open) return
		if (returnValue !== undefined) this.returnValue = returnValue
		this.open = false
		this.dispatchEvent(new Event("close"))
	}
}
reflect(HTMLDialogElement.prototype, { open: ["open", "boolean"] })

export class HTMLProgressElement extends HTMLElement {}
reflect(HTMLProgressElement.prototype, {
	value: ["value", "number", 0],
	max: ["max", "number", 1],
})

export class HTMLMeterElement extends HTMLElement {}
reflect(HTMLMeterElement.prototype, {
	value: ["value", "number", 0],
	min: ["min", "number", 0],
	max: ["max", "number", 1],
})

abstract class TableRows extends HTMLElement {
	get rows(): HTMLCollection {
		return liveCollection(() =>
			[...descendants(this)].filter((element) => element.localName === "tr"),
		)
	}

	insertRow(index = -1): HTMLTableRowElement {
		const row = getCurrentDocument().createElement("tr") as HTMLTableRowElement
		const reference = index < 0 ? null : (this.rows.item(index) ?? null)
		if (reference) reference.parentNode?.insertBefore(row, reference)
		else this.$rowContainer().appendChild(row)
		return row
	}

	deleteRow(index: number): void {
		const rows = this.rows.$items()
		rows[index < 0 ? rows.length - 1 : index]?.remove()
	}

	$rowContainer(): Element {
		return this
	}
}

export class HTMLTableSectionElement extends TableRows {}

export class HTMLTableElement extends TableRows {
	get tHead(): Element | null {
		return this.$section("thead")
	}

	get tFoot(): Element | null {
		return this.$section("tfoot")
	}

	get tBodies(): HTMLCollection {
		return liveCollection(() =>
			this.children.$items().filter((element) => element.localName === "tbody"),
		)
	}

	createTHead(): Element {
		return (
			this.tHead ?? this.insertBefore(getCurrentDocument().createElement("thead"), this.firstChild)
		)
	}

	createTBody(): Element {
		return this.appendChild(getCurrentDocument().createElement("tbody"))
	}

	override $rowContainer(): Element {
		return this.tBodies.item(this.tBodies.length - 1) ?? this.createTBody()
	}

	$section(name: string): Element | null {
		return this.children.$items().find((element) => element.localName === name) ?? null
	}
}

export class HTMLTableRowElement extends HTMLElement {
	get cells(): HTMLCollection {
		return this.children
	}

	get rowIndex(): number {
		const table = this.closest("table")
		return table instanceof HTMLTableElement ? table.rows.$items().indexOf(this) : -1
	}

	insertCell(index = -1): Element {
		const cell = getCurrentDocument().createElement("td")
		return this.insertBefore(cell, index < 0 ? null : this.cells.item(index))
	}
}

export class HTMLTableCellElement extends HTMLElement {
	get cellIndex(): number {
		return this.parentElement?.children.$items().indexOf(this) ?? -1
	}
}
reflect(HTMLTableCellElement.prototype, {
	colSpan: ["colspan", "number", 1],
	rowSpan: ["rowspan", "number", 1],
})

export class HTMLMediaElement extends HTMLElement {
	play(): Promise<void> {
		reportMissing("HTMLMediaElement.play")
		return Promise.reject(new DOMException("Media playback is not available", "NotSupportedError"))
	}

	pause(): void {
		reportMissing("HTMLMediaElement.pause")
	}
}
reflect(HTMLMediaElement.prototype, {
	src: ["src", "string"],
	controls: ["controls", "boolean"],
	loop: ["loop", "boolean"],
	muted: ["muted", "boolean"],
	autoplay: ["autoplay", "boolean"],
	preload: ["preload", "string"],
})
export class HTMLVideoElement extends HTMLMediaElement {}
export class HTMLAudioElement extends HTMLMediaElement {}

export class HTMLDivElement extends HTMLElement {}
export class HTMLSpanElement extends HTMLElement {}
export class HTMLParagraphElement extends HTMLElement {}
export class HTMLHeadingElement extends HTMLElement {}
export class HTMLUListElement extends HTMLElement {}
export class HTMLOListElement extends HTMLElement {}
export class HTMLLIElement extends HTMLElement {}
export class HTMLPreElement extends HTMLElement {}
export class HTMLHRElement extends HTMLElement {}
export class HTMLBRElement extends HTMLElement {}
export class HTMLQuoteElement extends HTMLElement {}
export class HTMLFieldSetElement extends HTMLElement {}
export class HTMLLegendElement extends HTMLElement {}
export class HTMLOptGroupElement extends HTMLElement {}
export class HTMLDataListElement extends HTMLElement {}
export class HTMLOutputElement extends HTMLElement {}
export class HTMLBodyElement extends HTMLElement {}
export class HTMLHeadElement extends HTMLElement {}
export class HTMLHtmlElement extends HTMLElement {}
export class HTMLMetaElement extends HTMLElement {}
export class HTMLTitleElement extends HTMLElement {}
export class HTMLUnknownElement extends HTMLElement {}

type ElementClass = new (localName: string) => HTMLElement

export const htmlElementClasses: Record<string, ElementClass> = {
	a: HTMLAnchorElement,
	audio: HTMLAudioElement,
	blockquote: HTMLQuoteElement,
	body: HTMLBodyElement,
	br: HTMLBRElement,
	button: HTMLButtonElement,
	canvas: HTMLCanvasElement,
	datalist: HTMLDataListElement,
	details: HTMLDetailsElement,
	dialog: HTMLDialogElement,
	div: HTMLDivElement,
	fieldset: HTMLFieldSetElement,
	form: HTMLFormElement,
	h1: HTMLHeadingElement,
	h2: HTMLHeadingElement,
	h3: HTMLHeadingElement,
	h4: HTMLHeadingElement,
	h5: HTMLHeadingElement,
	h6: HTMLHeadingElement,
	head: HTMLHeadElement,
	hr: HTMLHRElement,
	html: HTMLHtmlElement,
	iframe: HTMLIFrameElement,
	img: HTMLImageElement,
	input: HTMLInputElement,
	label: HTMLLabelElement,
	legend: HTMLLegendElement,
	li: HTMLLIElement,
	link: HTMLLinkElement,
	meta: HTMLMetaElement,
	meter: HTMLMeterElement,
	ol: HTMLOListElement,
	optgroup: HTMLOptGroupElement,
	option: HTMLOptionElement,
	output: HTMLOutputElement,
	p: HTMLParagraphElement,
	pre: HTMLPreElement,
	progress: HTMLProgressElement,
	q: HTMLQuoteElement,
	script: HTMLScriptElement,
	select: HTMLSelectElement,
	span: HTMLSpanElement,
	style: HTMLStyleElement,
	summary: HTMLSummaryElement,
	table: HTMLTableElement,
	tbody: HTMLTableSectionElement,
	td: HTMLTableCellElement,
	template: HTMLTemplateElement,
	textarea: HTMLTextAreaElement,
	tfoot: HTMLTableSectionElement,
	th: HTMLTableCellElement,
	thead: HTMLTableSectionElement,
	title: HTMLTitleElement,
	tr: HTMLTableRowElement,
	ul: HTMLUListElement,
	video: HTMLVideoElement,
}
