import type { HostClient } from "../client"
import { HTMLCollection, NodeList } from "../dom/collections"
import { ComputedStyle } from "../dom/computed"
import * as cssom from "../dom/cssom"
import { CustomElementRegistry, customElements } from "../dom/custom-elements"
import { createDocument, DOMParser, Document, WindowTarget, XMLSerializer } from "../dom/document"
import { DataTransfer } from "../dom/drag"
import * as elements from "../dom/element"
import {
	defineEventHandlers,
	type Event,
	EventTarget,
	elementEventTypes,
	eventClasses,
	getCurrentEvent,
	touchEventTypes,
} from "../dom/events"
import { DOMException } from "../dom/exception"
import { DOMRect } from "../dom/layout"
import { IntersectionObserver, ResizeObserver } from "../dom/layout-observers"
import { CharacterData, Comment, DocumentType, Node, Text } from "../dom/node"
import { MutationObserver } from "../dom/observers"
import { DocumentFragment } from "../dom/parent"
import { NodeFilter, NodeIterator, Range, Selection, TreeWalker } from "../dom/range"
import { CSSStyleDeclaration } from "../dom/style"
import { DOMTokenList } from "../dom/tokens"
import { describeFailure } from "../failure"
import { windowMembers } from "../generated/names"
import type { PlatformInfo } from "../host"
import { nameApi, reportMissing } from "../missing"
import { createFetch } from "./fetch"
import { FontFace, FontFaceSet } from "./fonts"
import {
	defineGlobals,
	defineScopeHandlers,
	describeNavigator,
	installScope,
	reportingObject,
} from "./scope"
import type { createTimers } from "./timers"
import { URL } from "./url"
import { createWorkers, type Workers } from "./worker"

const knownWindowMembers = new Set(windowMembers)

interface MediaState {
	darkMode: boolean
	viewport: PlatformInfo["viewport"]
	touch: boolean
}

function evaluateMedia(query: string, state: MediaState): boolean {
	return query.split(",").some((alternative) =>
		alternative.split(/\band\b/).every((part) => {
			const condition = part.trim().replace(/^\(|\)$/g, "")
			if (condition === "all" || condition === "screen" || condition === "only screen") return true
			const [feature = "", value = ""] = condition.split(":").map((piece) => piece.trim())
			switch (feature) {
				case "prefers-color-scheme":
					return value === (state.darkMode ? "dark" : "light")
				case "prefers-reduced-motion":
					return value === "no-preference"
				case "hover":
				case "any-hover":
					return value === (state.touch ? "none" : "hover")
				case "pointer":
				case "any-pointer":
					return value === (state.touch ? "coarse" : "fine")
				case "min-width":
					return state.viewport.width >= Number.parseFloat(value)
				case "max-width":
					return state.viewport.width <= Number.parseFloat(value)
				case "min-height":
					return state.viewport.height >= Number.parseFloat(value)
				case "max-height":
					return state.viewport.height <= Number.parseFloat(value)
				case "orientation":
					return (
						value === (state.viewport.width >= state.viewport.height ? "landscape" : "portrait")
					)
				default:
					reportMissing(`matchMedia("(${condition})")`)
					return false
			}
		}),
	)
}

class MediaQueryList extends EventTarget {
	constructor(
		readonly media: string,
		readonly $state: MediaState,
	) {
		super()
	}

	get matches(): boolean {
		return evaluateMedia(this.media, this.$state)
	}

	addListener(callback: () => void): void {
		this.addEventListener("change", callback)
	}

	removeListener(callback: () => void): void {
		this.removeEventListener("change", callback)
	}
}
defineEventHandlers(MediaQueryList.prototype, ["change"])

function createStorage(client: HostClient, prefix: string) {
	const read = (key: string) =>
		client.query<string | null>({ type: "storage.get", key: prefix + key })
	const write = (key: string, value: string | null) =>
		client.query({ type: "storage.set", key: prefix + key, value })
	const keys = () =>
		client
			.query<string[]>({ type: "storage.keys" })
			.filter((key) => key.startsWith(prefix))
			.map((key) => key.slice(prefix.length))
	const methods = {
		getItem: (key: string) => read(`${key}`),
		setItem: (key: string, value: unknown) => void write(`${key}`, `${value}`),
		removeItem: (key: string) => void write(`${key}`, null),
		clear: () => {
			for (const key of keys()) write(key, null)
		},
		key: (index: number) => keys()[index] ?? null,
		get length() {
			return keys().length
		},
	}
	return new Proxy(methods, {
		get(target, key) {
			if (typeof key !== "string" || key in target) return Reflect.get(target, key)
			return read(key) ?? undefined
		},
		set(_, key, value) {
			if (typeof key === "string") write(key, `${value}`)
			return true
		},
		deleteProperty(_, key) {
			if (typeof key === "string") write(key, null)
			return true
		},
	})
}

