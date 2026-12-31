import { Element, type HTMLElement } from "../dom/element"
import type { MouseEvent } from "../dom/events"
import { createHtml } from "../dom/extensions"
import type { Node } from "../dom/node"
import { MutationObserver } from "../dom/observers"
import type { SectionInfo } from "../host"
import type { App } from "./app"
import { Component } from "./component"
import { Keymap } from "./keymap"
import { type MarkdownPostProcessorContext, runPostProcessors, sanitizeHTMLToDom } from "./markdown"
import { showNoteEmbeds } from "./note-pictures"

/** A block of a note that the host is about to show. The host numbers documents and sections. */
export interface SectionToRender {
	id: number
	document: number
	path: string
	html: string
}

export interface RenderedSection {
	node: number
	/** Whether a processor did something with the section. Otherwise the host can draw its own. */
	changed: boolean
}

interface ShownDocument {
	viewEl: HTMLElement
	sizerEl: HTMLElement
}

interface ShownSection {
	element: HTMLElement
	document: number
	component: Component
	/** Runs while the host draws the section itself. */
	watch?: MutationObserver
}

function listens(element: Element): boolean {
	return (
		element.$listeners !== null || [...element.querySelectorAll("*")].some((it) => it.$listeners)
	)
}

/** The sections of the host's reading view that this plugin has processed. */
export class SectionRenderer {
	readonly #app: App
	readonly #parent: HTMLElement
	readonly #documents = new Map<number, ShownDocument>()
	readonly #sections = new Map<number, ShownSection>()

	constructor(app: App, parent: HTMLElement) {
		this.#app = app
		this.#parent = parent
	}

	async render({ id, document, path, html }: SectionToRender): Promise<RenderedSection> {
		this.release(id)
		const element = createHtml("div") as HTMLElement
		element.appendChild(sanitizeHTMLToDom(html))
		showNoteEmbeds(this.#app, element, path)
		const original = element.cloneNode(true)
		const component = new Component()
		component.load()
		const section: ShownSection = { element, document, component }
		this.#sections.set(id, section)
		const file = this.#app.vault.getFileByPath(path)
		const context: MarkdownPostProcessorContext = {
			docId: `${document}`,
			sourcePath: path,
			frontmatter: file && this.#app.metadataCache.getFileCache(file)?.frontmatter,
			addChild: (child) => {
				component.addChild(child)
			},
			getSectionInfo: (inside) => (element.contains(inside) ? this.#info(id) : null),
		}
		this.#show(document, path).sizerEl.appendChild(element)
		await runPostProcessors(this.#app, element, context)
		const changed = !element.isEqualNode(original) || listens(element)
		if (!changed && this.#sections.get(id) === section) this.#watch(id, section, original)
		return { node: element.$id, changed }
	}

	/** A child that a processor added can wait for something before it draws. */
	#watch(id: number, section: ShownSection, original: Node): void {
		const { element } = section
		section.watch = new MutationObserver(() => {
			if (element.isEqualNode(original) && !listens(element)) return
			section.watch?.disconnect()
			this.#app.$client.emit({ type: "section-changed", id })
		})
		section.watch.observe(element, {
			subtree: true,
			childList: true,
			attributes: true,
			characterData: true,
		})
	}

	/** Ends what the processors added to a section that the host no longer shows. */
	release(id: number): void {
		const section = this.#sections.get(id)
		if (!section) return
		this.#sections.delete(id)
		section.watch?.disconnect()
		section.component.unload()
		section.element.remove()
		const shown = this.#documents.get(section.document)
		if (shown && !shown.sizerEl.firstChild) {
			shown.viewEl.remove()
			this.#documents.delete(section.document)
		}
	}

	releaseAll(): void {
		for (const id of [...this.#sections.keys()]) this.release(id)
	}

	#show(document: number, path: string): ShownDocument {
		const known = this.#documents.get(document)
		if (known) return known
		const viewEl = createHtml(
			"div",
			"markdown-preview-view markdown-rendered",
			undefined,
			this.#parent,
		) as HTMLElement
		viewEl.addEventListener("click", (event) => this.#followLink(event as MouseEvent, path))
		const sizerEl = createHtml("div", "markdown-preview-sizer", undefined, viewEl) as HTMLElement
		const shown = { viewEl, sizerEl }
		this.#documents.set(document, shown)
		return shown
	}

	/** Opens what a link in a note leads to, unless the plugin has dealt with the click. */
	#followLink(event: MouseEvent, path: string): void {
		const target = event.target
		if (event.defaultPrevented || !(target instanceof Element)) return
		const link = target.closest("a.internal-link")
		const text = link?.getAttribute("data-href") ?? link?.getAttribute("href")
		if (!text) return
		event.preventDefault()
		const opened = this.#app.workspace.openLinkText(text, path, Keymap.isModEvent(event))
		opened.catch(this.#app.$report)
	}

	#info(id: number): SectionInfo | null {
		return this.#app.$client.query({ type: "section.info", id })
	}
}
