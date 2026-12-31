import { FontFaceSet } from "../web/fonts"
import { type HTMLCollection, liveCollection } from "./collections"
import { CSSStyleSheet, listSheets, StyleSheetList } from "./cssom"
import { customElements } from "./custom-elements"
import {
	type Element,
	HTML_NAMESPACE,
	HTMLElement,
	HTMLStyleElement,
	HTMLUnknownElement,
	htmlElementClasses,
	SVG_NAMESPACE,
	SVGElement,
	svgElementClasses,
	Element as UnknownNamespaceElement,
} from "./element"
import {
	defineEventHandlers,
	type Event,
	EventTarget,
	elementEventTypes,
	eventClasses,
	reportListenerError,
} from "./events"
import { DOMException } from "./exception"
import { parseDocument, setParsedDocumentFactory } from "./markup"
import { markSheet } from "./mutations"
import {
	Comment,
	DOCUMENT_NODE,
	DocumentType,
	getCurrentDocument,
	type Node,
	setCurrentDocument,
	Text,
} from "./node"
import { DocumentFragment, ParentNode } from "./parent"
import { NodeFilter, NodeIterator, Range, Selection, TreeWalker } from "./range"
import { descendants } from "./selectors"

const documentUrl = "app://pitaya.local/index.html"
const elementName = /^[a-zA-Z_][^\s/>\0]*$/
/** Receives what bubbles past the document. Plugins see it as `window`. */
export class WindowTarget extends EventTarget {
	$window: unknown = null
	$document: Document | null = null

	/** The host knows only the document, so it hears for the window too. */
	override $listenersChanged(type: string, listening: boolean): void {
		const document = this.$document
		if (document && !document.$listeners?.has(type)) document.$tellListening(type, listening)
	}
}

export class Document extends ParentNode {
	readonly $type = DOCUMENT_NODE

	get $nodeName(): string {
		return "#document"
	}
	readonly URL = documentUrl
	readonly documentURI = documentUrl
	readonly compatMode = "CSS1Compat"
	readonly contentType = "text/html"
	readonly characterSet = "UTF-8"
	readonly readyState = "complete"
	readonly visibilityState = "visible"
	readonly hidden = false
	readonly referrer = ""
	readonly fullscreenElement = null
	readonly currentScript = null
	readonly fonts = new FontFaceSet()
	readonly $window: WindowTarget
	readonly $selection = new Selection()
	$activeElement: Element | null = null
	$adoptedSheets: readonly CSSStyleSheet[] = Object.freeze([])

	constructor(window: WindowTarget, connected: boolean) {
		super()
		this.$window = window
		this.$connected = connected
		if (connected) window.$document = this
	}

	override $listenersChanged(type: string, listening: boolean): void {
		if (!this.$window.$listeners?.has(type)) this.$tellListening(type, listening)
	}

	$tellListening(type: string, listening: boolean): void {
		super.$listenersChanged(type, listening)
	}

	get defaultView(): unknown {
		return this.$window.$window
	}

	get documentElement(): HTMLElement {
		return this.firstElementChild as HTMLElement
	}

	get head(): HTMLElement {
		return this.$section("head")
	}

	get body(): HTMLElement {
		return this.$section("body")
	}

	set body(body: HTMLElement) {
		const current = this.body
		if (current) current.replaceWith(body)
		else this.documentElement.appendChild(body)
	}

	get scrollingElement(): HTMLElement {
		return this.documentElement
	}

	get doctype(): DocumentType | null {
		return this.firstChild instanceof DocumentType ? this.firstChild : null
	}

	get title(): string {
		return this.querySelector("title")?.textContent ?? ""
	}

	set title(value: string) {
		const existing = this.querySelector("title")
		const title = existing ?? this.head.appendChild(this.createElement("title"))
		title.textContent = value
	}

	get activeElement(): Element | null {
		return this.$activeElement?.$connected ? this.$activeElement : this.body
	}

	/** Another document's sheets draw nothing. */
	get styleSheets(): StyleSheetList {
		if (!this.$connected) return new StyleSheetList()
		const own: CSSStyleSheet[] = []
		for (const element of descendants(this)) {
			if (element instanceof HTMLStyleElement && element.sheet) own.push(element.sheet)
		}
		return listSheets(own)
	}

	/** Frozen, because the document only learns of sheets that are assigned. */
	get adoptedStyleSheets(): readonly CSSStyleSheet[] {
		return this.$adoptedSheets
	}

	set adoptedStyleSheets(sheets: readonly CSSStyleSheet[]) {
		const adopted = [...sheets]
		if (adopted.some((sheet) => !(sheet instanceof CSSStyleSheet) || sheet.ownerNode)) {
			throw new DOMException("Only constructed sheets can be adopted", "NotAllowedError")
		}
		for (const sheet of this.$adoptedSheets) sheet.$users.delete(this)
		for (const sheet of adopted) sheet.$users.add(this)
		this.$adoptedSheets = Object.freeze(adopted)
		markSheet(this)
	}

	$sheetText(): string {
		return this.$adoptedSheets.map((sheet) => sheet.$text()).join("\n")
	}

	get location(): unknown {
		return (globalThis as { location?: unknown }).location
	}

	get forms(): HTMLCollection {
		return this.getElementsByTagName("form")
	}

	get images(): HTMLCollection {
		return this.getElementsByTagName("img")
	}

	get links(): HTMLCollection {
		return this.getElementsByTagName("a")
	}

	get scripts(): HTMLCollection {
		return this.getElementsByTagName("script")
	}