function createSessionStorage() {
	const values = new Map<string, string>()
	return {
		getItem: (key: string) => values.get(`${key}`) ?? null,
		setItem: (key: string, value: unknown) => void values.set(`${key}`, `${value}`),
		removeItem: (key: string) => void values.delete(`${key}`),
		clear: () => values.clear(),
		key: (index: number) => [...values.keys()][index] ?? null,
		get length() {
			return values.size
		},
	}
}

/** `CSS.escape`, as the CSS Object Model specifies it. */
function escapeIdentifier(value: unknown): string {
	const text = `${value}`
	if (text === "-") return "\\-"
	let escaped = ""
	for (let index = 0; index < text.length; index++) {
		const character = text[index] as string
		const code = text.charCodeAt(index)
		const isDigit = code >= 0x30 && code <= 0x39
		const startsNumber = isDigit && (index === 0 || (index === 1 && text[0] === "-"))
		if (code === 0) escaped += "\ufffd"
		else if (code < 0x20 || code === 0x7f || startsNumber) escaped += `\\${code.toString(16)} `
		else if (code >= 0x80 || /[\w-]/.test(character)) escaped += character
		else escaped += `\\${character}`
	}
	return escaped
}

export interface WindowEnvironment {
	window: Record<string, unknown>
	document: Document
	media: MediaState
	mediaLists: Set<MediaQueryList>
	dispatchEvent(event: Event): boolean
	workers: Workers
}

