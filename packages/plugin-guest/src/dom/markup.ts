import { html as names, parse, parseFragment, type Token, type TreeAdapter } from "parse5"
import type { Document } from "./document"
import { type Element, HTMLScriptElement, type HTMLTemplateElement } from "./element"
import {
	COMMENT_NODE,
	Comment,
	DOCUMENT_FRAGMENT_NODE,
	DOCUMENT_TYPE_NODE,
	DocumentType,
	ELEMENT_NODE,
	getCurrentDocument,
	type Node,
	TEXT_NODE,
	Text,
} from "./node"
import type { DocumentFragment } from "./parent"

interface GuestTree {
	node: Node
	parentNode: Node
	childNode: Node
	document: Document
	documentFragment: DocumentFragment
	element: Element
	commentNode: Comment
	textNode: Text
	template: HTMLTemplateElement
	documentType: DocumentType
}

let createParsedDocument: () => Document

export function setParsedDocumentFactory(factory: () => Document): void {
	createParsedDocument = factory
}

function qualifiedName(attribute: Token.Attribute): string {
	return attribute.prefix ? `${attribute.prefix}:${attribute.name}` : attribute.name
}

const adapter: TreeAdapter<GuestTree> = {
	createDocument: () => createParsedDocument(),
	createDocumentFragment: () => getCurrentDocument().createDocumentFragment(),
	createElement(tagName, namespace, attributes) {
		const element = getCurrentDocument().createElementNS(namespace, tagName)
		for (const attribute of attributes) {
			element.setAttribute(qualifiedName(attribute), attribute.value)
		}
		if (element instanceof HTMLScriptElement) element.$hasStarted = true
		return element
	},
	createCommentNode: (data) => new Comment(data),
	createTextNode: (value) => new Text(value),
	appendChild: (parent, child) => void parent.appendChild(child),
	insertBefore: (parent, child, reference) => void parent.insertBefore(child, reference),
	setTemplateContent(template, content) {
		template.$content = content
	},
	getTemplateContent: (template) => template.content,
	setDocumentType(document, name) {
		document.insertBefore(new DocumentType(name), document.firstChild)
	},
	setDocumentMode() {},
	getDocumentMode: () => names.DOCUMENT_MODE.NO_QUIRKS,
	detachNode: (node) => node.remove(),
	insertText(parent, text) {
		const last = parent.lastChild
		if (last instanceof Text) last.data += text
		else parent.appendChild(new Text(text))
	},
	insertTextBefore(parent, text, reference) {
		const previous = reference.previousSibling
		if (previous instanceof Text) previous.data += text
		else parent.insertBefore(new Text(text), reference)
	},
	adoptAttributes(element, attributes) {
		for (const attribute of attributes) {
			const name = qualifiedName(attribute)
			if (!element.hasAttribute(name)) element.setAttribute(name, attribute.value)
		}
	},
	getFirstChild: (node) => node.firstChild,
	getChildNodes: (node) => node.$children(),
	getParentNode: (node) => node.parentNode,
	getAttrList: (element) =>
		element.getAttributeNames().map((name) => ({ name, value: element.getAttribute(name) ?? "" })),
	getTagName: (element) => element.localName,
	getNamespaceURI: (element) => element.namespaceURI as names.NS,
	getTextNodeContent: (node) => node.data,
	getCommentNodeContent: (node) => node.data,
	getDocumentTypeNodeName: (node) => node.name,
	getDocumentTypeNodePublicId: () => "",
	getDocumentTypeNodeSystemId: () => "",
	isTextNode: (node): node is Text => node.$type === TEXT_NODE,
	isCommentNode: (node): node is Comment => node.$type === COMMENT_NODE,
	isDocumentTypeNode: (node): node is DocumentType => node.$type === DOCUMENT_TYPE_NODE,
	isElementNode: (node): node is Element => node.$type === ELEMENT_NODE,
	setNodeSourceCodeLocation() {},
	getNodeSourceCodeLocation: () => null,
	updateNodeSourceCodeLocation() {},
}

const markupCharacter = /[<&\r\0]/

export function parseMarkup(markup: string, context: Element | null): DocumentFragment {
	if (!markupCharacter.test(markup)) {
		const fragment = getCurrentDocument().createDocumentFragment()
		if (markup) fragment.appendChild(new Text(markup))
		return fragment
	}
	return parseFragment<GuestTree>(context, markup, { treeAdapter: adapter })
}

export function parseDocument(markup: string): Document {
	return parse<GuestTree>(markup, { treeAdapter: adapter })
}

const voidElements = new Set(
	"area base br col embed hr img input link meta param source track wbr".split(" "),
)
const rawTextElements = new Set("style script xmp iframe noembed noframes plaintext".split(" "))

function escapeText(text: string): string {
	return text.replace(/[&\u00a0<>]/g, (character) => {
		if (character === "&") return "&amp;"
		if (character === "<") return "&lt;"
		return character === ">" ? "&gt;" : "&nbsp;"
	})
}

function escapeAttribute(value: string): string {
	return value.replace(/[&\u00a0"<>]/g, (character) => {
		if (character === '"') return "&quot;"
		return escapeText(character)
	})
}

export function serializeChildren(node: Node): string {
	const source =
		node.$type === ELEMENT_NODE && (node as Element).localName === "template"
			? (node as HTMLTemplateElement).content
			: node
	let markup = ""
	for (let child = source.$first; child; child = child.$next) markup += serialize(child)
	return markup
}

export function serialize(node: Node): string {
	if (node.$type === TEXT_NODE) {
		const parent = node.parentElement
		const text = node.nodeValue ?? ""
		return parent && rawTextElements.has(parent.localName) ? text : escapeText(text)
	}
	if (node.$type === COMMENT_NODE) return `<!--${node.nodeValue}-->`
	if (node.$type === DOCUMENT_TYPE_NODE) return `<!DOCTYPE ${node.nodeName}>`
	if (node.$type !== ELEMENT_NODE) return serializeChildren(node)
	const element = node as Element
	let markup = `<${element.localName}`
	for (const name of element.getAttributeNames()) {
		markup += ` ${name}="${escapeAttribute(element.getAttribute(name) ?? "")}"`
	}
	markup += ">"
	if (voidElements.has(element.localName)) return markup
	return `${markup}${serializeChildren(element)}</${element.localName}>`
}

export function isFragment(node: Node): node is DocumentFragment {
	return node.$type === DOCUMENT_FRAGMENT_NODE
}