	get implementation() {
		return {
			createDocument: (
				namespace: string | null,
				name: string | null,
				doctype: DocumentType | null = null,
			): Document => {
				const document = new Document(this.$window, false)
				if (doctype) document.appendChild(doctype)
				if (name) document.appendChild(document.createElementNS(namespace, name))
				return document
			},
			createDocumentType: (name: string) => new DocumentType(name),
			createHTMLDocument: (title = "") =>
				parseDocument(
					`<!DOCTYPE html><html><head><title></title></head><body></body></html>`,
				).$titled(title),
			hasFeature: () => true,
		}
	}

	/** The guest's scheme has no cookies, and such documents ignore what is set. */
	get cookie(): string {
		return ""
	}

	set cookie(_value: string) {}

	hasFocus(): boolean {
		return true
	}

	createElement(name: string): HTMLElement {
		return this.createElementNS(HTML_NAMESPACE, `${name}`.toLowerCase()) as HTMLElement
	}

	createElementNS(namespace: string | null, name: string): Element {
		if (!elementName.test(name)) {
			throw new DOMException(`"${name}" is not a valid element name`, "InvalidCharacterError")
		}
		if (namespace === HTML_NAMESPACE) {
			const ElementClass = Object.hasOwn(htmlElementClasses, name)
				? (htmlElementClasses[name] as typeof HTMLElement)
				: name.includes("-") || knownPlainElements.has(name)
					? HTMLElement
					: HTMLUnknownElement
			return (name.includes("-") && createCustomElement(name)) || new ElementClass(name)
		}
		if (namespace === SVG_NAMESPACE) {
			return new (svgElementClasses.get(name) ?? SVGElement)(name)
		}
		return new UnknownNamespaceElement(name, namespace ?? "")
	}

	createTextNode(data: string): Text {
		return new Text(`${data}`)
	}

	createComment(data: string): Comment {
		return new Comment(data)
	}

	createDocumentFragment(): DocumentFragment {
		return new DocumentFragment()
	}

	createEvent(kind: string): Event {
		const singular = kind.replace(/s$/i, "").toLowerCase()
		const match = Object.entries(eventClasses).find(([name]) => {
			const lower = name.toLowerCase()
			return lower === singular || lower === `${singular}event`
		})
		if (!match) throw new DOMException(`No event class named ${kind}`, "NotSupportedError")
		return new match[1]("")
	}

	createRange(): Range {
		return new Range()
	}

	createTreeWalker(
		root: Node,
		whatToShow = NodeFilter.SHOW_ALL,
		filter: ConstructorParameters<typeof TreeWalker>[2] = null,
	): TreeWalker {
		return new TreeWalker(root, whatToShow, filter)
	}

	createNodeIterator(
		root: Node,
		whatToShow = NodeFilter.SHOW_ALL,
		filter: ConstructorParameters<typeof NodeIterator>[2] = null,
	): NodeIterator {
		return new NodeIterator(root, whatToShow, filter)
	}

	importNode(node: Node, deep = false): Node {
		return node.cloneNode(deep)
	}

	adoptNode(node: Node): Node {
		node.remove()
		return node
	}

	getSelection(): Selection {
		return this.$selection
	}

	getElementById(id: string): HTMLElement | null {
		for (const element of descendants(this)) if (element.id === id) return element as HTMLElement
		return null
	}

	getElementsByClassName(names: string): HTMLCollection {
		return this.documentElement.getElementsByClassName(names)
	}

	getElementsByTagName(name: string): HTMLCollection {
		const lower = name.toLowerCase()
		return liveCollection(() =>
			[...descendants(this)].filter((element) => name === "*" || element.localName === lower),
		)
	}

	getElementsByName(name: string): HTMLCollection {
		return liveCollection(() =>
			[...descendants(this)].filter((element) => element.getAttribute("name") === name),
		)
	}

	override $clone(): Document {
		return new Document(this.$window, false)
	}

	$titled(title: string): Document {
		this.title = title
		return this
	}

	$section(name: string): HTMLElement {
		const root = this.documentElement
		return root?.children.$items().find((child) => child.localName === name) as HTMLElement
	}
}

defineEventHandlers(Document.prototype, [
	...elementEventTypes,
	"readystatechange",
	"visibilitychange",
	"fullscreenchange",
])

const knownPlainElements = new Set(
	"abbr address article aside b bdi bdo cite code dd dfn dl dt em figcaption figure footer header hgroup i ins kbd main mark nav noscript rp rt ruby s samp search section small strong sub sup u var wbr picture source track col colgroup caption del time data map area base object param embed".split(
		" ",
	),
)

function createCustomElement(name: string): HTMLElement | null {
	const definition = customElements.$byName.get(name)
	if (!definition) return null
	try {
		return new definition.type()
	} catch (error) {
		reportListenerError(error)
		return null
	}
}

export class DOMParser {
	parseFromString(markup: string, type: string): Document {
		if (type === "text/html") return parseDocument(`${markup}`)
		const document = new Document(getCurrentDocument().$window, false)
		const container = getCurrentDocument().createElement("template")
		container.innerHTML = markup.replace(/^\s*<\?xml[\s\S]*?\?>/, "")
		document.append(...(container as unknown as { content: Node }).content.$children())
		return document
	}
}

export class XMLSerializer {
	serializeToString(node: Node): string {
		const holder = getCurrentDocument().createElement("template")
		const { content } = holder as unknown as { content: Node }
		content.appendChild(node.cloneNode(true))
		return holder.innerHTML
	}
}

setParsedDocumentFactory(() => new Document(getCurrentDocument().$window, false))

export function createDocument(window: WindowTarget): Document {
	const document = new Document(window, true)
	setCurrentDocument(document)
	const root = document.createElement("html")
	root.appendChild(document.createElement("head"))
	root.appendChild(document.createElement("body"))
	document.appendChild(root)
	return document
}