export function installWindow(
	client: HostClient,
	platform: PlatformInfo,
	timers: ReturnType<typeof createTimers>,
): WindowEnvironment {
	const target = new WindowTarget()
	nameApi(WindowTarget.prototype, "Window")
	const document = createDocument(target)
	const media: MediaState = {
		darkMode: platform.darkMode,
		viewport: { ...platform.viewport },
		touch: platform.formFactor !== "desktop",
	}
	const mediaLists = new Set<MediaQueryList>()
	const global = globalThis as unknown as Record<string, unknown>

	const window = new Proxy(global, {
		get(scope, key) {
			const value = Reflect.get(scope, key)
			if (value !== undefined || typeof key !== "string" || key in scope) return value
			if (knownWindowMembers.has(key)) reportMissing(`window.${key}`)
			return undefined
		},
	})
	target.$window = window

	// biome-ignore lint/complexity/noStaticOnlyClass: `instanceof Window` needs a constructor
	class Window {
		static [Symbol.hasInstance](value: unknown): boolean {
			return value === window || value === globalThis
		}
	}

	const navigator = reportingObject("navigator", {
		...describeNavigator(platform),
		maxTouchPoints: media.touch ? 5 : 0,
		cookieEnabled: false,
		clipboard: reportingObject("navigator.clipboard", {
			readText: () => client.call<string>({ type: "clipboard.read" }),
			writeText: (text: string) => client.call({ type: "clipboard.write", text: `${text}` }),
		}),
	})

	const location = new URL(document.URL)

	const openExternal = (url: unknown) => {
		client.call({ type: "open-external", url: `${url}` }).catch(reportError)
	}
	elements.setLinkOpener(openExternal)

	const reportError = (error: unknown, filename = "") => {
		target.dispatchEvent(
			new eventClasses.ErrorEvent("error", { error, message: `${error}`, filename }),
		)
	}
	elements.setScriptRunner((source, url) => {
		try {
			client.host.evaluate(source, url)
		} catch (error) {
			reportError(error, url)
			client.emit({ type: "error", failure: describeFailure(error) })
		}
	})

	const {
		htmlElementClasses: _classes,
		svgElementClasses,
		setLinkOpener: _opener,
		setScriptRunner: _runner,
		HTML_NAMESPACE: _html,
		SVG_NAMESPACE: _svg,
		...elementClasses
	} = elements

	const { setHostSheets: _hostSheets, listSheets: _listSheets, ...cssomClasses } = cssom

	const domClasses = {
		...eventClasses,
		DataTransfer,
		...elementClasses,
		...Object.fromEntries([...svgElementClasses.values()].map((type) => [type.name, type])),
		EventTarget,
		DOMException,
		Node,
		CharacterData,
		Text,
		Comment,
		DocumentType,
		DocumentFragment,
		Document: document.constructor,
		HTMLDocument: document.constructor,
		NodeList,
		HTMLCollection,
		DOMTokenList,
		CSSStyleDeclaration,
		...cssomClasses,
		DOMParser,
		XMLSerializer,
		DOMRect,
		DOMRectReadOnly: DOMRect,
		MutationObserver,
		Range,
		Selection,
		NodeIterator,
		TreeWalker,
		NodeFilter,
	}
	for (const [name, value] of Object.entries(domClasses)) {
		if (typeof value === "function") nameApi(value.prototype, name)
	}

	class Image extends elements.HTMLImageElement {
		constructor(width?: number, height?: number) {
			super("img")
			if (width !== undefined) this.setAttribute("width", width)
			if (height !== undefined) this.setAttribute("height", height)
		}
	}
	class Option extends elements.HTMLOptionElement {
		constructor(text = "", value?: string, defaultSelected = false, selected = false) {
			super("option")
			if (text) this.text = text
			if (value !== undefined) this.value = value
			if (defaultSelected) this.setAttribute("selected", "")
			if (selected) this.selected = true
		}
	}

	installScope(client, platform, timers, target)
	Object.defineProperty(globalThis, "event", { configurable: true, get: getCurrentEvent })
	const workers = createWorkers(client, createFetch(client))
	defineGlobals({
		...domClasses,
		Window,
		Worker: workers.Worker,
		Image,
		Option,
		FontFace,
		FontFaceSet,
		ResizeObserver,
		IntersectionObserver,
		MediaQueryList,
		navigator,
		location,
		document,
		window,
		self: window,
		top: window,
		parent: window,
		frames: window,
		localStorage: createStorage(client, "local:"),
		sessionStorage: createSessionStorage(),
		history: reportingObject("history", { length: 1, state: null }),
		screen: { ...platform.viewport, availWidth: media.viewport.width, colorDepth: 24 },
		name: "",
		closed: false,
		origin: "app://pitaya.local",
		isSecureContext: true,
		CSS: reportingObject("CSS", {
			escape: escapeIdentifier,
			supports(): boolean {
				reportMissing("CSS.supports")
				return false
			},
		}),
		customElements,
		CustomElementRegistry,
		scrollX: 0,
		scrollY: 0,
		pageXOffset: 0,
		pageYOffset: 0,
		getSelection: () => document.getSelection(),
		getComputedStyle(element: elements.Element, pseudo?: string | null) {
			if (pseudo) reportMissing(`window.getComputedStyle (${pseudo})`)
			return new ComputedStyle(client, element)
		},
		matchMedia(query: string) {
			const list = new MediaQueryList(`${query}`, media)
			mediaLists.add(list)
			return list
		},
		open(url?: string) {
			if (url) openExternal(url)
			return null
		},
		focus(): void {},
		blur(): void {},
		scrollTo(): void {},
		scrollBy(): void {},
	})
	for (const [name, read] of Object.entries({
		innerWidth: () => media.viewport.width,
		innerHeight: () => media.viewport.height,
		outerWidth: () => media.viewport.width,
		outerHeight: () => media.viewport.height,
		devicePixelRatio: () => media.viewport.pixelRatio,
	})) {
		Object.defineProperty(global, name, { configurable: true, get: read })
	}
	if (media.touch) {
		defineEventHandlers(elements.Element.prototype, touchEventTypes)
		defineEventHandlers(Document.prototype, touchEventTypes)
		defineScopeHandlers(target, touchEventTypes)
	} else {
		for (const type of touchEventTypes) knownWindowMembers.delete(`on${type}`)
	}
	defineScopeHandlers(target, [
		...elementEventTypes,
		"beforeunload",
		"hashchange",
		"message",
		"offline",
		"online",
		"popstate",
		"storage",
		"unhandledrejection",
		"unload",
	])
	return {
		window,
		document,
		media,
		mediaLists,
		dispatchEvent: (event) => target.dispatchEvent(event),
		workers,
	}
}
